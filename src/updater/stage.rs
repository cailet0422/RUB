//! A stage is a random private directory next to the application. Merely
//! placing a .new file there never arms an update. Only this process's verified
//! Stage can be committed, and we recheck its digest immediately before rename.
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tempfile::TempDir;

use super::channel::Release;
use crate::util;

pub(super) const PROBE_OK: i32 = 73;
const MAX_BYTES: u64 = 768 * 1024 * 1024;
const PREFIX: &str = ".rub-update-";
const BACKUP: &str = "previous";
const BACKUP_ENV: &str = "RUB_UPDATE_PREVIOUS";

pub(super) struct Stage {
    dir: TempDir,
    path: PathBuf,
    digest: String,
}

pub(super) fn can_write() -> bool {
    util::app_exe()
        .ok()
        .and_then(|path| {
            let parent = path.parent()?;
            tempfile::Builder::new()
                .prefix(PREFIX)
                .tempdir_in(parent)
                .ok()
        })
        .is_some()
}

fn check_size(size: Option<u64>) -> Result<(), String> {
    if size.is_some_and(|n| n == 0 || n > MAX_BYTES) {
        return Err("Invalid update size".into());
    }
    Ok(())
}

fn receive(
    parent: &Path,
    mut reader: impl Read,
    expected: &str,
    size: Option<u64>,
    cancelled: &AtomicBool,
    progress: &dyn Fn(f64),
) -> Result<Stage, String> {
    check_size(size)?;
    let dir = tempfile::Builder::new()
        .prefix(PREFIX)
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?;
    let path = dir
        .path()
        .join(if cfg!(windows) { "rub.exe" } else { "rub" });
    let mut file = File::create_new(&path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut bytes = 0u64;
    let mut buffer = vec![0u8; 128 * 1024];
    let mut last = Instant::now();
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Err("Cancelled".into());
        }
        let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > size.unwrap_or(MAX_BYTES) {
            return Err("Excess update data".into());
        }
        hash.update(&buffer[..n]);
        file.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        if let Some(total) = size
            && last.elapsed() > Duration::from_millis(300)
        {
            progress((bytes as f64 / total as f64) * 0.96);
            last = Instant::now();
        }
    }
    if bytes == 0 || size.is_some_and(|n| n != bytes) {
        return Err("Truncated update".into());
    }
    if format!("{:x}", hash.finalize()) != expected {
        return Err("SHA-256 mismatch. The installed application was left intact.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);
    Ok(Stage {
        dir,
        path,
        digest: expected.into(),
    })
}

pub(super) fn download(
    rel: &Release,
    cancelled: &AtomicBool,
    progress: &dyn Fn(f64),
) -> Result<Stage, String> {
    check_size(rel.size)?;
    let exe = util::app_exe().map_err(|e| e.to_string())?;
    let response = super::agent()
        .get(&rel.url())
        .header("User-Agent", "RUB-updater")
        .header("Accept-Encoding", "identity")
        .config()
        .timeout_global(Some(Duration::from_secs(30 * 60)))
        .build()
        .call()
        .map_err(|e| e.to_string())?;
    let length = response
        .headers()
        .get("content-length")
        .and_then(|h| h.to_str().ok()?.parse::<u64>().ok());
    if let (Some(a), Some(b)) = (rel.size, length)
        && a != b
    {
        return Err("Mismatched update size".into());
    }
    let stage = receive(
        exe.parent().ok_or("Missing application directory")?,
        response.into_body().into_reader(),
        &rel.digest,
        rel.size.or(length),
        cancelled,
        progress,
    )?;
    progress(0.97);
    if cancelled.load(Ordering::Acquire) {
        return Err("Cancelled".into());
    }
    stage.probe(&rel.version, cancelled)?;
    Ok(stage)
}

impl Stage {
    fn verify(&self) -> Result<(), String> {
        let meta = self.path.symlink_metadata().map_err(|e| e.to_string())?;
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Err("Invalid staged file".into());
        }
        let mut hasher = Sha256::new();
        let file = File::open(&self.path).map_err(|e| e.to_string())?;
        std::io::copy(&mut file.take(MAX_BYTES + 1), &mut hasher).map_err(|e| e.to_string())?;
        if format!("{:x}", hasher.finalize()) != self.digest {
            return Err("The staged executable changed after download".into());
        }
        Ok(())
    }

    // Run before closing any windows. This detects incompatible glibc, a
    // missing WebKit/GStreamer DLL or an incomplete Windows runtime bundle.
    fn probe(&self, version: &str, cancelled: &AtomicBool) -> Result<(), String> {
        self.verify()?;
        let mut command = Command::new(&self.path);
        command
            .args(["--rub-update-probe", version])
            .current_dir(self.dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        super::prepare_successor(&mut command);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("Update runtime check failed. {e}"))?;
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                if status.code() == Some(PROBE_OK) {
                    return Ok(());
                }
                return Err(format!(
                    "Runtime check failed ({status}). Check system libraries before updating."
                ));
            }
            if start.elapsed() > Duration::from_secs(180) || cancelled.load(Ordering::Acquire) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Update runtime check cancelled or timed out".into());
            }
            std::thread::sleep(Duration::from_millis(80));
        }
    }

    fn replace(
        self,
        exe: &Path,
        start: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
    ) -> Result<(), String> {
        let previous = self.dir.path().join(BACKUP);
        self.verify()?;
        fs::rename(exe, &previous).map_err(|e| e.to_string())?;
        let change = fs::rename(&self.path, exe).and_then(|()| start(exe, self.dir.path()));
        if let Err(e) = change {
            // Never let TempDir cleanup delete the original if rollback fails.
            let _ = self.dir.keep();
            if exe.exists() && !self.path.exists() {
                fs::rename(exe, &self.path)
                    .map_err(|err| format!("Rollback failed. {err}. Original {previous:?}"))?;
            }
            fs::rename(&previous, exe)
                .map_err(|err| format!("Rollback failed. {err}. Original {previous:?}"))?;
            let _ = fs::remove_file(&self.path);
            if let Some(parent) = previous.parent() {
                let _ = fs::remove_dir(parent);
            }
            return Err(e.to_string());
        }
        // On Windows a running image may only be removed after its last
        // process exits. Leave just the previous image for the successor.
        if fs::remove_file(&previous).is_err() {
            let _ = self.dir.keep();
        }
        Ok(())
    }

    pub(super) fn apply(self, restart: bool) -> Result<(), String> {
        let exe = util::app_exe().map_err(|e| e.to_string())?;
        self.replace(&exe, |path, dir| {
            let mut command = super::restart_command(path, restart);
            command.env(BACKUP_ENV, dir.file_name().unwrap_or_default());
            command.spawn().map(|_| ())
        })
    }
}

pub(super) fn cleanup_previous() {
    let Some(name) = std::env::var_os(BACKUP_ENV) else {
        return;
    };
    let Some(suffix) = name.to_str().and_then(|s| s.strip_prefix(PREFIX)) else {
        return;
    };
    if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return;
    }
    let Ok(exe) = util::app_exe() else { return };
    let Some(parent) = exe.parent() else { return };
    let dir = parent.join(name);
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return;
    }
    let previous = dir.join(BACKUP);
    for _ in 0..10 {
        if !previous.exists() || fs::remove_file(&previous).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    let _ = fs::remove_dir(dir);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn digest(data: &[u8]) -> String {
        format!("{:x}", Sha256::digest(data))
    }

    #[test]
    fn bad_digest_size_cancel_and_drop_leave_no_stage() {
        let dir = tempfile::tempdir().unwrap();
        let body = b"payload";
        let hash = digest(body);
        let stage = |s: Option<u64>, d: &str, c: bool| {
            receive(dir.path(), &body[..], d, s, &AtomicBool::new(c), &|_| {})
        };
        assert!(stage(None, &hash, true).is_err());
        for size in [0, 2, 99, MAX_BYTES + 1] {
            assert!(stage(Some(size), &hash, false).is_err());
        }
        assert!(stage(None, &digest(b"other"), false).is_err());
        drop(stage(Some(7), &hash, false).unwrap());
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }

    #[test]
    fn rechecks_staged_bytes_rolls_back_and_applies_only_verified_updates() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("rub.exe");
        fs::write(&exe, b"stable").unwrap();
        let candidate = || {
            receive(
                dir.path(),
                &b"beta"[..],
                &digest(b"beta"),
                None,
                &AtomicBool::new(false),
                &|_| {},
            )
            .unwrap()
        };
        let tampered = candidate();
        fs::write(&tampered.path, b"modified").unwrap();
        assert!(tampered.replace(&exe, |_, _| panic!()).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"stable");
        assert!(
            candidate()
                .replace(
                    &exe,
                    |_, _| Err(std::io::ErrorKind::PermissionDenied.into())
                )
                .is_err()
        );
        assert_eq!(fs::read(&exe).unwrap(), b"stable");
        candidate()
            .replace(&exe, |path, _| {
                assert_eq!(fs::read(path)?, b"beta");
                Ok(())
            })
            .unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"beta");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }
}

#[cfg(test)]
#[path = "../../tests/updates/roundtrip.rs"]
mod roundtrip;
