//! Only runtimes explicitly published by this cache manager are eligible.
//! Never walk or recursively remove an existing profile or cache directory.

use super::MARKER;
use crate::{BLOCK, ENGINE, MAX_MANIFEST, Manifest, Record, invalid, private_metadata};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[cfg(windows)]
mod windows;
#[cfg(all(test, not(windows)))]
use tests::Held;
#[cfg(windows)]
use windows::Held;

const GRACE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const SUFFIX: &str = ".last-use";

// Called under launch.lock before moving a damaged directory aside. A
// missing image can be repaired, a mapped or inaccessible one must wait.
// Close these handles before rename, which also needs delete sharing.
pub(super) fn check_idle(dir: &Path) -> io::Result<()> {
    for name in [ENGINE, crate::SCANNER] {
        match Held::open(&dir.join(name), false) {
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn receipt(digest: &str) -> String {
    format!("RUB-owned-cache-v1 {digest}\n")
}

fn matches(file: &File, text: &str) -> io::Result<()> {
    let mut bytes = Vec::new();
    file.take(text.len() as u64 + 1).read_to_end(&mut bytes)?;
    if bytes != text.as_bytes() {
        return Err(invalid("Unrecognized RUB cache marker"));
    }
    Ok(())
}

// Called under launch.lock after spawning an engine from the verified tree.
// A pre-existing tree without our receipt never becomes eligible on reuse.
pub(super) fn after_start(
    root: &Path,
    current: &Manifest<'_>,
    published: bool,
    now: SystemTime,
) -> io::Result<()> {
    let stamp = root.join(format!("{}{SUFFIX}", current.digest));
    let value = receipt(&current.digest);
    if published && !stamp.try_exists()? {
        File::create_new(&stamp)?.write_all(value.as_bytes())?;
    }
    let usage = Held::open(&stamp, false)?;
    matches(&usage.file, &value)?;
    usage.file.set_modified(now)?;
    if published {
        prune(root, current, now)?;
    }
    Ok(())
}

struct Candidate {
    dir: PathBuf,
    stamp: PathBuf,
    digest: String,
    manifest: String,
    published: SystemTime,
    used: SystemTime,
}

impl Candidate {
    fn inspect(root: &Path, digest: &str, current: &Manifest<'_>) -> io::Result<Self> {
        let dir = root.join(digest);
        let stamp = root.join(format!("{digest}{SUFFIX}"));
        let value = receipt(digest);
        if !private_metadata(&dir)?.is_dir() || !private_metadata(&stamp)?.is_file() {
            return Err(invalid("Invalid cache entry"));
        }
        let record = File::open(&stamp)?;
        matches(&record, &value)?;
        let used = record.metadata()?.modified()?;
        let path = dir.join(MARKER);
        let meta = private_metadata(&path)?;
        if !meta.is_file() || meta.len() > MAX_MANIFEST as u64 {
            return Err(invalid("Invalid cache manifest"));
        }
        let mut text = String::new();
        File::open(path)?
            .take(MAX_MANIFEST as u64 + 1)
            .read_to_string(&mut text)?;
        let old = Manifest::parse(&text)?;
        // An old index alone cannot authorize unfamiliar file names.
        if old.digest != digest || !old.files.keys().eq(current.files.keys()) {
            return Err(invalid("Unknown runtime inventory"));
        }
        Ok(Self {
            dir,
            stamp,
            digest: old.digest,
            manifest: text,
            published: meta.modified()?,
            used,
        })
    }

    fn retire(&self, now: SystemTime) -> io::Result<()> {
        let old = Manifest::parse(&self.manifest)?;
        let dir = Held::open(&self.dir, true)?;
        let plugins = Held::open(&self.dir.join("plugins"), true)?;
        let licenses = Held::open(&self.dir.join("licenses"), true)?;
        let stamp = Held::open(&self.stamp, false)?;
        matches(&stamp.file, &receipt(&self.digest))?;
        let marker = Held::open(&self.dir.join(MARKER), false)?;
        matches(&marker.file, &self.manifest)?;
        for file in [&stamp.file, &marker.file] {
            if !expired(now, file.metadata()?.modified()?) {
                return Err(invalid("Runtime is still recent"));
            }
        }

        let mut expected: BTreeSet<String> = old.files.keys().map(|s| (*s).to_owned()).collect();
        expected.extend([
            MARKER.to_owned(),
            "plugins".to_owned(),
            "licenses".to_owned(),
        ]);
        for prefix in ["", "plugins/", "licenses/"] {
            for entry in fs::read_dir(self.dir.join(prefix))? {
                let name = entry?
                    .file_name()
                    .into_string()
                    .map_err(|_| invalid("Unknown name"))?;
                if !expected.remove(&format!("{prefix}{name}")) {
                    return Err(invalid("Unexpected runtime entry"));
                }
            }
        }
        if !expected.is_empty() {
            return Err(invalid("Incomplete runtime"));
        }

        // Open the executable first and hold every validated handle until all
        // files have passed. An active image or scanner must stop retirement.
        let mut held = Vec::with_capacity(old.files.len());
        let mut buffer = vec![0; BLOCK];
        for name in
            std::iter::once(ENGINE).chain(old.files.keys().copied().filter(|n| *n != ENGINE))
        {
            let file = Held::open(&self.dir.join(name), false)?;
            let record = &old.files[name];
            if file.file.metadata()?.len() != record.size
                || Record::copy_buffered(&file.file, io::sink(), &mut buffer)? != *record
            {
                return Err(invalid("Changed runtime contents"));
            }
            held.push(file);
        }
        // Delete the checked image first. No file is ever removed by a name
        // supplied by a directory listing, and no unexpected file is touched.
        for file in held {
            file.delete()?;
        }
        plugins.delete()?;
        licenses.delete()?;
        marker.delete()?;
        dir.delete()?;
        stamp.delete()
    }
}

fn expired(now: SystemTime, then: SystemTime) -> bool {
    now.duration_since(then).is_ok_and(|age| age >= GRACE)
}

fn prune(root: &Path, current: &Manifest<'_>, now: SystemTime) -> io::Result<()> {
    let mut previous = Vec::new();
    for entry in fs::read_dir(root)? {
        let name = entry?.file_name();
        let Some(digest) = name.to_str().and_then(|s| s.strip_suffix(SUFFIX)) else {
            continue;
        };
        if digest.len() != 64
            || !digest.bytes().all(|b| b.is_ascii_hexdigit())
            || digest == current.digest
        {
            continue;
        }
        if let Ok(old) = Candidate::inspect(root, digest, current) {
            previous.push(old);
        }
    }
    // Always keep the most recently published previous release, including ties.
    let Some(newest) = previous.iter().map(|old| old.published).max() else {
        return Ok(());
    };
    if let Some(oldest) = previous
        .iter()
        .filter(|old| {
            old.published < newest && expired(now, old.used) && expired(now, old.published)
        })
        .min_by_key(|old| old.used)
    {
        oldest.retire(now)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
