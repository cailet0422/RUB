//! Browser extensions from package archives and local folders.
//! Each enabled package is served from a unique, unprivileged origin.
//! Servo's web content APIs do not provide Chromium's extension process or
//! background workers. Keep unsupported privileges unavailable.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::app::App;
use crate::hooks::{Src, run};
use crate::store::ExtInfo;
use crate::util;

#[derive(Clone, Serialize, Default)]
pub struct ExtState {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub features: Value,
}

mod action;
mod content;
mod review;
mod runtime;
mod seal;
pub(crate) use review::Review;
pub(crate) use runtime::{asset, extension_id, head_parsed, package_scripts, refresh, run_content_scripts};
pub const STORE_BRIDGE_JS: &str = include_str!("../ui/shared/store-bridge.js");

pub fn store_kind(address: &str) -> &'static str {
    let Ok(url) = url::Url::parse(address) else { return "" };
    if url.scheme() != "https" || url.port().is_some() || !url.username().is_empty() || url.password().is_some() {
        return "";
    }
    let path = url.path();
    match url.host_str() {
        Some("chromewebstore.google.com") if path.starts_with("/detail/") && chrome_id_from(path).is_some() => "chrome",
        Some("chrome.google.com") if path.starts_with("/webstore/detail/") && chrome_id_from(path).is_some() => {
            "chrome"
        }
        Some("addons.mozilla.org") if path.contains("/addon/") && amo_slug_from(address).is_some() => "firefox",
        _ => "",
    }
}

pub fn chrome_id_from(s: &str) -> Option<String> {
    let decoded = percent_encoding::percent_decode_str(s).decode_utf8_lossy();
    decoded.split(['/', '\\', '?', '#', '&', '=', '_', '.', '-']).find_map(|p| {
        if p.len() == 32 && p.bytes().all(|b| matches!(b.to_ascii_lowercase(), b'a'..=b'p')) {
            Some(p.to_ascii_lowercase())
        } else {
            None
        }
    })
}

pub fn amo_slug_from(s: &str) -> Option<String> {
    let s = s.trim();
    if s.contains("://") {
        let mut it = s.split(['?', '#']).next()?.split('/').skip_while(|p| *p != "addon");
        it.next()?;
        return it.next().filter(|x| !x.is_empty()).map(|x| x.to_string());
    }
    (!s.is_empty() && !s.contains(' ')).then(|| s.to_string())
}

fn ext_root() -> PathBuf {
    let d = util::data_dir().join("extensions");
    let _ = std::fs::create_dir_all(&d);
    d
}

// ------------------------------------------------------------------ package handling

/// Per-install origin derived from the host-generated random folder name.
fn package_id(name: &str) -> String {
    Sha256::digest(name.as_bytes())
        .iter()
        .take(16)
        .flat_map(|b| [(b'a' + (b >> 4)) as char, (b'a' + (b & 0xf)) as char])
        .collect()
}

/// Locate the archive payload only. The publisher keys and signatures in a
/// CRX header are unverified and must not determine the package's origin.
fn archive_payload(bytes: &[u8]) -> Result<&[u8], String> {
    if bytes.starts_with(b"PK") {
        return Ok(bytes);
    }
    if !bytes.starts_with(b"Cr24") {
        return Err("CRX 형식이 아닙니다".into());
    }
    let word = |start: usize| -> Result<u32, String> {
        let bytes = bytes.get(start..start + 4).ok_or("Invalid CRX header")?;
        Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
    };
    let offset = match word(4)? {
        2 => 16 + u64::from(word(8)?) + u64::from(word(12)?),
        3 => 12 + u64::from(word(8)?),
        v => return Err(format!("지원하지 않는 CRX 버전 {v}")),
    };
    if offset > 4 * 1024 * 1024 {
        return Err("Oversized CRX header".into());
    }
    bytes.get(offset as usize..).filter(|data| data.starts_with(b"PK")).ok_or_else(|| "Invalid CRX payload".into())
}

fn extract_zip(bytes: &[u8], dest: &Path) -> Result<(), String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("압축 해제 실패: {e}"))?;
    if z.len() > 8192 {
        return Err("Too many extension files".into());
    }
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut remaining = 192 * 1024 * 1024u64;
    for i in 0..z.len() {
        let f = z.by_index(i).map_err(|e| e.to_string())?;
        if f.is_symlink() || f.size() > remaining || f.size() > 48 * 1024 * 1024 {
            return Err("Invalid extension file or size".into());
        }
        let rel = f.enclosed_name().ok_or("Invalid extension path")?;
        let out = runtime::asset_path(dest, &rel).ok_or("Invalid extension path")?;
        if f.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let mut output = std::fs::File::create_new(&out).map_err(|e| e.to_string())?;
        let limit = f.size();
        let size = std::io::copy(&mut f.take(limit + 1), &mut output).map_err(|e| e.to_string())?;
        if size != limit {
            return Err("Invalid extension size".into());
        }
        remaining -= size;
    }
    // Some archives wrap everything in one folder.
    if !dest.join("manifest.json").is_file() {
        if let Ok(rd) = std::fs::read_dir(dest) {
            let dirs: Vec<PathBuf> =
                rd.flatten().map(|e| e.path()).filter(|p| p.join("manifest.json").is_file()).collect();
            if dirs.len() == 1 {
                let inner = dirs[0].clone();
                for item in std::fs::read_dir(&inner).map_err(|e| e.to_string())? {
                    let item = item.map_err(|e| e.to_string())?;
                    let target = dest.join(item.file_name());
                    if target.exists() {
                        return Err("Duplicate extension path".into());
                    }
                    std::fs::rename(item.path(), target).map_err(|e| e.to_string())?;
                }
                std::fs::remove_dir(inner).map_err(|e| e.to_string())?;
            }
        }
    }
    if !dest.join("manifest.json").is_file() {
        return Err("manifest.json이 없습니다".into());
    }
    Ok(())
}

fn read_manifest(dir: &Path) -> Result<Value, String> {
    let path = dir.join("manifest.json");
    if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > 256 * 1024 {
        return Err("Extension manifest exceeds 256 KiB".into());
    }
    let s = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&util::strip_json_comments(&s)).map_err(|e| format!("manifest.json 오류: {e}"))
}

fn locale_messages(dir: &Path, manifest: &Value, lang: &str, inventory: Option<&seal::Inventory>) -> Value {
    let default = manifest.get("default_locale").and_then(Value::as_str).unwrap_or("en");
    let normalized = lang.replace('-', "_");
    let short = normalized.split('_').next().unwrap_or("en");
    let mut messages = serde_json::Map::new();
    let mut tried = std::collections::BTreeSet::new();
    for loc in [normalized.as_str(), short, default, "en", "en_US"] {
        if !tried.insert(loc)
            || loc.is_empty()
            || loc.len() > 32
            || !loc.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            continue;
        }
        let key = format!("_locales/{loc}/messages.json");
        let raw = if let Some(approved) = inventory {
            let Some(data) = approved.read(dir, &key, 256 * 1024) else { continue };
            let Ok(raw) = String::from_utf8(data) else { continue };
            raw
        } else {
            let Some(path) = runtime::local_file(dir, &key) else { continue };
            if !path.metadata().is_ok_and(|m| m.len() <= 256 * 1024) {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(path) else { continue };
            raw
        };
        if let Ok(Value::Object(map)) = serde_json::from_str(&util::strip_json_comments(&raw)) {
            for (key, entry) in map {
                messages.entry(key.to_ascii_lowercase()).or_insert(entry);
            }
        }
    }
    Value::Object(messages)
}

fn resolve_msg(messages: &Value, s: &str) -> String {
    let Some(key) = s.strip_prefix("__MSG_").and_then(|r| r.strip_suffix("__")) else { return s.to_string() };
    messages[key.to_ascii_lowercase()]["message"].as_str().unwrap_or(s).to_owned()
}

fn pick_icon(m: &Value) -> String {
    let from_obj = |v: &Value| -> Option<String> {
        if let Some(s) = v.as_str() {
            return Some(s.to_string());
        }
        let o = v.as_object()?;
        let mut best: Option<(u32, String)> = None;
        for (k, p) in o {
            let size: u32 = k.parse().unwrap_or(0);
            let p = p.as_str()?.to_string();
            let score = if size >= 32 && size <= 128 { 1000 - size } else { size };
            if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                best = Some((score, p));
            }
        }
        best.map(|b| b.1)
    };
    m.get("icons")
        .and_then(from_obj)
        .or_else(|| m.get("action").and_then(|a| a.get("default_icon")).and_then(from_obj))
        .or_else(|| m.get("browser_action").and_then(|a| a.get("default_icon")).and_then(from_obj))
        .unwrap_or_default()
        .trim_start_matches('/')
        .to_string()
}

fn meta_from(dir: &Path, m: &Value, lang: &str, approved: &seal::Inventory) -> ExtInfo {
    let messages = locale_messages(dir, m, lang, Some(approved));
    let s = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let popup = ["action", "browser_action", "page_action"]
        .iter()
        .find_map(|k| m.get(*k).and_then(|a| a.get("default_popup")).and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    let options = m
        .get("options_ui")
        .and_then(|o| o.get("page"))
        .and_then(Value::as_str)
        .or_else(|| m.get("options_page").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    ExtInfo {
        name: resolve_msg(&messages, &s("name")),
        version: s("version"),
        description: resolve_msg(&messages, &s("description")),
        dir: dir.file_name().map(|d| d.to_string_lossy().to_string()).unwrap_or_default(),
        popup,
        options,
        newtab: Some(manifest_newtab(m).to_owned()),
        icon: pick_icon(m),
        enabled: true,
        installed: util::now_ms(),
        ..Default::default()
    }
}

fn manifest_newtab(m: &Value) -> &str {
    m.pointer("/chrome_url_overrides/newtab").and_then(Value::as_str).unwrap_or("")
}

fn newtab_page(dir: &Path, id: &str, raw: &str) -> Option<String> {
    if id.len() != 32
        || !id.bytes().all(|b| matches!(b, b'a'..=b'p'))
        || raw.trim() != raw
        || raw.chars().any(char::is_control)
    {
        return None;
    }
    let path = raw.split(['?', '#']).next()?;
    let path = path.strip_prefix('/').unwrap_or(path);
    let mut file = dir.to_path_buf();
    for component in path.split('/') {
        let decoded = percent_encoding::percent_decode_str(component).decode_utf8().ok()?;
        if matches!(decoded.as_ref(), "" | "." | "..")
            || decoded.contains(['/', '\\', ':'])
            || decoded.chars().any(char::is_control)
        {
            return None;
        }
        file.push(decoded.as_ref());
    }
    let file = file.canonicalize().ok()?;
    if !file.starts_with(dir) || !file.is_file() {
        return None;
    }
    let ext = file.extension()?.to_str()?;
    if !["html", "htm", "xhtml"].iter().any(|e| ext.eq_ignore_ascii_case(e)) {
        return None;
    }
    let url = url::Url::parse(&format!("https://{id}.rub-extension.invalid/")).ok()?.join(raw).ok()?;
    (extension_id(&url) == Some(id)).then(|| url.into())
}

pub fn profile_newtab(root: &Path, items: &mut [ExtInfo], states: &[ExtState]) -> Option<String> {
    // Registry order breaks ties for installs completed in the same millisecond.
    let mut candidates: Vec<_> = items
        .iter_mut()
        .rev()
        .filter(|e| {
            e.enabled
                && e.servo_approved
                && states.iter().any(|s| s.id == e.id && s.enabled)
                && e.newtab.as_deref() != Some("")
                && Path::new(&e.dir).file_name() == Some(e.dir.as_ref())
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by_key(|e| std::cmp::Reverse(e.installed));
    let root = root.canonicalize().ok()?;
    candidates.into_iter().find_map(|e| {
        let dir = root.join(&e.dir);
        if dir.canonicalize().ok()? != dir {
            return None;
        }
        if e.newtab.is_none() {
            if !dir.join("manifest.json").canonicalize().ok()?.starts_with(&dir) {
                return None;
            }
            e.newtab = Some(manifest_newtab(&read_manifest(&dir).ok()?).to_owned());
        }
        newtab_page(&dir, &e.id, e.newtab.as_deref()?)
    })
}

// Copy package bytes unchanged. Review::prepare will resolve metadata and
// permissions once, using only files from this staging directory's inventory.
fn staged(dir: tempfile::TempDir, store_id: &str, source: &str) -> Result<(tempfile::TempDir, ExtInfo), String> {
    let name = dir.path().file_name().and_then(|n| n.to_str()).ok_or("Invalid package directory")?;
    let info = ExtInfo {
        dir: name.to_owned(),
        source: source.to_owned(),
        store_id: store_id.to_owned(),
        installed: util::now_ms(),
        ..Default::default()
    };
    Ok((dir, info))
}

fn install_package(bytes: &[u8], store_id: &str, source: &str) -> Result<(tempfile::TempDir, ExtInfo), String> {
    let zip = archive_payload(bytes)?;
    let dir = package_dir()?;
    extract_zip(zip, dir.path())?;
    staged(dir, store_id, source)
}

fn package_dir() -> Result<tempfile::TempDir, String> {
    tempfile::Builder::new().prefix("pkg-").rand_bytes(24).tempdir_in(ext_root()).map_err(|e| e.to_string())
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    let invalid = || Error::new(ErrorKind::InvalidData, "Invalid extension file, path or size");
    let mut queue = vec![(src.to_owned(), dst.to_owned())];
    let mut count = 0;
    let mut remaining = 192 * 1024 * 1024u64;
    while let Some((parent, destination)) = queue.pop() {
        for entry in std::fs::read_dir(parent)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == ".git" || name == "node_modules" {
                continue;
            }
            count += 1;
            if count > 8192 {
                return Err(invalid());
            }
            let from = entry.path();
            let to = runtime::asset_path(&destination, Path::new(&name)).ok_or_else(invalid)?;
            let kind = entry.file_type()?;
            if kind.is_symlink() || from.canonicalize()? != from {
                return Err(invalid());
            }
            if kind.is_dir() {
                std::fs::create_dir(&to)?;
                queue.push((from, to));
            } else if kind.is_file() {
                let mut output = std::fs::File::create_new(to)?;
                let limit = remaining.min(48 * 1024 * 1024);
                let size = std::io::copy(&mut std::fs::File::open(from)?.take(limit + 1), &mut output)?;
                if size > limit {
                    return Err(invalid());
                }
                remaining -= size;
            } else {
                return Err(invalid());
            }
        }
    }
    Ok(())
}

fn ext_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .middleware(crate::http_policy::route)
        .https_only(true)
        .timeout_connect(Some(std::time::Duration::from_secs(20)))
        .timeout_recv_response(Some(std::time::Duration::from_secs(60)))
        .timeout_recv_body(Some(std::time::Duration::from_secs(180)))
        .user_agent(util::user_agent())
        .build()
        .into()
}

fn fetch_bytes(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
    let mut r = agent.get(url).call().map_err(|e| format!("다운로드 실패: {e}"))?;
    r.body_mut().with_config().limit(200 * 1024 * 1024).read_to_vec().map_err(|e| format!("다운로드 실패: {e}"))
}

fn prepare(source: &str, value: &str) -> Result<(tempfile::TempDir, ExtInfo), String> {
    let agent = ext_agent();
    match source {
        "chrome" => {
            let id = chrome_id_from(value).ok_or("크롬 웹스토어 주소나 확장앱 ID(32자)를 입력하세요")?;
            let urls = [
                format!(
                    "https://clients2.google.com/service/update2/crx?response=redirect&os=win&arch=x64&prod=chromecrx&prodchannel=stable&prodversion=135.0.0.0&acceptformat=crx2,crx3&x=id%3D{id}%26installsource%3Dondemand%26uc"
                ),
                format!(
                    "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=158.0&acceptformat=crx2,crx3&x=id%3D{id}%26uc"
                ),
            ];
            let mut last_err = String::from("웹스토어에서 확장앱을 받지 못했습니다");
            for url in &urls {
                match fetch_bytes(&agent, url) {
                    Ok(b) if b.len() >= 100 && (b.starts_with(b"Cr24") || b.starts_with(b"PK")) => {
                        return install_package(&b, &id, "chrome");
                    }
                    Ok(b) => {
                        last_err = format!("웹스토어에서 확장앱을 받지 못했습니다 ({} bytes)", b.len());
                    }
                    Err(e) => {
                        last_err = e;
                    }
                }
            }
            Err(last_err)
        }
        "firefox" => {
            let slug = amo_slug_from(value).ok_or("Firefox 부가기능 주소를 입력하세요")?;
            let api = format!("https://addons.mozilla.org/api/v5/addons/addon/{}/", util::url_encode(&slug));
            let mut r = agent.get(&api).call().map_err(|e| format!("부가기능 정보 실패: {e}"))?;
            let v: Value = serde_json::from_slice(
                &r.body_mut().with_config().limit(8 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            let file =
                v.pointer("/current_version/file/url").and_then(Value::as_str).ok_or("다운로드 주소 없음")?.to_string();
            let b = fetch_bytes(&agent, &file)?;
            install_package(&b, &slug, "firefox")
        }
        "file" => {
            let f = std::fs::File::open(value).map_err(|e| e.to_string())?;
            if !f.metadata().is_ok_and(|m| m.is_file() && m.len() <= 200 * 1024 * 1024) {
                return Err("Invalid extension file or size".into());
            }
            let mut bytes = Vec::new();
            f.take(200 * 1024 * 1024).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            install_package(&bytes, "", "local")
        }
        "folder" => {
            let src = Path::new(value).canonicalize().map_err(|e| e.to_string())?;
            let dir = package_dir()?;
            if !src.join("manifest.json").is_file()
                || dir.path().canonicalize().map_err(|e| e.to_string())?.starts_with(&src)
            {
                return Err("Invalid extension directory".into());
            }
            copy_dir(&src, dir.path()).map_err(|e| e.to_string())?;
            staged(dir, "", "local")
        }
        _ => Err("unknown source".into()),
    }
}

// ------------------------------------------------------------------ App integration

impl App {
    pub fn ext_list_json(&self) -> Value {
        if self.env.private {
            return json!([]);
        }
        let items: Vec<Value> = self
            .store
            .exts
            .items
            .iter()
            .map(|e| {
                let st = self.ext_cache.iter().find(|s| s.id == e.id);
                let mut v = serde_json::to_value(e).unwrap_or_default();
                v["enabled"] = json!(st.is_some_and(|s| s.enabled));
                v["features"] = st.map(|s| s.features.clone()).unwrap_or_default();
                v["installed_ok"] = json!(st.is_some());
                v["pinned"] = json!(self.store.settings.pinned_extensions.contains(&e.id));
                v
            })
            .collect();
        json!(items)
    }

    pub fn pinned_ext_json(&self) -> Value {
        if self.env.private {
            return json!([]);
        }
        let v: Vec<Value> = self
            .store
            .settings
            .pinned_extensions
            .iter()
            .filter_map(|id| self.store.exts.items.iter().find(|e| &e.id == id))
            .filter(|e| self.ext_cache.iter().any(|s| s.id == e.id && s.enabled))
            .map(|e| json!({ "id": e.id, "name": e.name, "icon": e.icon, "dir": e.dir }))
            .collect();
        json!(v)
    }

    pub fn push_extensions(&mut self) {
        let list = self.ext_list_json();
        self.pages_send("extensions", list);
        let p = self.pinned_ext_json();
        self.ui_send("pinned_ext", p);
    }

    pub fn refresh_extensions(&mut self, reply: Option<(Src, u64)>) {
        self.ext_cache = refresh(&self.store.exts.items, self.env.private);
        if let Some((src, id)) = reply {
            self.respond(src, id, self.ext_list_json());
        }
        self.push_extensions();
    }

    pub fn sync_store_tab(&self, tab_id: u64) {
        if self.env.private {
            return;
        }
        let Some(t) = self.tab(tab_id) else { return };
        if let Some(view) = &t.wv {
            run_content_scripts(view, &t.url);
        }
        let installed = match store_kind(&t.url) {
            "chrome" => chrome_id_from(&t.url)
                .is_some_and(|id| self.store.exts.items.iter().any(|e| e.store_id == id || e.id == id)),
            "firefox" => amo_slug_from(&t.url).is_some_and(|slug| {
                self.store.exts.items.iter().any(|e| e.source == "firefox" && e.store_id.eq_ignore_ascii_case(&slug))
            }),
            _ => false,
        };
        if installed {
            if let Some(wv) = &t.wv {
                let _ = wv.evaluate_script("window.__rubStoreState&&window.__rubStoreState(\"installed\")");
            }
        }
    }

    fn notify_store_tabs(&self, store_id: &str, state: &str) {
        if store_id.is_empty() {
            return;
        }
        let target = store_id.to_ascii_lowercase();
        let js = format!("window.__rubStoreState&&window.__rubStoreState({})", json!(state));
        for w in &self.wins {
            for t in &w.tabs {
                let kind = store_kind(&t.url);
                let matched = match kind {
                    "chrome" => chrome_id_from(&t.url).is_some_and(|id| id == target),
                    "firefox" => amo_slug_from(&t.url).is_some_and(|slug| slug.eq_ignore_ascii_case(&target)),
                    _ => false,
                };
                if matched {
                    if let Some(wv) = &t.wv {
                        let _ = wv.evaluate_script(&js);
                    }
                }
            }
        }
    }

    pub fn ext_install(&mut self, source: &str, value: &str, reply: Option<(Src, u64)>) {
        if self.env.private {
            if let Some((src, rid)) = reply {
                self.respond(src, rid, json!({"ok": false,"error":"private"}));
            }
            return;
        }
        let store_id = match source {
            "chrome" => chrome_id_from(value).unwrap_or_default(),
            "firefox" => amo_slug_from(value).unwrap_or_default(),
            _ => String::new(),
        };
        if source == "chrome" && !store_id.is_empty() {
            if self.store.exts.items.iter().any(|e| e.store_id == store_id || e.id == store_id) {
                if let Some((s, r)) = reply {
                    self.respond(s, r, json!({ "ok": false, "error": "already" }));
                } else {
                    self.toast("info", json!({ "text": "ext_already" }));
                }
                self.notify_store_tabs(&store_id, "installed");
                return;
            }
        }
        if source == "firefox" && !store_id.is_empty() {
            if self.store.exts.items.iter().any(|e| e.source == "firefox" && e.store_id.eq_ignore_ascii_case(&store_id))
            {
                if let Some((s, r)) = reply {
                    self.respond(s, r, json!({ "ok": false, "error": "already" }));
                } else {
                    self.toast("info", json!({ "text": "ext_already" }));
                }
                self.notify_store_tabs(&store_id, "installed");
                return;
            }
        }
        self.prepare_extension(source, value, reply, store_id);
    }

    fn close_extension_views(&mut self, id: &str) {
        if self.ext_popup.kind == id {
            self.hide_ext_popup();
        }
        let pages = self
            .wins
            .iter()
            .flat_map(|w| &w.tabs)
            .filter(|t| url::Url::parse(&t.url).is_ok_and(|url| extension_id(&url) == Some(id)))
            .map(|t| t.id)
            .collect::<Vec<_>>();
        for tab in pages {
            self.navigate(tab, &format!("{}/extensions", crate::protocol::ORIGIN));
        }
    }

    pub fn ext_toggle(&mut self, id: &str, on: bool, reply: Option<(Src, u64)>) {
        let mut ok = false;
        if let Some(item) = self.store.exts.items.iter_mut().find(|item| item.id == id) {
            if on {
                let item = item.clone();
                self.prepare_enable(item, reply);
                return;
            }
            item.enabled = false;
            item.servo_approved = false;
            seal::Inventory::forget(id);
            ok = true;
        }
        if ok {
            self.close_extension_views(id);
        }
        self.store.save_exts();
        if let Some((src, rid)) = reply {
            self.respond(src, rid, json!({"ok": ok}));
        }
        self.refresh_extensions(None);
    }

    pub fn ext_remove(&mut self, id: &str, reply: Option<(Src, u64)>) {
        self.close_extension_views(id);
        seal::Inventory::forget(id);
        let dir = self
            .store
            .exts
            .items
            .iter()
            .find(|e| e.id == id)
            .filter(|e| e.dir.starts_with("pkg-") && e.id == package_id(&e.dir))
            .and_then(runtime::directory);
        self.store.exts.items.retain(|e| e.id != id);
        self.store.settings.pinned_extensions.retain(|e| e != id);
        self.store.save_settings();
        self.ext_cache = refresh(&self.store.exts.items, self.env.private);
        self.store.save_exts();
        if let Some(dir) = dir {
            let _ = std::fs::remove_dir_all(dir);
        }
        if let Some((s, r)) = reply {
            self.respond(s, r, json!({ "ok": true }));
        }
        self.push_extensions();
    }

    pub fn ext_pin(&mut self, id: &str) {
        let p = &mut self.store.settings.pinned_extensions;
        if let Some(i) = p.iter().position(|x| x == id) {
            p.remove(i);
        } else if self.ext_cache.iter().any(|e| e.id == id && e.enabled) {
            p.push(id.to_string());
        }
        self.store.save_settings();
        self.push_extensions();
    }

    pub fn ext_popup_data(&self) -> Value {
        let url = self.tab(self.active()).map(|t| t.url.clone()).unwrap_or_default();
        let kind = if self.env.private { "" } else { store_kind(&url) };
        json!({ "items": self.ext_list_json(), "store": kind, "url": url })
    }
}

// ------------------------------------------------------------------ Chrome Web Store themes

fn rgb_hex(v: &Value) -> Option<String> {
    let a = v.as_array()?;
    let c = |i: usize| a.get(i).and_then(Value::as_f64).map(|x| x.clamp(0.0, 255.0) as u8);
    Some(format!("#{:02x}{:02x}{:02x}", c(0)?, c(1)?, c(2)?))
}

fn prepare_theme(value: &str, lang: &str) -> Result<Value, String> {
    let id = chrome_id_from(value).ok_or("크롬 웹스토어 테마 주소나 ID(32자)를 입력하세요")?;
    let url = format!(
        "https://clients2.google.com/service/update2/crx?response=redirect&os=win&arch=x64&prod=chromecrx&prodchannel=stable&prodversion=135.0.0.0&acceptformat=crx2,crx3&x=id%3D{id}%26uc"
    );
    let b = fetch_bytes(&ext_agent(), &url)?;
    let zip = archive_payload(&b)?;
    let parent = util::data_dir().join("themes");
    std::fs::create_dir_all(&parent).map_err(|e| e.to_string())?;
    let id = format!("{id}-{:016x}", getrandom::u64().map_err(|e| e.to_string())?);
    let dir = parent.join(&id);
    extract_zip(zip, &dir)?;
    let m = read_manifest(&dir)?;
    let theme = m.get("theme").ok_or("테마가 아닌 확장앱입니다")?;
    let colors = theme.get("colors").cloned().unwrap_or(json!({}));
    let images = theme.get("images").cloned().unwrap_or(json!({}));
    let img = |k: &str| {
        images
            .get(k)
            .and_then(Value::as_str)
            .filter(|p| runtime::local_file(&dir, p).is_some())
            .map(|p| format!("/api/theme?id={id}&file={}", util::url_encode(p)))
    };
    let name =
        resolve_msg(&locale_messages(&dir, &m, lang, None), m.get("name").and_then(Value::as_str).unwrap_or("Theme"));
    let ntp_file =
        images.get("theme_ntp_background").and_then(Value::as_str).and_then(|p| runtime::local_file(&dir, p));
    let mut ntp_name = None;
    if let Some(f) = ntp_file {
        let ext = util::ext_of(&f.to_string_lossy());
        let bg = util::data_dir().join("backgrounds");
        let _ = std::fs::create_dir_all(&bg);
        let n = format!("theme_{id}.{ext}");
        if std::fs::copy(&f, bg.join(&n)).is_ok() {
            ntp_name = Some(n);
        }
    }
    Ok(json!({
        "ok": true,
        "theme": {
            "name": name,
            "frame": colors.get("frame").and_then(rgb_hex),
            "toolbar": colors.get("toolbar").and_then(rgb_hex),
            "frameText": colors.get("tab_background_text").and_then(rgb_hex),
            "toolbarText": colors.get("tab_text").or_else(|| colors.get("bookmark_text")).and_then(rgb_hex),
            "accent": colors.get("ntp_link").or_else(|| colors.get("ntp_header")).and_then(rgb_hex),
            "frameImage": img("theme_frame"),
            "toolbarImage": img("theme_toolbar"),
        },
        "ntp": ntp_name,
    }))
}

impl App {
    pub fn theme_import(&mut self, value: &str, reply: Option<(Src, u64)>) {
        let lang = self.store.settings.language.clone();
        let p = self.proxy.clone();
        let v = value.to_string();
        std::thread::spawn(move || {
            let res = prepare_theme(&v, &lang).unwrap_or_else(|e| json!({ "ok": false, "error": e }));
            run(&p, move |app| {
                if let Some((s, r)) = reply {
                    app.respond(s, r, res);
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{chrome_id_from, store_kind};

    #[test]
    fn archive_framing_does_not_determine_origin_or_trust_a_header() {
        use super::{archive_payload, package_id};
        assert_eq!(archive_payload(b"PKdata").unwrap(), b"PKdata");
        assert_eq!(archive_payload(b"Cr24\x02\0\0\0\x01\0\0\0\x02\0\0\0abcPKdata").unwrap(), b"PKdata");
        assert_eq!(archive_payload(b"Cr24\x03\0\0\0\x03\0\0\0abcPKdata").unwrap(), b"PKdata");
        for bad in [
            b"Cr24".as_slice(),
            b"Cr24\x03\0\0\0\xff\xff\xff\xffPK",
            b"Cr24\x02\0\0\0\xff\xff\xff\xff\xff\xff\xff\xffPK",
            b"Cr24\x03\0\0\0\0\0\0\0XY",
        ] {
            assert!(archive_payload(bad).is_err());
        }
        assert_ne!(package_id("pkg-1"), package_id("pkg-2"));
        assert!(super::runtime::valid_id(&package_id("pkg-1")));
    }

    #[test]
    fn only_recognized_https_store_pages_offer_an_installation() {
        let id = "a".repeat(32);
        for origin in [
            "http://chromewebstore.google.com",
            "https://chromewebstore.google.com.example.org",
            "https://user@chromewebstore.google.com",
            "https://chromewebstore.google.com:8443",
        ] {
            assert_eq!(store_kind(&format!("{origin}/detail/example/{id}")), "");
        }
        assert_eq!(store_kind("https://addons.mozilla.org/en-US/firefox/addon/example/"), "firefox");
        assert_eq!(store_kind("https://addons.mozilla.org.example.org/addon/example"), "");
        assert_eq!(store_kind("https://example.org/?url=https://addons.mozilla.org/addon/example/"), "");
        assert_eq!(store_kind("https://chromewebstore.google.com/detail/example"), "");
    }

    #[test]
    fn new_tabs_use_the_latest_enabled_override_inside_its_installed_package() {
        use super::{ExtInfo, ExtState, newtab_page, profile_newtab};
        use std::fs;

        let root = std::env::temp_dir().join(format!("rub-newtab-{}-{}", std::process::id(), crate::util::now_ms()));
        fs::create_dir(&root).unwrap();
        let older = "a".repeat(32);
        let newer = "b".repeat(32);
        let mut entries = Vec::new();
        for id in [&older, &newer] {
            let dir = root.join(id);
            fs::create_dir_all(dir.join("pages")).unwrap();
            fs::write(dir.join("pages/new tab.html"), "").unwrap();
            fs::write(dir.join("manifest.json"), r#"{"chrome_url_overrides":{"newtab":"pages/new%20tab.html#home"}}"#)
                .unwrap();
            entries.push(ExtInfo {
                id: id.clone(),
                dir: id.clone(),
                enabled: true,
                servo_approved: true,
                installed: 123,
                ..Default::default()
            });
        }
        let current = |id: &str| Some(format!("https://{id}.rub-extension.invalid/pages/new%20tab.html#home"));
        let mut states: Vec<_> =
            entries.iter().map(|e| ExtState { id: e.id.clone(), enabled: true, ..Default::default() }).collect();
        assert_eq!(profile_newtab(&root, &mut entries, &[]), None);
        assert_eq!(profile_newtab(&root, &mut entries, &states), current(&newer));
        states[1].enabled = false;
        assert_eq!(profile_newtab(&root, &mut entries, &states), current(&older));
        states[1].enabled = true;
        entries[1].installed = 122;
        assert_eq!(profile_newtab(&root, &mut entries, &states), current(&older));
        fs::remove_file(root.join(&older).join("pages/new tab.html")).unwrap();
        assert_eq!(profile_newtab(&root, &mut entries, &states), current(&newer));
        entries[1].enabled = false;
        assert_eq!(profile_newtab(&root, &mut entries, &states), None);

        let dir = root.join(&newer).canonicalize().unwrap();
        for invalid in [
            "../manifest.json",
            "%2e%2e/newtab.html",
            "pages%2fnew%20tab.html",
            "//host/page.html",
            "https://example.org/a.html",
            "C:\\x.html",
            "manifest.json",
        ] {
            assert_eq!(newtab_page(&dir, &newer, invalid), None, "{invalid}");
        }
        assert_eq!(newtab_page(&dir, "not-an-extension-id", "pages/new%20tab.html"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn extracts_chrome_id_from_store_crx_and_encoded_urls() {
        let id = "bgnkhhnnamicmpeenaelnjfhikgbkllg";
        assert_eq!(
            chrome_id_from(
                "https://chromewebstore.google.com/detail/adguard-adblocker/bgnkhhnnamicmpeenaelnjfhikgbkllg?hl=ko"
            )
            .as_deref(),
            Some(id)
        );
        assert_eq!(chrome_id_from("BGNKHHNNAMICMPEENAELNJFHIKGBKLLG_5_6_2_9.crx").as_deref(), Some(id));
        assert_eq!(chrome_id_from("bgnkhhnnamicmpeenaelnjfhikgbkllg_150_abc.crx").as_deref(), Some(id));
        assert_eq!(
            chrome_id_from("https://clients2.google.com/service/update2/crx?response=redirect&x=id%3Dbgnkhhnnamicmpeenaelnjfhikgbkllg%26uc").as_deref(),
            Some(id)
        );
        assert_eq!(
            store_kind(
                "https://chromewebstore.google.com/detail/adguard-adblocker/bgnkhhnnamicmpeenaelnjfhikgbkllg?hl=ko"
            ),
            "chrome"
        );
    }
}
