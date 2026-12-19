//! WebView2 may silently reinstall any directory in its registry. Never write
//! there, even when the user is disabling an extension or moving a toolbar pin.
use std::{
    collections::HashMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use tempfile::{NamedTempFile, TempDir};

use super::{package_id, read_manifest, runtime};
use crate::store::ExtRegistry;

const ROOT: &str = "extensions-servo";
const REGISTRY: &str = "extensions-servo.json";
const MAX_REGISTRY: u64 = 16 * 1024 * 1024;

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid extension file, path or size")
}

// Callers start with a canonical profile or user-selected folder. Do not
// follow registry symlinks, directory junctions, or nested package links.
pub(super) fn checked(path: &Path) -> io::Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { // FILE_ATTRIBUTE_REPARSE_POINT
            return Err(invalid());
        }
    }
    if meta.is_symlink() || path.canonicalize()? != path {
        return Err(invalid());
    }
    Ok(meta)
}

fn root(profile: &Path, name: &str, create: bool) -> io::Result<PathBuf> {
    let path = profile.canonicalize()?.join(name);
    if create && let Err(err) = fs::create_dir(&path) && err.kind() != io::ErrorKind::AlreadyExists {
        return Err(err);
    }
    if !checked(&path)?.is_dir() {
        return Err(invalid());
    }
    Ok(path)
}

fn child(root: &Path, name: &str) -> Option<PathBuf> {
    // Both hosts generate single-component package names, including for
    // user-selected local folders. No UNC paths, drive prefixes or ADS.
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')) {
        return None;
    }
    let path = root.join(name);
    checked(&path).ok()?.is_dir().then_some(path)
}

pub(super) fn directory(profile: &Path, name: &str) -> Option<PathBuf> {
    child(&root(profile, ROOT, false).ok()?, name)
}

pub(crate) fn icon(profile: &Path, name: &str, file: &str) -> Option<PathBuf> {
    let package = directory(profile, name)?;
    runtime::local_file(&package, file)
}

pub(super) fn permissions(profile: &Path, create: bool) -> Option<PathBuf> {
    root(profile, "extension-permissions", create).ok()
}

pub(super) fn stage(profile: &Path) -> io::Result<TempDir> {
    tempfile::Builder::new().prefix("pkg-").rand_bytes(24).tempdir_in(root(profile, ROOT, true)?)
}

fn read(path: &Path) -> io::Result<ExtRegistry> {
    let meta = checked(path)?;
    if !meta.is_file() || meta.len() > MAX_REGISTRY {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(MAX_REGISTRY + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_REGISTRY {
        return Err(invalid());
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn write(profile: &Path, registry: &ExtRegistry, first: bool) -> io::Result<()> {
    let path = profile.join(REGISTRY);
    let bytes = serde_json::to_vec_pretty(registry)?;
    if bytes.len() as u64 > MAX_REGISTRY {
        return Err(invalid());
    }
    let mut temp = NamedTempFile::new_in(profile)?;
    temp.write_all(&bytes)?;
    if first {
        temp.persist_noclobber(path)?;
    } else {
        temp.persist(path)?;
    }
    Ok(())
}

pub(crate) fn save(profile: &Path, registry: &ExtRegistry) -> io::Result<()> {
    let profile = profile.canonicalize()?;
    let file = profile.join(REGISTRY);
    match fs::symlink_metadata(&file) {
        Ok(_) if !checked(&file)?.is_file() => Err(invalid()),
        Ok(_) => write(&profile, registry, false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => write(&profile, registry, true),
        Err(e) => Err(e),
    }
}

pub(crate) fn open(profile: &Path, pins: &[String]) -> ExtRegistry {
    let Ok(profile) = profile.canonicalize() else { return ExtRegistry::default() };
    let path = profile.join(REGISTRY);
    // A saved empty list is intentional. Never revive removed packages or
    // apply a different channel's permissions to an existing Servo profile.
    match fs::symlink_metadata(&path) {
        Ok(_) => read(&path).unwrap_or_default(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => import(&profile, pins).unwrap_or_default(),
        Err(_) => ExtRegistry::default(),
    }
}

fn import(profile: &Path, pins: &[String]) -> io::Result<ExtRegistry> {
    let legacy = match read(&profile.join("extensions.json")) {
        Ok(items) => items,
        Err(e) if e.kind() == io::ErrorKind::NotFound => ExtRegistry::default(),
        Err(e) => return Err(e),
    };
    let mut registry = ExtRegistry::default();
    let mut staged = Vec::new();
    let mut ids = HashMap::new();
    if !legacy.items.is_empty() {
        let source = root(profile, "extensions", false)?;
        let mut budget = Budget { entries: 16_384, bytes: 256 * 1024 * 1024 };
        for mut item in legacy.items.into_iter().take(256) {
            if !runtime::valid_id(&item.id) || ids.contains_key(&item.id) {
                continue;
            }
            let Some(from) = child(&source, &item.dir) else { continue };
            let folder = stage(profile)?;
            if copy_dir(&from, folder.path(), Some(&mut budget)).is_err() || read_manifest(folder.path()).is_err() {
                continue;
            }
            item.dir = folder.path().file_name().and_then(|name| name.to_str()).ok_or_else(invalid)?.to_owned();
            let new_id = package_id(&item.dir);
            ids.insert(item.id, new_id.clone());
            item.id = new_id;
            item.enabled = false;
            item.servo_approved = false;
            registry.items.push(item);
            staged.push(folder);
        }
    }
    registry.pinned = pins.iter().filter_map(|id| ids.remove(id)).collect();
    // Save once, with no clobber. A failure rolls back all staged copies.
    write(profile, &registry, true)?;
    for folder in staged {
        let _ = folder.keep();
    }
    Ok(registry)
}

struct Budget {
    entries: usize,
    bytes: u64,
}

pub(super) fn copy_folder(src: &Path, dst: &Path) -> io::Result<()> {
    copy_dir(src, dst, None)
}

fn copy_dir(src: &Path, dst: &Path, mut migration: Option<&mut Budget>) -> io::Result<()> {
    let mut queue = vec![(src.to_owned(), dst.to_owned())];
    let mut remaining = 192 * 1024 * 1024u64;
    let mut count = 0;
    while let Some((parent, destination)) = queue.pop() {
        if !checked(&parent)?.is_dir() || !checked(&destination)?.is_dir() {
            return Err(invalid());
        }
        for entry in fs::read_dir(parent)? {
            let entry = entry?;
            let name = entry.file_name();
            if migration.is_none() && (name == ".git" || name == "node_modules") {
                continue;
            }
            count += 1;
            if count > 8192 {
                return Err(invalid());
            }
            if let Some(budget) = migration.as_deref_mut() {
                budget.entries = budget.entries.checked_sub(1).ok_or_else(invalid)?;
            }
            let from = entry.path();
            let to = runtime::asset_path(&destination, Path::new(&name)).ok_or_else(invalid)?;
            let kind = checked(&from)?;
            if kind.is_dir() {
                fs::create_dir(&to)?;
                queue.push((from, to));
            } else if kind.is_file() {
                let mut limit = remaining.min(48 * 1024 * 1024);
                if let Some(budget) = migration.as_deref_mut() {
                    limit = limit.min(budget.bytes);
                }
                if kind.len() > limit {
                    return Err(invalid());
                }
                let mut output = fs::File::create_new(to)?;
                let size = io::copy(&mut fs::File::open(from)?.take(limit + 1), &mut output)?;
                if size > limit {
                    return Err(invalid());
                }
                remaining -= size;
                if let Some(budget) = migration.as_deref_mut() {
                    budget.bytes -= size;
                }
            } else {
                return Err(invalid());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn seed(profile: &Path, dirs: &[&str]) -> Vec<String> {
        let ids: Vec<_> = dirs.iter().enumerate().map(|(i, _)| char::from(b'a' + i as u8).to_string().repeat(32)).collect();
        let items: Vec<_> = dirs.iter().enumerate().map(|(i, dir)| {
            json!({"id":ids[i], "dir":dir, "enabled":i != 0, "servo_approved":true, "source":"local"})
        }).collect();
        fs::write(profile.join("extensions.json"), json!({"items":items}).to_string()).unwrap();
        ids
    }

    fn fixture(package: &Path) {
        fs::create_dir_all(package.join("pages")).unwrap();
        fs::write(package.join("manifest.json"), r#"{"manifest_version":3,"name":"Test","version":"1"}"#).unwrap();
        fs::write(package.join("pages/file"), "original").unwrap();
    }

    #[test]
    fn webview2_extension_tabs_reopen_on_the_review_page() {
        use crate::protocol::{ORIGIN, from_saved};
        let old = format!("chrome-extension://{}/start.html?token=private#local", "a".repeat(32));
        assert_eq!(from_saved(&old), format!("{ORIGIN}/extensions"));
        let ordinary = format!("https://example.org/?q={old}");
        assert_eq!(from_saved(&ordinary), ordinary);
    }

    #[test]
    fn separate_registries_keep_disabled_state_pins_and_files_across_channel_changes() {
        let folder = tempfile::tempdir().unwrap();
        let profile = folder.path();
        let stable = profile.join("extensions");
        fixture(&stable.join("first"));
        fixture(&stable.join("second"));
        let mut pins = seed(profile, &["first", "second"]);
        pins.reverse();
        let original = fs::read(profile.join("extensions.json")).unwrap();
        let mut beta = open(profile, &pins);
        assert_eq!(beta.items.len(), 2);
        assert!(beta.items.iter().all(|item| !item.enabled && !item.servo_approved && !pins.contains(&item.id)));
        assert_eq!(beta.pinned, [beta.items[1].id.clone(), beta.items[0].id.clone()]);
        let copied = directory(profile, &beta.items[0].dir).unwrap();
        let file = copied.join("pages/file");
        assert_eq!(fs::read(&file).unwrap(), b"original");

        // Enable and edit only the beta copy of a disabled stable extension.
        beta.items[0].enabled = true;
        beta.items[0].servo_approved = true;
        beta.pinned.remove(0);
        fs::write(&file, "beta").unwrap();
        save(profile, &beta).unwrap();
        assert_eq!(fs::read(stable.join("first/pages/file")).unwrap(), b"original");
        assert_eq!(fs::read(profile.join("extensions.json")).unwrap(), original);
        assert!(!read(&profile.canonicalize().unwrap().join("extensions.json")).unwrap().items[0].enabled);

        // Going back to stable cannot reset the beta pins, ID or contents either.
        fs::write(stable.join("first/pages/file"), "stable").unwrap();
        let again = open(profile, &[]);
        assert_eq!(again.pinned, beta.pinned);
        assert_eq!(again.items[0].id, beta.items[0].id);
        assert!(again.items[0].enabled && again.items[0].servo_approved);
        assert_eq!(fs::read(&file).unwrap(), b"beta");

        // Clearing the beta list does not delete WebView2's registration or
        // reimport its contents on the next launch.
        save(profile, &ExtRegistry::default()).unwrap();
        fs::remove_dir_all(copied).unwrap();
        assert!(open(profile, &pins).items.is_empty());
        assert_eq!(fs::read(stable.join("first/pages/file")).unwrap(), b"stable");
        assert_eq!(fs::read(profile.join("extensions.json")).unwrap(), original);
    }

    #[test]
    fn invalid_names_never_resolve_to_non_packages() {
        let folder = tempfile::tempdir().unwrap();
        let profile = folder.path();
        fixture(&profile.join("outside"));
        fixture(&profile.join("extensions/valid"));
        let pins = seed(profile, &["../outside", "..\\outside", "C:outside", "/outside", "valid/.", "valid"]);
        let beta = open(profile, &pins);
        assert_eq!(beta.items.len(), 1);
        assert!(icon(profile, &beta.items[0].dir, "../manifest.json").is_none());
        assert!(directory(profile, "../outside").is_none());
        assert_eq!(beta.items[0].id, package_id(&beta.items[0].dir));
    }

    #[cfg(unix)]
    #[test]
    fn package_links_jumped_roots_and_registry_aliases_are_rejected() {
        use std::os::unix::fs::symlink;
        let folder = tempfile::tempdir().unwrap();
        let profile = folder.path();
        fixture(&profile.join("outside"));
        fixture(&profile.join("extensions/bad"));
        symlink("../outside", profile.join("extensions/jump")).unwrap();
        symlink("../../outside", profile.join("extensions/bad/jump")).unwrap();
        let pins = seed(profile, &["jump", "bad"]);
        let original = fs::read(profile.join("extensions.json")).unwrap();
        assert!(open(profile, &pins).items.is_empty());
        let root = profile.join(ROOT);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        fs::remove_dir(&root).unwrap();
        symlink("extensions", &root).unwrap();
        symlink("extensions", profile.join("extension-permissions")).unwrap();
        assert!(stage(profile).is_err());
        assert!(directory(profile, "bad").is_none());
        assert!(permissions(profile, true).is_none());
        fs::remove_file(profile.join(REGISTRY)).unwrap();
        symlink("extensions.json", profile.join(REGISTRY)).unwrap();
        assert!(open(profile, &pins).items.is_empty());
        assert!(save(profile, &ExtRegistry::default()).is_err());
        assert_eq!(fs::read(profile.join("extensions.json")).unwrap(), original);
    }
}
