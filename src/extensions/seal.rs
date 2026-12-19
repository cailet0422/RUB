//! A review refers to the bytes we copied. Its inventory lives outside the
//! package and is checked again whenever a package resource would be used.
//! This ensures consistency with the review, not publisher authentication.
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::runtime::{local_file, valid_id};
use super::profile;

const MAX_INDEX: u64 = 4 * 1024 * 1024;
const MAX_FILE: u64 = 48 * 1024 * 1024;

#[derive(Serialize, Deserialize, Default)]
pub(super) struct Inventory {
    files: BTreeMap<String, String>,
}

fn bounded(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let file = fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn filename(id: &str, create: bool) -> Option<PathBuf> {
    if !valid_id(id) {
        return None;
    }
    Some(profile::permissions(&crate::util::data_dir(), create)?.join(format!("{id}.json")))
}

impl Inventory {
    pub(super) fn scan(root: &Path) -> Option<Self> {
        let root = root.canonicalize().ok()?;
        let mut queue = vec![root.clone()];
        let mut files = BTreeMap::new();
        let mut remaining = 192u64 * 1024 * 1024;
        let mut names = 1024 * 1024usize;
        let mut count = 0;
        while let Some(parent) = queue.pop() {
            for entry in fs::read_dir(parent).ok()? {
                count += 1;
                if count > 8192 {
                    return None;
                }
                let entry = entry.ok()?;
                let path = entry.path();
                let kind = profile::checked(&path).ok()?;
                if kind.is_dir() {
                    queue.push(path);
                    continue;
                }
                if !kind.is_file() {
                    return None;
                }
                let key = path.strip_prefix(&root).ok()?.to_str()?.replace('\\', "/");
                names = names.checked_sub(key.len())?;
                let bytes = bounded(&path, remaining.min(MAX_FILE))?;
                remaining -= bytes.len() as u64;
                files.insert(key, format!("{:x}", Sha256::digest(&bytes)));
            }
        }
        Some(Self { files })
    }

    pub(super) fn read(&self, root: &Path, key: &str, limit: u64) -> Option<Vec<u8>> {
        let expected = self.files.get(key)?;
        let path = local_file(root, key)?;
        let bytes = bounded(&path, limit.min(MAX_FILE))?;
        (format!("{:x}", Sha256::digest(&bytes)) == *expected).then_some(bytes)
    }

    pub(super) fn load(id: &str) -> Option<Self> {
        let path = filename(id, false)?;
        profile::checked(&path).ok()?;
        serde_json::from_slice(&bounded(&path, MAX_INDEX)?).ok()
    }

    pub(super) fn save(&self, id: &str) -> Option<()> {
        let path = filename(id, true)?;
        let dir = path.parent()?;
        let mut temp = tempfile::NamedTempFile::new_in(dir).ok()?;
        let bytes = serde_json::to_vec(self).ok()?;
        if bytes.len() as u64 > MAX_INDEX {
            return None;
        }
        temp.write_all(&bytes).ok()?;
        temp.persist(path).ok()?;
        Some(())
    }

    pub(super) fn forget(id: &str) {
        if let Some(path) = filename(id, false) {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_review_binds_bytes_and_filenames() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        fs::write(root.join("a.js"), "123").unwrap();
        let approved = Inventory::scan(root).unwrap();
        assert_eq!(approved.read(root, "a.js", 3).unwrap(), b"123");
        assert!(approved.read(root, "a.js", 2).is_none());
        fs::write(root.join("a.js"), "456").unwrap();
        fs::write(root.join("b.js"), "123").unwrap();
        assert!(approved.read(root, "a.js", 3).is_none());
        assert!(approved.read(root, "b.js", 3).is_none());
        assert!(filename("../escape", false).is_none());
    }

    #[test]
    #[cfg(unix)]
    fn links_are_rejected_before_an_extension_can_be_approved() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        fs::write(root.join("a"), "x").unwrap();
        std::os::unix::fs::symlink(root.join("a"), root.join("b")).unwrap();
        assert!(Inventory::scan(root).is_none());
    }
}
