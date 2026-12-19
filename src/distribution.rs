//! Replace the Windows executable together with its build-matched ANGLE DLLs.
//! Stage on the destination volume. Roll back the whole set on a sharing
//! violation (common for in-use DLLs) or other file-system error.
use std::fs;
use std::io;
use std::path::Path;

pub const PROGRAM_FILES: [&str; 3] = ["libEGL.dll", "libGLESv2.dll", "rub.exe"];

pub fn install_set(source_exe: &Path, directory: &Path) -> io::Result<u64> {
    install_files(source_exe, directory, &PROGRAM_FILES)
}

pub fn install_bundle(source_exe: &Path, directory: &Path) -> io::Result<u64> {
    install_files(source_exe, directory, &["rub.exe"])
}

fn install_files(source_exe: &Path, directory: &Path, files: &[&str]) -> io::Result<u64> {
    let source = source_exe.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut bytes = 0;
    let stage = tempfile::Builder::new()
        .prefix(".rub-install-")
        .tempdir_in(directory)?;
    let old = stage.path().join("previous");
    fs::create_dir(&old)?;
    for &name in files {
        let from = if name == "rub.exe" {
            source_exe.to_path_buf()
        } else {
            source.join(name)
        };
        if !fs::symlink_metadata(&from)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Invalid package file {name}"),
            ));
        }
        bytes += fs::copy(&from, stage.path().join(name))?;
    }
    if fs::canonicalize(source_exe)? == fs::canonicalize(directory)?.join("rub.exe") {
        return Ok(bytes);
    }
    let mut replaced = Vec::new();
    let mut saved = Vec::new();
    let result = (|| -> io::Result<()> {
        for &name in files {
            let target = directory.join(name);
            if target.try_exists()? {
                if !fs::symlink_metadata(&target)?.is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("Invalid target {name}"),
                    ));
                }
                fs::rename(&target, old.join(name))?;
                saved.push(name);
            }
            fs::rename(stage.path().join(name), &target)?;
            replaced.push(name);
        }
        Ok(())
    })();
    if let Err(err) = result {
        let mut damaged = false;
        for name in replaced.into_iter().rev() {
            damaged |= fs::remove_file(directory.join(name)).is_err();
        }
        for name in saved.into_iter().rev() {
            damaged |= fs::rename(old.join(name), directory.join(name)).is_err();
        }
        if damaged {
            let path = stage.keep();
            return Err(io::Error::new(
                err.kind(),
                format!("{err}. Recovery files in {}", path.display()),
            ));
        }
        return Err(err);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundle_only_replaces_the_launcher() {
        let app = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let exe = app.path().join("RUB-Setup.exe");
        fs::write(&exe, b"bundled").unwrap();
        fs::write(dest.path().join("libEGL.dll"), b"unrelated").unwrap();
        assert_eq!(install_bundle(&exe, dest.path()).unwrap(), 7);
        assert_eq!(fs::read(dest.path().join("rub.exe")).unwrap(), b"bundled");
        assert_eq!(fs::read(dest.path().join("libEGL.dll")).unwrap(), b"unrelated");
    }

    #[test]
    fn deploys_renamed_exe_and_both_libraries() {
        let app = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let exe = app.path().join("RUB-Setup.exe");
        fs::write(&exe, b"exe").unwrap();
        for file in &PROGRAM_FILES[..2] {
            fs::write(app.path().join(file), b"dll").unwrap();
        }
        assert_eq!(install_set(&exe, dest.path()).unwrap(), 9);
        assert_eq!(fs::read(dest.path().join("rub.exe")).unwrap(), b"exe");
        for file in &PROGRAM_FILES[..2] {
            assert_eq!(fs::read(dest.path().join(file)).unwrap(), b"dll");
        }
    }

    #[test]
    fn partial_package_or_locked_target_preserves_existing_install() {
        let app = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let exe = app.path().join("rub.exe");
        let existing = dest.path().join("libEGL.dll");
        fs::write(&existing, b"old").unwrap();
        fs::write(&exe, b"exe").unwrap();
        fs::write(app.path().join("libEGL.dll"), b"new").unwrap();
        assert!(install_set(&exe, dest.path()).is_err());
        assert_eq!(fs::read(&existing).unwrap(), b"old");
        fs::write(app.path().join("libGLESv2.dll"), b"new").unwrap();
        fs::create_dir(dest.path().join("rub.exe")).unwrap();
        assert!(install_set(&exe, dest.path()).is_err());
        assert_eq!(fs::read(&existing).unwrap(), b"old");
        assert!(!dest.path().join("libGLESv2.dll").exists());
    }
}
