//! Resolve a private per-user cache. No executable is loaded from staging.
//! A publisher can replace the outer EXE without touching running engines.

use crate::{Manifest, Record, invalid, private_metadata};
use ruzstd::decoding::StreamingDecoder;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(any(windows, test))]
mod retention;

const MARKER: &str = "runtime.manifest";

pub fn root() -> io::Result<PathBuf> {
    let account = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| invalid("LOCALAPPDATA is missing"))?;
    let path = account.join("RUB-runtime");
    if !account.is_dir() {
        return Err(invalid("The local profile directory does not exist"));
    }
    Ok(path)
}

fn create_directory(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(dir)
    }
    #[cfg(not(unix))]
    fs::create_dir(dir)
}

fn lock(root: &Path) -> io::Result<File> {
    if let Err(e) = create_directory(root)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    if !private_metadata(root)?.is_dir() {
        return Err(invalid("Not a local RUB cache directory"));
    }
    let path = root.join("launch.lock");
    if fs::exists(&path)? && !private_metadata(&path)?.is_file() {
        return Err(invalid("Invalid RUB cache lock"));
    }
    let mut options = OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options
        .read(true)
        .write(true)
        .truncate(false)
        .create(true)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

fn complete(dir: &Path, manifest: &Manifest<'_>) -> io::Result<bool> {
    if !private_metadata(dir)?.is_dir() {
        return Err(invalid("Invalid RUB runtime directory"));
    }
    let mut buffer = vec![0; crate::BLOCK];
    let mut count = 0;
    let mut valid = true;
    let mut marker = false;
    // Examining only the manifest's paths could miss an injected plugin or
    // a new DLL that shadows a Windows system module.
    for prefix in ["", "plugins/", "licenses/"] {
        let subdir = dir.join(prefix);
        if !prefix.is_empty() && !subdir.try_exists()? {
            continue;
        }
        if !private_metadata(&subdir)?.is_dir() {
            return Err(invalid("Invalid RUB runtime subdirectory"));
        }
        for item in fs::read_dir(subdir)? {
            let item = item?;
            let name = item
                .file_name()
                .into_string()
                .map_err(|_| invalid("Invalid file name"))?;
            let path = item.path();
            let meta = private_metadata(&path)?;
            if prefix.is_empty() && matches!(name.as_str(), "plugins" | "licenses") && meta.is_dir()
            {
                continue;
            }
            if !meta.is_file() {
                return Err(invalid("Unexpected directory in RUB runtime"));
            }
            if prefix.is_empty() && name == MARKER {
                marker = meta.len() == manifest.text.len() as u64
                    && fs::read(path)? == manifest.text.as_bytes();
                continue;
            }
            let record = manifest
                .files
                .get(format!("{prefix}{name}").as_str())
                .ok_or_else(|| invalid("Unexpected file in RUB runtime"))?;
            count += 1;
            if valid {
                valid = manifest.verify_file(&path, record, &mut buffer)?;
            }
        }
    }
    Ok(valid && marker && count == manifest.files.len())
}

fn extract(executable: &Path, dir: &Path, manifest: &Manifest<'_>) -> io::Result<()> {
    let mut exe = File::open(executable)?;
    let pos = exe
        .metadata()?
        .len()
        .checked_sub(manifest.payload.size)
        .filter(|&v| v != 0)
        .ok_or_else(|| invalid("Truncated RUB bundle"))?;
    exe.seek(SeekFrom::Start(pos))?;
    // Authenticate compressed input before giving it to the decoder.
    if Record::read(&mut exe)? != manifest.payload {
        return Err(invalid("The RUB package is damaged. Download a new copy."));
    }
    exe.seek(SeekFrom::Start(pos))?;
    let mut decoder = StreamingDecoder::new(BufReader::with_capacity(256 * 1024, exe))
        .map_err(|_| invalid("Invalid compressed RUB package"))?;
    create_directory(&dir.join("plugins"))?;
    create_directory(&dir.join("licenses"))?;
    let mut buffer = vec![0; crate::BLOCK];
    for (name, entry) in &manifest.files {
        let out = File::create_new(dir.join(name))?;
        let record = Record::copy_buffered(decoder.by_ref().take(entry.size), &out, &mut buffer)?;
        if record != *entry {
            return Err(invalid(format!("Damaged RUB runtime file {name}")));
        }
        #[cfg(unix)]
        if *name == crate::ENGINE {
            use std::os::unix::fs::PermissionsExt;
            out.set_permissions(fs::Permissions::from_mode(0o700))?;
        }
    }
    if decoder.read(&mut [0])? != 0 {
        return Err(invalid("Extra data in RUB package"));
    }
    let mut marker = File::create_new(dir.join(MARKER))?;
    marker.write_all(manifest.text.as_bytes())?;
    marker.sync_all()
}

fn unique(root: &Path, label: &str) -> PathBuf {
    unique_at(root, label, SystemTime::now())
}

fn unique_at(root: &Path, label: &str, now: SystemTime) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};

    // Windows can give multiple callers the same wall-clock timestamp.
    // The sequence only distinguishes names, it does not publish state.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let stamp = now
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    root.join(format!(".{label}-{}-{stamp}-{seq}", std::process::id()))
}

#[test]
fn concurrent_paths_are_distinct_even_at_the_same_instant() {
    let all = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    (0..128)
                        .map(|_| unique_at(Path::new("."), "staging", UNIX_EPOCH))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter()
            .flat_map(|job| job.join().unwrap())
            .collect::<std::collections::HashSet<_>>()
    });
    assert_eq!(all.len(), 4 * 128);
}

/// Hold the shared cache's publication lock until the engine is mapped.
/// Waiting for a helper or keeping a browser window open never holds it.
pub fn with_runtime<T>(
    executable: &Path,
    root: &Path,
    manifest: &Manifest<'_>,
    start: impl FnOnce(&Path) -> io::Result<T>,
) -> io::Result<T> {
    let _lock = lock(root)?;
    let (runtime, _published) = install(executable, root, manifest)?;
    let child = start(&runtime)?;
    #[cfg(windows)]
    {
        // Maintenance is best effort and happens after the child starts.
        let _ = retention::after_start(root, manifest, _published, SystemTime::now());
    }
    Ok(child)
}

fn install(executable: &Path, root: &Path, manifest: &Manifest<'_>) -> io::Result<(PathBuf, bool)> {
    let destination = root.join(&manifest.digest);
    let repair = match complete(&destination, manifest) {
        Ok(true) => return Ok((destination, false)),
        Ok(false) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    let staging = unique(root, "staging");
    create_directory(&staging)?;
    let result = (|| {
        extract(executable, &staging, manifest)?;
        if repair {
            // Keep evidence of corruption and never delete an existing user's
            // directory. Keep each running engine's DLL paths stable.
            #[cfg(windows)]
            retention::check_idle(&destination)?;
            fs::rename(&destination, unique(root, "damaged"))?;
        }
        fs::rename(&staging, &destination)?;
        Ok((destination, true))
    })();
    if result.is_err() {
        // Only this invocation's unpublished staging area is disposable.
        let _ = fs::remove_dir_all(staging);
    }
    result
}
