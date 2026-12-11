//! Local, offline copies of a complete RUB profile. The caller owns the instance
//! lock and waits for every WebView process to exit before calling these functions.
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

type Result<T> = std::result::Result<T, String>;
const MANIFEST: &str = "rub-backup.json";
const FORMAT: &str = "RUB profile backup";
const MAX_FILES: usize = 200_000;
const MAX_FILE: u64 = 32 * 1024 * 1024 * 1024;
const MAX_TOTAL: u64 = 128 * 1024 * 1024 * 1024;
const MAX_MANIFEST: u64 = 64 * 1024 * 1024;
static SERIAL: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    pub app_version: String,
    pub platform: String,
    pub created_at: u64,
    pub original_profile: String,
    pub files: BTreeMap<String, Entry>,
    pub total_bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct RestoreReport {
    pub files: usize,
    pub total_bytes: u64,
    pub previous_profile: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct RestoreJournal {
    profile: PathBuf,
    stage: PathBuf,
    previous: PathBuf,
}

fn profile_location(profile: &Path) -> Result<PathBuf> {
    let parent = profile.parent().ok_or("프로필의 상위 폴더를 찾을 수 없습니다.")?
        .canonicalize().map_err(|e| fail("프로필의 상위 폴더를 확인하지 못했습니다", e))?;
    let name = profile.file_name().and_then(|n| n.to_str()).ok_or("프로필 이름을 확인하지 못했습니다.")?;
    if !valid_name(name) || name.contains('/') { return Err("프로필 이름이 올바르지 않습니다.".into()); }
    Ok(parent.join(name))
}

fn journal_path(profile: &Path) -> Result<PathBuf> {
    let profile = profile_location(profile)?;
    let name = profile.file_name().and_then(|n| n.to_str()).ok_or("프로필 이름을 확인하지 못했습니다.")?;
    Ok(profile.with_file_name(format!(".{name}.rub-restore-journal.json")))
}

pub fn recovery_pending(profile: &Path) -> bool {
    journal_path(profile).is_ok_and(|p| fs::symlink_metadata(p).is_ok())
}

fn checked_journal_path(profile: &Path, path: &Path, purpose: &str) -> bool {
    let Some(profile_name) = profile.file_name().and_then(|n| n.to_str()) else { return false };
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return false };
    let prefix = format!(".{profile_name}.rub-{purpose}-");
    path.parent() == profile.parent() && name.strip_prefix(&prefix).is_some_and(|tail| {
        !tail.is_empty() && tail.bytes().all(|c| c.is_ascii_digit() || c == b'-')
    })
}

/// Called under the normal profile's instance lock before any Store/WebView opens.
pub fn recover(profile: &Path) -> Result<()> {
    let location = profile_location(profile)?;
    let path = journal_path(&location)?;
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(fail("프로필 복구 기록을 확인하지 못했습니다", error)),
    };
    if !meta.is_file() || reparse(&meta) || meta.len() > 64 * 1024 {
        return Err("프로필 복구 기록이 올바르지 않습니다.".into());
    }
    let journal: RestoreJournal = serde_json::from_slice(&fs::read(&path).map_err(|e| fail("프로필 복구 기록을 읽지 못했습니다", e))?)
        .map_err(|_| "프로필 복구 기록 형식이 올바르지 않습니다.")?;
    if journal.profile != location
        || !checked_journal_path(&location, &journal.stage, "restore")
        || !checked_journal_path(&location, &journal.previous, "previous")
    {
        return Err("프로필 복구 경로가 올바르지 않습니다.".into());
    }
    if !location.exists() {
        let original = fs::symlink_metadata(&journal.previous).map_err(|e| fail("보존된 프로필을 찾지 못했습니다", e))?;
        if !original.is_dir() || reparse(&original) { return Err("보존된 프로필 폴더가 올바르지 않습니다.".into()); }
        fs::rename(&journal.previous, &location).map_err(|e| fail("원래 프로필을 되돌리지 못했습니다", e))?;
    }
    let current = fs::symlink_metadata(&location).map_err(|e| fail("복구한 프로필을 확인하지 못했습니다", e))?;
    if !current.is_dir() || reparse(&current) { return Err("복구한 프로필 폴더가 올바르지 않습니다.".into()); }
    fs::remove_file(path).map_err(|e| fail("프로필 복구 기록을 마무리하지 못했습니다", e))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn sibling(path: &Path, purpose: &str) -> Result<PathBuf> {
    let parent = path.parent().ok_or("프로필의 상위 폴더를 찾을 수 없습니다.")?;
    let name = path.file_name().and_then(|v| v.to_str()).ok_or("파일 이름을 읽을 수 없습니다.")?;
    Ok(parent.join(format!(".{name}.rub-{purpose}-{}-{}-{}", std::process::id(), now(), SERIAL.fetch_add(1, Ordering::Relaxed))))
}

fn fail(context: &str, error: impl std::fmt::Display) -> String {
    format!("{context}: {error}")
}

fn reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn checked_root(profile: &Path) -> Result<PathBuf> {
    let meta = fs::symlink_metadata(profile).map_err(|e| fail("프로필 폴더를 확인하지 못했습니다", e))?;
    if !meta.is_dir() || reparse(&meta) {
        return Err("일반 프로필 폴더만 백업하거나 복원할 수 있습니다.".into());
    }
    profile.canonicalize().map_err(|e| fail("프로필 경로를 확인하지 못했습니다", e))
}

fn archive_path(path: &Path, profile: &Path) -> Result<PathBuf> {
    let name = path.file_name().ok_or("백업 파일 이름이 없습니다.")?;
    let parent = path.parent().filter(|v| !v.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let parent = parent.canonicalize().map_err(|e| fail("백업 파일 폴더를 확인하지 못했습니다", e))?;
    if parent.starts_with(profile) {
        return Err("백업 파일은 RUB 프로필 폴더 바깥에 저장해 주세요.".into());
    }
    let absolute = parent.join(name);
    if let Ok(meta) = fs::symlink_metadata(&absolute) {
        if !meta.is_file() || reparse(&meta) {
            return Err("일반 ZIP 파일만 사용할 수 있습니다.".into());
        }
    }
    Ok(absolute)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 4096 && name.split('/').all(|component| {
        let stem = component.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
        !matches!(component, "" | "." | "..")
            && !component.ends_with(['.', ' '])
            && !component.chars().any(|c| c.is_control() || matches!(c, '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*'))
            && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" |
                "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9" | "COM¹" | "COM²" | "COM³" |
                "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9" | "LPT¹" | "LPT²" | "LPT³")
    })
}

fn excluded(relative: &Path, is_dir: bool) -> bool {
    let names: Vec<_> = relative.components().map(|v| v.as_os_str().to_string_lossy().to_ascii_lowercase()).collect();
    if names.first().is_some_and(|n| n == "webview") {
        let browser_root = names.len() == 3 && names[1] == "ebwebview";
        let browser_profile = names.len() == 4 && names[1] == "ebwebview"
            && (names[2] == "default" || names[2].starts_with("profile "));
        if is_dir && (browser_root || browser_profile) && names.last().is_some_and(|n| matches!(n.as_str(),
            "cache" | "code cache" | "gpucache" | "grshadercache" | "shadercache" |
            "dawngraphitecache" | "dawnwebgpucache" | "crashpad" | "browsermetrics")) {
            return true;
        }
        if !is_dir && names.last().is_some_and(|n| matches!(n.as_str(), "lock" | "singletonlock" | "singletoncookie" | "singletonsocket" | "devtoolsactiveport")) {
            return true;
        }
    }
    if names.len() == 1 {
        let n = &names[0];
        return n.ends_with(".log") || n.ends_with(".tmp") || n.ends_with(".tmp~")
            || (n.starts_with("session-") && n.ends_with(".bak"))
            || n.starts_with("session.restore.")
            || n.starts_with("session-stellive.")
            || n.starts_with("session-stellive-");
    }
    false
}

fn walk(root: &Path, dir: &Path, files: &mut Vec<(String, PathBuf, u64)>, total: &mut u64) -> Result<()> {
    for item in fs::read_dir(dir).map_err(|e| fail("프로필 폴더를 읽지 못했습니다", e))? {
        let item = item.map_err(|e| fail("프로필 항목을 확인하지 못했습니다", e))?;
        let path = item.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| fail("프로필 항목을 확인하지 못했습니다", e))?;
        let relative = path.strip_prefix(root).map_err(|_| "잘못된 프로필 경로입니다.")?;
        if excluded(relative, meta.is_dir()) { continue; }
        if reparse(&meta) {
            return Err("프로필에 연결된 폴더나 심볼릭 링크가 있어 백업을 중단했습니다.".into());
        }
        if meta.is_dir() {
            walk(root, &path, files, total)?;
        } else if meta.is_file() {
            let name = relative.to_str().ok_or("프로필 파일 이름을 UTF-8로 읽을 수 없습니다.")?.replace('\\', "/");
            if !valid_name(&name) || meta.len() > MAX_FILE || files.len() >= MAX_FILES {
                return Err("지원되는 백업 파일 이름이나 크기 범위를 벗어났습니다.".into());
            }
            *total = total.checked_add(meta.len()).ok_or("프로필이 너무 큽니다.")?;
            if *total > MAX_TOTAL { return Err("프로필이 백업 가능한 최대 크기를 넘었습니다.".into()); }
            files.push((name, path, meta.len()));
        } else {
            return Err("프로필에 일반 파일이 아닌 항목이 있어 백업을 중단했습니다.".into());
        }
    }
    Ok(())
}

fn transfer(input: &mut impl Read, output: &mut impl Write, expected: u64) -> Result<String> {
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 128 * 1024];
    let mut read = 0u64;
    loop {
        let n = input.read(&mut buffer).map_err(|e| fail("백업 데이터를 읽지 못했습니다", e))?;
        if n == 0 { break; }
        read = read.checked_add(n as u64).ok_or("파일 크기를 확인하지 못했습니다.")?;
        if read > expected { return Err("백업 중 파일 크기가 바뀌었거나 ZIP 크기 정보가 올바르지 않습니다.".into()); }
        output.write_all(&buffer[..n]).map_err(|e| fail("백업 데이터를 저장하지 못했습니다", e))?;
        hash.update(&buffer[..n]);
    }
    if read != expected { return Err("파일이 완전히 저장되지 않았습니다.".into()); }
    Ok(format!("{:x}", hash.finalize()))
}

fn publish(temp: &Path, destination: &Path) -> Result<()> {
    // std::fs::rename replaces a file atomically on supported platforms, including
    // Windows. The complete archive is flushed before this commit point.
    fs::rename(temp, destination).map_err(|e| fail("완료한 백업 파일을 이동하지 못했습니다", e))
}

pub fn create(profile: &Path, archive: &Path) -> Result<Manifest> {
    let root = checked_root(profile)?;
    let destination = archive_path(archive, &root)?;
    let temp = sibling(&destination, "writing")?;
    let result = (|| {
        let mut sources = Vec::new();
        let mut total = 0;
        walk(&root, &root, &mut sources, &mut total)?;
        sources.sort_by(|a, b| a.0.cmp(&b.0));
        let output = OpenOptions::new().create_new(true).write(true).read(true).open(&temp)
            .map_err(|e| fail("백업 파일을 만들지 못했습니다", e))?;
        let mut writer = zip::ZipWriter::new(output);
        let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).unix_permissions(0o600).large_file(true);
        let mut entries = BTreeMap::new();
        let mut seen = HashSet::new();
        for (name, path, size) in sources {
            if !seen.insert(name.to_lowercase()) { return Err("대소문자만 다른 중복 파일을 백업할 수 없습니다.".into()); }
            let meta = fs::symlink_metadata(&path).map_err(|e| fail("프로필 파일을 확인하지 못했습니다", e))?;
            if !meta.is_file() || reparse(&meta) || !path.canonicalize().map_err(|e| fail("프로필 파일 경로를 확인하지 못했습니다", e))?.starts_with(&root) {
                return Err("백업 중 프로필 파일 경로가 바뀌었습니다.".into());
            }
            writer.start_file(format!("profile/{name}"), options).map_err(|e| fail("ZIP 항목을 만들지 못했습니다", e))?;
            let mut input = File::open(&path).map_err(|e| fail("프로필 파일을 열지 못했습니다. 모든 RUB 창을 닫고 다시 시도해 주세요", e))?;
            let sha256 = transfer(&mut input, &mut writer, size)?;
            let after = input.metadata().map_err(|e| fail("프로필 파일 상태를 확인하지 못했습니다", e))?;
            if after.len() != size || after.modified().ok() != meta.modified().ok() {
                return Err("백업 중 프로필이 변경됐습니다. 모든 RUB 창을 닫고 다시 시도해 주세요.".into());
            }
            entries.insert(name, Entry {size, sha256});
        }
        if !entries.contains_key("settings.json") { return Err("RUB 설정 파일을 찾을 수 없습니다.".into()); }
        let manifest = Manifest {format: FORMAT.into(), version: 1, app_version: env!("CARGO_PKG_VERSION").into(),
            platform: std::env::consts::OS.into(), created_at: now(), original_profile: root.to_string_lossy().into_owned(),
            files: entries, total_bytes: total};
        writer.start_file(MANIFEST, options).map_err(|e| fail("백업 목록을 만들지 못했습니다", e))?;
        let json = serde_json::to_vec_pretty(&manifest).map_err(|e| fail("백업 목록을 저장하지 못했습니다", e))?;
        if json.len() as u64 > MAX_MANIFEST { return Err("백업 목록이 너무 큽니다.".into()); }
        writer.write_all(&json).map_err(|e| fail("백업 목록을 저장하지 못했습니다", e))?;
        let output = writer.finish().map_err(|e| fail("ZIP 파일을 마무리하지 못했습니다", e))?;
        output.sync_all().map_err(|e| fail("ZIP 파일을 디스크에 저장하지 못했습니다", e))?;
        drop(output);
        publish(&temp, &destination)?;
        Ok(manifest)
    })();
    if result.is_err() { let _ = fs::remove_file(&temp); }
    result
}

fn read_manifest(zip: &mut zip::ZipArchive<File>) -> Result<Manifest> {
    if zip.len() == 0 || zip.len() > MAX_FILES + 1 { return Err("백업 ZIP 항목 수가 올바르지 않습니다.".into()); }
    let mut file = zip.by_name(MANIFEST).map_err(|_| "RUB 백업 파일이 아닙니다.")?;
    if file.size() > MAX_MANIFEST { return Err("백업 목록이 너무 큽니다.".into()); }
    let mut bytes = Vec::new();
    (&mut file).take(MAX_MANIFEST + 1).read_to_end(&mut bytes).map_err(|e| fail("백업 목록을 읽지 못했습니다", e))?;
    if bytes.len() as u64 > MAX_MANIFEST { return Err("백업 목록이 너무 큽니다.".into()); }
    let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|_| "백업 목록 형식이 올바르지 않습니다.")?;
    if manifest.format != FORMAT || manifest.version != 1 || manifest.platform != std::env::consts::OS {
        return Err("지원하지 않는 백업 버전이나 운영체제입니다.".into());
    }
    if manifest.files.is_empty() || manifest.files.len() > MAX_FILES || !manifest.files.contains_key("settings.json") {
        return Err("백업에 RUB 설정 파일이 없습니다.".into());
    }
    let mut seen = HashSet::new();
    let mut total = 0u64;
    for (name, entry) in &manifest.files {
        if !valid_name(name) || !seen.insert(name.to_lowercase()) || entry.size > MAX_FILE
            || entry.sha256.len() != 64 || !entry.sha256.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
            return Err("백업 목록에 잘못된 파일 정보가 있습니다.".into());
        }
        total = total.checked_add(entry.size).ok_or("백업 크기 정보가 올바르지 않습니다.")?;
    }
    if total > MAX_TOTAL || total != manifest.total_bytes { return Err("백업 크기 정보가 올바르지 않습니다.".into()); }
    Ok(manifest)
}

fn verify_or_extract(archive: &Path, stage: Option<&Path>, profile: Option<&Path>) -> Result<Manifest> {
    let file = File::open(archive).map_err(|e| fail("백업 ZIP 파일을 열지 못했습니다", e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| fail("백업 ZIP 파일을 읽지 못했습니다", e))?;
    let manifest = read_manifest(&mut zip)?;
    if let Some(profile) = profile {
        // Chromium stores absolute paths for unpacked extensions. A raw restore
        // at the original profile location preserves those registrations.
        let original = Path::new(&manifest.original_profile);
        let same = if cfg!(windows) {
            original.to_string_lossy().to_lowercase() == profile.to_string_lossy().to_lowercase()
        } else {
            original == profile
        };
        if !same {
            return Err(format!("이 백업은 원래 프로필 폴더에서 복원해야 합니다. 원래 폴더: {}", original.display()));
        }
    }
    if zip.len() != manifest.files.len() + 1 { return Err("백업 목록과 ZIP 항목 수가 다릅니다.".into()); }
    let mut seen = HashSet::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| fail("백업 ZIP 항목을 읽지 못했습니다", e))?;
        let entry_name = entry.name().map_err(|_| "백업 ZIP 파일 이름을 읽지 못했습니다.")?.into_owned();
        if !seen.insert(entry_name.to_lowercase()) || entry.is_dir()
            || entry.unix_mode().is_some_and(|m| m & 0o170000 != 0 && m & 0o170000 != 0o100000) {
            return Err("백업 ZIP에 중복 파일이나 지원하지 않는 항목이 있습니다.".into());
        }
        if entry_name == MANIFEST { continue; }
        let name = entry_name.strip_prefix("profile/").ok_or("백업 ZIP 경로가 올바르지 않습니다.")?;
        let saved = manifest.files.get(name).ok_or("백업 목록에 없는 ZIP 항목입니다.")?;
        if entry.size() != saved.size { return Err("백업 파일 크기 검증에 실패했습니다.".into()); }
        let hash = if let Some(stage) = stage {
            let path = stage.join(name);
            fs::create_dir_all(path.parent().ok_or("백업 경로가 올바르지 않습니다.")?).map_err(|e| fail("복원 폴더를 만들지 못했습니다", e))?;
            let mut file = OpenOptions::new().create_new(true).write(true).open(path).map_err(|e| fail("복원 파일을 만들지 못했습니다", e))?;
            let hash = transfer(&mut entry, &mut file, saved.size)?;
            file.sync_all().map_err(|e| fail("복원 파일을 디스크에 저장하지 못했습니다", e))?;
            hash
        } else {
            transfer(&mut entry, &mut std::io::sink(), saved.size)?
        };
        if hash != saved.sha256 { return Err("백업 파일의 SHA-256 검증에 실패했습니다.".into()); }
    }
    Ok(manifest)
}

pub fn inspect(archive: &Path) -> Result<Manifest> {
    verify_or_extract(archive, None, None)
}

pub fn restore(profile: &Path, archive: &Path) -> Result<RestoreReport> {
    recover(profile)?;
    let root = checked_root(profile)?;
    let archive = archive_path(archive, &root)?;
    let stage = sibling(&root, "restore")?;
    let previous = sibling(&root, "previous")?;
    fs::create_dir(&stage).map_err(|e| fail("복원 준비 폴더를 만들지 못했습니다", e))?;
    let result = (|| {
        let manifest = verify_or_extract(&archive, Some(&stage), Some(&root))?;
        let journal_path = journal_path(&root)?;
        let journal = RestoreJournal {profile:root.clone(), stage:stage.clone(), previous:previous.clone()};
        let mut journal_file = OpenOptions::new().create_new(true).write(true).open(&journal_path)
            .map_err(|e| fail("복원 복구 기록을 만들지 못했습니다", e))?;
        let bytes = serde_json::to_vec(&journal).map_err(|e| fail("복원 복구 기록을 저장하지 못했습니다", e))?;
        journal_file.write_all(&bytes).map_err(|e| fail("복원 복구 기록을 저장하지 못했습니다", e))?;
        journal_file.sync_all().map_err(|e| fail("복원 복구 기록을 디스크에 저장하지 못했습니다", e))?;
        drop(journal_file);
        fs::rename(&root, &previous).map_err(|e| fail("기존 프로필을 보존하지 못했습니다. 모든 RUB 창을 닫고 다시 시도해 주세요", e))?;
        if let Err(error) = fs::rename(&stage, &root) {
            if let Err(rollback) = fs::rename(&previous, &root) {
                return Err(format!("복원과 원래 프로필 되돌리기에 실패했습니다. 보존 폴더 {}. 오류 {error}; {rollback}", previous.display()));
            }
            return Err(fail("프로필을 복원하지 못해 원래 상태로 되돌렸습니다", error));
        }
        fs::remove_file(journal_path).map_err(|e| fail("복원은 완료했지만 복구 기록을 마무리하지 못했습니다", e))?;
        Ok(RestoreReport {files: manifest.files.len(), total_bytes: manifest.total_bytes, previous_profile: previous})
    })();
    // Delete only the staging directory this invocation created. A successful
    // restore moved it away, and the retained previous profile is never removed.
    if fs::symlink_metadata(&stage).is_ok_and(|m| m.is_dir() && !reparse(&m))
        && stage.canonicalize().ok().as_ref() == Some(&stage)
        && stage.parent() == root.parent()
    {
        let _ = fs::remove_dir_all(&stage);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    struct TestDir(PathBuf);
    impl TestDir {
        fn new() -> Self {
            let root = sibling(&std::env::temp_dir().join("rub-backup-test"), "test").unwrap();
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    fn profile(base: &Path) -> PathBuf {
        let root = base.join("profile");
        fs::create_dir_all(root.join("webview/EBWebView/Default/Local Extension Settings/fixture")).unwrap();
        fs::create_dir_all(root.join("extensions/example")).unwrap();
        fs::write(root.join("settings.json"), br#"{"theme":"dark"}"#).unwrap();
        fs::write(root.join("extensions/example/manifest.json"), b"{}").unwrap();
        fs::write(root.join("webview/EBWebView/Default/Local Extension Settings/fixture/00001.log"), b"opaque-extension-data").unwrap();
        root
    }
    #[test]
    fn full_profile_roundtrip_preserves_extension_data_and_keeps_previous_profile() {
        let base = TestDir::new();
        let root = profile(&base.0);
        fs::create_dir_all(root.join("webview/EBWebView/Default/Cache")).unwrap();
        fs::write(root.join("webview/EBWebView/Default/Cache/data"), b"recreatable").unwrap();
        let archive = base.0.join("backup.zip");
        let saved = create(&root, &archive).unwrap();
        assert_eq!(saved.files.len(), 3);
        fs::write(root.join("settings.json"), b"new-settings").unwrap();
        let report = restore(&root, &archive).unwrap();
        assert_eq!(fs::read(root.join("settings.json")).unwrap(), br#"{"theme":"dark"}"#);
        assert_eq!(fs::read(report.previous_profile.join("settings.json")).unwrap(), b"new-settings");
        assert_eq!(fs::read(root.join("webview/EBWebView/Default/Local Extension Settings/fixture/00001.log")).unwrap(), b"opaque-extension-data");
        assert!(!root.join("webview/EBWebView/Default/Cache").exists());
        assert_eq!(inspect(&archive).unwrap().total_bytes, saved.total_bytes);
        assert!(create(&root, &root.join("nested.zip")).is_err());
        // Saving over an existing backup commits a complete replacement.
        create(&root, &archive).unwrap();
        assert_eq!(inspect(&archive).unwrap().files.len(), 3);
    }
    #[test]
    fn malformed_or_tampered_backups_preserve_current_settings() {
        let base = TestDir::new();
        let root = profile(&base.0);
        let archive = base.0.join("bad.zip");
        let mut manifest = Manifest {format:FORMAT.into(), version:1, app_version:"test".into(), platform:std::env::consts::OS.into(),
            created_at:0, original_profile:root.to_string_lossy().into(), files:BTreeMap::new(), total_bytes:2};
        manifest.files.insert("settings.json".into(), Entry {size:2, sha256:"0".repeat(64)});
        let mut zip = zip::ZipWriter::new(File::create(&archive).unwrap());
        zip.start_file(MANIFEST, SimpleFileOptions::default()).unwrap();
        zip.write_all(&serde_json::to_vec(&manifest).unwrap()).unwrap();
        zip.start_file("profile/settings.json", SimpleFileOptions::default()).unwrap();
        zip.write_all(b"{}").unwrap();
        zip.finish().unwrap();
        assert!(restore(&root, &archive).is_err());
        assert_eq!(fs::read(root.join("settings.json")).unwrap(), br#"{"theme":"dark"}"#);
        for name in ["../escape", "/absolute", "a//b", "a\\b", "C:/escape", "folder/CON.txt", "file:stream", "trailing."] {
            assert!(!valid_name(name), "{name}");
        }
        assert!(valid_name("extensions/example/pages/설정.html"));
    }

    #[test]
    fn interrupted_swap_recovers_old_profile_before_any_store_is_opened() {
        let base = TestDir::new();
        let root = profile(&base.0).canonicalize().unwrap();
        let stage = sibling(&root, "restore").unwrap();
        let previous = sibling(&root, "previous").unwrap();
        fs::create_dir(&stage).unwrap();
        let journal = RestoreJournal {profile:root.clone(), stage, previous:previous.clone()};
        fs::write(journal_path(&root).unwrap(), serde_json::to_vec(&journal).unwrap()).unwrap();
        fs::rename(&root, &previous).unwrap();
        assert!(!root.exists());
        assert!(recovery_pending(&root));
        recover(&root).unwrap();
        assert_eq!(fs::read(root.join("settings.json")).unwrap(), br#"{"theme":"dark"}"#);
        assert!(!recovery_pending(&root));
        assert!(!previous.exists());
    }
}
