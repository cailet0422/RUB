//! Update both official lists as one transaction. The manifest is the commit point;
//! saved inputs are immutable and selected by the SHA-256 of their exact bytes.
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::adblock;

const TITLES: [&str; 2] = ["EasyList", "EasyPrivacy"];
const URLS: [&str; 2] = [
    "https://easylist.to/easylist/easylist.txt",
    "https://easylist.to/easylist/easyprivacy.txt",
];
const MAX_LIST: usize = 12 * 1024 * 1024;
const MAX_SNAPSHOT: usize = 4 * MAX_LIST;
const CHECK_INTERVAL: u64 = 24 * 60 * 60;

type Lists = [String; 2];
type Fallible<T> = Result<T, String>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Selection {
    hash: String,
    versions: [String; 2],
}

fn header<'a>(list: &'a str, key: &str) -> Option<&'a str> {
    list.lines()
        .take(24)
        .find_map(|s| s.strip_prefix(key).map(str::trim))
}

impl Default for Selection {
    fn default() -> Self {
        static BUNDLED: OnceLock<Selection> = OnceLock::new();
        BUNDLED
            .get_or_init(|| {
                let versions = [
                    include_bytes!("../assets/adblock/easylist.txt.gz").as_slice(),
                    include_bytes!("../assets/adblock/easyprivacy.txt.gz").as_slice(),
                ]
                .map(|gz| {
                    let mut buf = [0u8; 160];
                    flate2::read::GzDecoder::new(gz)
                        .read_exact(&mut buf)
                        .expect("embedded filter header");
                    header(std::str::from_utf8(&buf).unwrap(), "! Version:")
                        .unwrap()
                        .to_owned()
                });
                Selection {
                    hash: "bundled".into(),
                    versions,
                }
            })
            .clone()
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Manifest {
    active: Selection,
    previous: Option<Selection>,
    pinned: bool,
    last_checked: u64,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn read_small(path: &Path, max: usize) -> Fallible<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(max as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() > max {
        return Err("Filter file exceeds size limit".into());
    }
    Ok(bytes)
}

fn replace(path: &Path, bytes: &[u8]) -> Fallible<()> {
    // All writers hold the per-profile lock, including when recovering from an interrupted write.
    let tmp = path.with_extension("part");
    let mut f = File::create(&tmp).map_err(|e| e.to_string())?;
    f.write_all(bytes)
        .and_then(|_| f.sync_all())
        .map_err(|e| e.to_string())?;
    drop(f);
    fs::rename(tmp, path).map_err(|e| e.to_string())
}

fn version(body: &str, index: usize) -> Fallible<String> {
    let body = body.trim_start_matches('\u{feff}');
    let v = header(body, "! Version:").unwrap_or("");
    if body.len() <= MAX_LIST
        && body
            .lines()
            .next()
            .is_some_and(|l| l.starts_with("[Adblock Plus ") && l.ends_with(']'))
        && header(body, "! Title:") == Some(TITLES[index])
        && v.len() == 12
        && v.bytes().all(|b| b.is_ascii_digit())
        && body
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with(['!', '[']))
            .nth(9999)
            .is_some()
    {
        return Ok(v.to_owned());
    }
    Err(format!("Invalid or incomplete {} list", TITLES[index]))
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn load(dir: &Path, selection: &Selection) -> Fallible<Option<Lists>> {
    if selection == &Selection::default() {
        return Ok(None);
    }
    if !valid_hash(&selection.hash) {
        return Err("Invalid filter cache key".into());
    }
    let bytes = read_small(&dir.join(format!("{}.json", selection.hash)), MAX_SNAPSHOT)?;
    if digest(&bytes) != selection.hash {
        return Err("Filter cache checksum mismatch".into());
    }
    let lists: Lists = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    for (i, list) in lists.iter().enumerate() {
        if version(list, i)? != selection.versions[i] {
            return Err("Filter cache revision mismatch".into());
        }
    }
    Ok(Some(lists))
}

fn manifest(dir: &Path, file: &str) -> Option<Manifest> {
    serde_json::from_slice(&read_small(&dir.join(file), 16 * 1024).ok()?).ok()
}

fn recover(dir: &Path) -> (Manifest, Option<Lists>) {
    for name in ["state.json", "previous-state.json"] {
        let Some(mut state) = manifest(dir, name) else {
            continue;
        };
        if let Ok(lists) = load(dir, &state.active) {
            return (state, lists);
        }
        if let Some(prev) = state.previous.take() {
            if let Ok(lists) = load(dir, &prev) {
                state.active = prev;
                return (state, lists);
            }
        }
    }
    (Manifest::default(), None)
}

fn persist(dir: &Path, old: &Manifest, next: &Manifest) -> Fallible<()> {
    let encode = |m: &Manifest| serde_json::to_vec(m).map_err(|e| e.to_string());
    replace(&dir.join("previous-state.json"), &encode(old)?)?;
    replace(&dir.join("state.json"), &encode(next)?)?;
    // Keep blobs referenced by either committed manifest. Only this cache owns these filenames.
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let file = entry.file_name();
            let Some(hash) = file
                .to_str()
                .and_then(|n| n.strip_suffix(".json"))
                .filter(|h| valid_hash(h))
            else {
                continue;
            };
            let needed = [old, next].iter().any(|m| {
                m.active.hash == hash || m.previous.as_ref().is_some_and(|p| p.hash == hash)
            });
            if !needed {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(())
}

fn download() -> Fallible<Lists> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .middleware(crate::http_policy::route)
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(45)))
        .user_agent(crate::util::user_agent())
        .build()
        .into();
    let fetch = |url: &str| -> Fallible<String> {
        let mut response = agent.get(url).call().map_err(|e| e.to_string())?;
        if response.status().as_u16() != 200 {
            return Err(format!("Filter server returned {}", response.status()));
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_LIST as u64)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        String::from_utf8(body).map_err(|e| e.to_string())
    };
    Ok([fetch(URLS[0])?, fetch(URLS[1])?])
}

#[derive(Clone, Copy)]
enum Action {
    Auto,
    Manual,
    Rollback,
}

struct ResultState {
    state: Manifest,
    compiled: Option<Vec<u8>>,
    label: &'static str,
}

fn transact(
    dir: &Path,
    action: Action,
    known: &Selection,
    fetch: impl FnOnce() -> Fallible<Lists>,
) -> Fallible<ResultState> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("update.lock"))
        .map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|e| e.to_string())?;
    let (old, mut current_lists) = recover(dir);
    let mut state = old.clone();
    let mut staged = None;
    let mut label = "current";
    match action {
        Action::Rollback => {
            state.active = state.previous.take().ok_or("No previous filter lists")?;
            current_lists = load(dir, &state.active)?;
            state.pinned = true;
            label = "rolled_back";
        }
        Action::Auto
            if state.pinned || now().saturating_sub(state.last_checked) < CHECK_INTERVAL => {}
        Action::Auto | Action::Manual => {
            let lists = fetch()?;
            let versions = [version(&lists[0], 0)?, version(&lists[1], 1)?];
            if (0..2).any(|i| versions[i] < state.active.versions[i]) {
                return Err("Server returned an older filter list".into());
            }
            if versions != state.active.versions {
                let bytes = serde_json::to_vec(&lists).map_err(|e| e.to_string())?;
                if bytes.len() > MAX_SNAPSHOT {
                    return Err("Filter bundle exceeds size limit".into());
                }
                let hash = digest(&bytes);
                staged = Some((dir.join(format!("{hash}.json")), bytes));
                state.previous = Some(state.active);
                state.active = Selection { hash, versions };
                current_lists = Some(lists);
                label = "updated";
            }
            state.last_checked = now();
            state.pinned = false;
        }
    }
    let compiled = if &state.active != known {
        let engine = adblock::compile_filter_lists(
            current_lists.unwrap_or_else(adblock::bundled_lists),
        );
        Some(engine.serialize())
    } else {
        None
    };
    if let Some((path, bytes)) = staged {
        replace(&path, &bytes)?;
    }
    if !matches!(action, Action::Auto)
        || !old.pinned && now().saturating_sub(old.last_checked) >= CHECK_INTERVAL
    {
        persist(dir, &old, &state)?;
    }
    Ok(ResultState {
        state,
        compiled,
        label,
    })
}

pub struct FilterUpdates {
    dir: PathBuf,
    manifest: Manifest,
    receiver: Option<mpsc::Receiver<Fallible<ResultState>>>,
    next_try: Instant,
    label: &'static str,
    error: String,
}

impl FilterUpdates {
    pub fn new(data_dir: &Path) -> Self {
        let dir = data_dir.join("adblock-filters");
        let (manifest, initial) = recover(&dir);
        if let Some(lists) = initial {
            adblock::prime_filters(lists);
        }
        Self {
            dir,
            manifest,
            receiver: None,
            next_try: Instant::now() + Duration::from_secs(15),
            label: "idle",
            error: String::new(),
        }
    }

    pub fn status(&self) -> Value {
        json!({
            "state": self.label, "error": self.error, "busy": self.receiver.is_some(),
            "canRollback": self.manifest.previous.is_some(), "pinned": self.manifest.pinned,
            "easyList": self.manifest.active.versions[0], "easyPrivacy": self.manifest.active.versions[1],
            "lastChecked": self.manifest.last_checked, "bundled": self.manifest.active.hash == "bundled",
        })
    }

    fn start(&mut self, action: Action) {
        if self.receiver.is_some() {
            return;
        }
        let dir = self.dir.clone();
        let known = self.manifest.active.clone();
        let (tx, rx) = mpsc::channel();
        self.receiver = Some(rx);
        self.label = if matches!(action, Action::Rollback) {
            "rolling_back"
        } else {
            "checking"
        };
        self.error.clear();
        std::thread::spawn(move || {
            let _ = tx.send(transact(&dir, action, &known, download));
        });
    }

    pub fn update(&mut self) {
        self.start(Action::Manual);
    }
    pub fn rollback(&mut self) {
        self.start(Action::Rollback);
    }

    pub fn tick(&mut self, auto: bool) -> bool {
        if let Some(rx) = &self.receiver {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => Err("Filter update interrupted".into()),
            };
            self.receiver = None;
            self.next_try = Instant::now() + Duration::from_secs(60 * 60);
            match result.and_then(|done| {
                if let Some(compiled) = &done.compiled {
                    adblock::use_compiled_filters(compiled)?;
                }
                self.manifest = done.state;
                self.label = done.label;
                Ok(())
            }) {
                Ok(()) => self.error.clear(),
                Err(e) => {
                    self.label = "error";
                    self.error = e;
                }
            }
            return true;
        }
        if auto
            && !self.manifest.pinned
            && self.next_try <= Instant::now()
            && now().saturating_sub(self.manifest.last_checked) >= CHECK_INTERVAL
        {
            self.start(Action::Auto);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::adblock::request::Request;

    struct TestDir(PathBuf);
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn test_dir(name: &str) -> TestDir {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        TestDir(
            std::env::temp_dir().join(format!("rub-filter-{name}-{}-{nonce}", std::process::id())),
        )
    }

    fn sample(v: &str, host: &str) -> Lists {
        let mut lists = adblock::bundled_lists();
        for (i, list) in lists.iter_mut().enumerate() {
            let old = format!("! Version: {}", Selection::default().versions[i]);
            *list = list.replacen(&old, &format!("! Version: {v}"), 1);
        }
        lists[0].push_str(&format!("\n||{host}^\n"));
        lists
    }

    fn matches(bytes: &[u8], host: &str) -> bool {
        let mut engine = ::adblock::Engine::default();
        engine.deserialize(bytes).unwrap();
        let request = Request::new(
            &format!("https://{host}/asset.js"),
            "https://example.org/",
            "script",
            "GET",
        )
        .unwrap();
        engine.check_network_request(&request).should_block()
    }

    #[test]
    fn update_is_atomic_reversible_and_pinned_across_restarts() {
        let dir = test_dir("revisions");
        let one = transact(&dir.0, Action::Manual, &Selection::default(), || {
            Ok(sample("209901010000", "first-filter.invalid"))
        })
        .unwrap();
        assert!(matches(
            one.compiled.as_ref().unwrap(),
            "first-filter.invalid"
        ));
        let two = transact(&dir.0, Action::Manual, &one.state.active, || {
            Ok(sample("209901010001", "second-filter.invalid"))
        })
        .unwrap();
        assert!(matches(
            two.compiled.as_ref().unwrap(),
            "second-filter.invalid"
        ));
        let unchanged = fs::read(dir.0.join("state.json")).unwrap();
        for input in [
            Err("network failure".into()),
            Ok(["<html>outage</html>".into(), "".into()]),
            Ok(sample("209801010000", "stale.invalid")),
        ] {
            assert!(transact(&dir.0, Action::Manual, &two.state.active, || input).is_err());
            assert_eq!(fs::read(dir.0.join("state.json")).unwrap(), unchanged);
        }
        let previous = transact(
            &dir.0,
            Action::Rollback,
            &two.state.active,
            || unreachable!(),
        )
        .unwrap();
        assert!(matches(
            previous.compiled.as_ref().unwrap(),
            "first-filter.invalid"
        ));
        assert!(!matches(
            previous.compiled.as_ref().unwrap(),
            "second-filter.invalid"
        ));
        let (restored, _) = recover(&dir.0);
        assert!(restored.pinned && restored.previous.is_none());
        assert_eq!(restored.active, one.state.active);
        transact(&dir.0, Action::Auto, &restored.active, || {
            panic!("automatic fetch after rollback")
        })
        .unwrap();
        let manual = transact(&dir.0, Action::Manual, &restored.active, || {
            Ok(sample("209901010001", "second-filter.invalid"))
        })
        .unwrap();
        assert!(!manual.state.pinned);
    }

    #[test]
    fn corrupt_cache_recovers_previous_snapshot_then_builtins() {
        let dir = test_dir("corrupt");
        let one = transact(&dir.0, Action::Manual, &Selection::default(), || {
            Ok(sample("209902010000", "first-filter.invalid"))
        })
        .unwrap();
        let two = transact(&dir.0, Action::Manual, &one.state.active, || {
            Ok(sample("209902010001", "second-filter.invalid"))
        })
        .unwrap();
        fs::write(
            dir.0.join(format!("{}.json", two.state.active.hash)),
            b"partial",
        )
        .unwrap();
        assert_eq!(recover(&dir.0).0.active, one.state.active);
        fs::write(dir.0.join("state.json"), b"{").unwrap();
        assert_eq!(recover(&dir.0).0.active, one.state.active);
        fs::write(
            dir.0.join(format!("{}.json", one.state.active.hash)),
            b"partial",
        )
        .unwrap();
        assert_eq!(recover(&dir.0).0.active, Selection::default());
    }
}
