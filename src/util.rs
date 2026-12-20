//! Small helpers shared across modules.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};


pub static USER_AGENT: OnceLock<String> = OnceLock::new();

pub fn user_agent() -> String {
    USER_AGENT.get().cloned().unwrap_or_else(|| {
        servo::UserAgentPlatform::default().to_user_agent_string()
    })
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Debug log to stderr when `RUB_LOG` is set (used to trace engine events in CI).
pub fn log(msg: impl FnOnce() -> String) {
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("RUB_LOG").is_some()) {
        eprintln!("[rub] {}", msg());
    }
}

/// The Windows runtime is extracted separately from the file the user
/// launched. Shortcuts, portable profiles and updates belong to the launcher.
#[cfg(windows)]
pub fn bundle_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    if !exe.file_name()?.eq_ignore_ascii_case("rub-engine.exe") { return None; }
    let launcher = PathBuf::from(std::env::var_os("RUB_BUNDLE_EXE")?);
    (launcher.is_absolute() && launcher != exe && launcher.is_file()).then_some(launcher)
}

pub fn app_exe() -> std::io::Result<PathBuf> {
    #[cfg(windows)]
    if let Some(exe) = bundle_exe() { return Ok(exe); }
    std::env::current_exe()
}

/// A file with this name next to the executable makes RUB portable:
/// everything is kept in a `Data` folder beside it.
pub const PORTABLE_MARKER: &str = "RUB-portable.txt";

/// `Data` folder of a portable copy, if this is one.
pub fn portable_dir() -> Option<PathBuf> {
    static P: OnceLock<Option<PathBuf>> = OnceLock::new();
    P.get_or_init(|| {
        let exe = app_exe().ok()?;
        let dir = exe.parent()?;
        dir.join(PORTABLE_MARKER).is_file().then(|| dir.join("Data"))
    })
    .clone()
}

pub fn is_portable() -> bool {
    std::env::var_os("RUB_DATA_DIR").is_none() && portable_dir().is_some()
}

/// Where an installed RUB keeps its data (`%LOCALAPPDATA%\RUB`, `~/.local/share/RUB`).
pub fn default_data_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("RUB")
}

static ACTIVE_PROFILE: OnceLock<PathBuf> = OnceLock::new();

pub fn select_profile(kind: crate::hooks::WinKind) -> std::io::Result<Option<tempfile::TempDir>> {
    use crate::hooks::WinKind;
    if !matches!(kind, WinKind::Incognito | WinKind::Mobile) { return Ok(None); }
    let original = data_dir();
    let temp = if kind == WinKind::Incognito {
        Some(tempfile::Builder::new().prefix("rub-private-").tempdir()?)
    } else { None };
    let dir = temp.as_ref().map(|d| d.path().to_owned()).unwrap_or_else(|| original.join("mobile"));
    std::fs::create_dir_all(&dir)?;
    // Never copy cookies, vault, credentials, or browsing history to the new profile.
    if !dir.join("settings.json").exists() {
        let mut settings = std::fs::read(original.join("settings.json")).ok()
            .and_then(|data| serde_json::from_slice::<crate::store::Settings>(&data).ok())
            .unwrap_or_default();
        settings.papago_client_id.clear();
        settings.papago_client_secret.clear();
        settings.deepl_api_key.clear();
        settings.startup = "newtab".into();
        settings.default_asked = true;
        settings.auto_update = false;
        if temp.is_some() {
            settings.pw_autofill = false;
            settings.pw_offer_save = false;
        }
        write_atomic(&dir.join("settings.json"), &serde_json::to_vec(&settings)?)?;
        if original.join("bookmarks.json").is_file() {
            std::fs::copy(original.join("bookmarks.json"), dir.join("bookmarks.json"))?;
        }
    }
    ACTIVE_PROFILE.set(dir).map_err(|_| std::io::Error::other("Profile already in use"))?;
    Ok(temp)
}

/// The profile folder (resolved once, created on first use).
pub fn data_dir() -> PathBuf {
    if let Some(dir) = ACTIVE_PROFILE.get() { return dir.clone(); }
    static D: OnceLock<PathBuf> = OnceLock::new();
    D.get_or_init(|| {
        let d = match std::env::var_os("RUB_DATA_DIR") {
            Some(p) => PathBuf::from(p),
            None => match portable_dir() {
                Some(p) => p,
                None => {
                    let d = default_data_dir();
                    #[cfg(windows)]
                    if crate::backup::recovery_pending(&d) {
                        return d;
                    }
                    if let Some(base) = d.parent() {
                        migrate_from_brrr(&base.join("BRRR"), &d);
                    }
                    d
                }
            },
        };
        #[cfg(windows)]
        if crate::backup::recovery_pending(&d) {
            // Recover only after the single-instance reservation has been obtained.
            return d;
        }
        let _ = std::fs::create_dir_all(&d);
        d
    })
    .clone()
}

/// HTML-escape text for safe embedding in markup or attributes.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

/// A local path or an already decoded filename. A literal '#' can occur
/// in a directory or in the filename itself.
pub fn ext_of(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((_, e)) if !e.is_empty() && e.len() <= 8 => e.to_ascii_lowercase(),
        _ => String::new(),
    }
}

fn strip_query_and_fragment(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

pub fn url_ext(url: &str) -> String {
    ext_of(strip_query_and_fragment(url))
}

pub fn file_name_of(url: &str) -> String {
    strip_query_and_fragment(url).trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_string()
}

/// Returns `p` or `p (1)`, `p (2)`, ... so nothing is overwritten.
pub fn unique_path(p: PathBuf) -> PathBuf {
    if !p.exists() {
        return p;
    }
    let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    for i in 1..10_000 {
        let c = dir.join(format!("{stem} ({i}){ext}"));
        if !c.exists() {
            return c;
        }
    }
    p
}

/// Normalize names received from document titles, URLs and Content-Disposition.
/// Leave room for an atomic-write suffix, counters and a real file extension on
/// both UTF-8 (NAME_MAX) and UTF-16 file systems. Do not truncate ".exe" off a
/// long double extension, or turn an ordinary download into a device path.
pub fn sanitize_filename(s: &str) -> String {
    let cleaned: String = s.chars().map(|c| match c {
        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2066}'..='\u{2069}' => '_',
        c if c.is_control() => '_',
        c => c,
    }).collect();
    let cleaned = cleaned.trim().trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    let (base, suffix) = match cleaned.rfind('.') {
        Some(dot) if dot > 0 && cleaned.len() - dot <= 32 => cleaned.split_at(dot),
        Some(dot) if dot > 0 && (cleaned.len() > 220 || cleaned.chars().count() > 120) =>
            (&cleaned[..dot], ".download"),
        _ => (cleaned, ""),
    };
    let mut name = String::new();
    for c in base.chars().take(120 - suffix.chars().count()) {
        if name.len() + c.len_utf8() + suffix.len() > 220 {
            break;
        }
        name.push(c);
    }
    name.truncate(name.trim_end_matches(|c: char| c == '.' || c.is_whitespace()).len());
    if name.is_empty() {
        name.push_str("download");
    }
    let device = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    if matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || device.strip_prefix("COM").or_else(|| device.strip_prefix("LPT"))
            .is_some_and(|s| matches!(s, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
    {
        name.insert(0, '_');
    }
    name.push_str(suffix);
    name
}

#[cfg(test)]
mod filename_tests {
    use super::{ext_of, file_name_of, file_url, path_from_file_url, sanitize_filename, url_ext};

    #[test]
    fn local_names_keep_literal_url_delimiters() {
        assert_eq!(ext_of("한글 테스트 #2/검사 문서 뷁·힣.HTML"), "html");
        assert_eq!(ext_of(r"C:\자료 #1\보고서 #2.PDF"), "pdf");
        assert_eq!(ext_of("문서.txt#부록.md"), "md");
        assert_eq!(ext_of("사진?원본.PNG"), "png");
        assert_eq!(ext_of("자료.pdf#1/설명"), "");
    }

    #[test]
    fn file_url_preserves_the_korean_path_before_classifying_the_file() {
        let root = std::env::temp_dir();
        let path = root.join("한글 #2").join("검사 #1 100%.html");
        let url = file_url(&path);
        assert!(url.contains("%23") && url.contains("%25"));
        let decoded = path_from_file_url(&format!("{url}?q=1#section")).unwrap();
        assert_eq!(decoded, path);
        assert_eq!(ext_of(&decoded.to_string_lossy()), "html");
    }

    #[test]
    fn url_names_ignore_queries_and_fragments() {
        let url = "https://example.org/clip%231.MP4?q=sample.txt#part.webm";
        assert_eq!(url_ext(url), "mp4");
        assert_eq!(file_name_of(url), "clip%231.MP4");
        assert_eq!(url_ext("https://example.org/movie.webm#t=15"), "webm");
        assert_eq!(url_ext("https://example.org/video?name=test.mp4"), "");
    }

    #[test]
    fn avoids_device_and_special_names_even_before_extensions() {
        assert_eq!(sanitize_filename("nul .pdf"), "_nul.pdf");
        assert_eq!(sanitize_filename("cOm1.user.txt"), "_cOm1.user.txt");
        assert_eq!(sanitize_filename("Lpt²"), "_Lpt²");
        assert_eq!(sanitize_filename("COM10.png"), "COM10.png");
        assert_eq!(sanitize_filename("…/a:b\u{202e}txt.exe"), "…_a_b_txt.exe");
        assert_eq!(sanitize_filename(" .. ."), "download");
        assert_eq!(sanitize_filename("보고서.pdf"), "보고서.pdf");
    }

    #[test]
    fn long_names_keep_actual_extension_and_fit_filesystem() {
        let name = sanitize_filename(&format!("{}.txt.exe", "가".repeat(150)));
        assert!(name.ends_with(".exe") && name.len() <= 220);
        assert_eq!(name, sanitize_filename(&name));
        assert!(sanitize_filename(&format!("a.{}", "b".repeat(500))).ends_with(".download"));
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp~");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

fn exe_name(exe: &str) -> String {
    if cfg!(windows) && !exe.to_ascii_lowercase().ends_with(".exe") { format!("{exe}.exe") } else { exe.to_string() }
}

/// Find an executable: PATH, next to RUB, RUB's tools folder, then the usual
/// install locations (winget, scoop, chocolatey, C:\ffmpeg ...).
pub fn which(exe: &str) -> Option<PathBuf> {
    let name = exe_name(exe);
    let stem = exe.trim_end_matches(".exe");
    let paths = std::env::var_os("PATH");
    #[cfg(windows)]
    let paths = bundle_exe().and_then(|_| std::env::var_os("RUB_USER_PATH")).or(paths);
    let mut dirs_: Vec<PathBuf> = paths.map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(d) = app_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        dirs_.push(d.join("tools"));
        dirs_.push(d);
    }
    dirs_.push(data_dir().join("tools"));
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    if cfg!(windows) {
        for root in [Some(PathBuf::from("C:\\")), env("ProgramFiles"), env("ProgramFiles(x86)"), env("LOCALAPPDATA").map(|p| p.join("Programs"))].into_iter().flatten() {
            dirs_.push(root.join(stem).join("bin"));
            dirs_.push(root.join(stem));
        }
        if let Some(l) = env("LOCALAPPDATA") {
            dirs_.push(l.join("Microsoft").join("WinGet").join("Links"));
            // winget packages: Packages\<Id>\<version folder>\bin
            if let Ok(rd) = std::fs::read_dir(l.join("Microsoft").join("WinGet").join("Packages")) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                    if n.contains(stem) {
                        dirs_.push(e.path());
                        if let Ok(sub) = std::fs::read_dir(e.path()) {
                            for s in sub.flatten() {
                                dirs_.push(s.path().join("bin"));
                                dirs_.push(s.path());
                            }
                        }
                    }
                }
            }
        }
        if let Some(h) = env("USERPROFILE") {
            dirs_.push(h.join("scoop").join("shims"));
            dirs_.push(h.join("scoop").join("apps").join(stem).join("current").join("bin"));
            dirs_.push(h.join("scoop").join("apps").join(stem).join("current"));
        }
        if let Some(p) = env("ProgramData") {
            dirs_.push(p.join("chocolatey").join("bin"));
        }
    } else {
        for d in ["/usr/local/bin", "/usr/bin", "/bin", "/snap/bin", "/var/lib/flatpak/exports/bin", "/home/linuxbrew/.linuxbrew/bin"] {
            dirs_.push(PathBuf::from(d));
        }
        if let Some(h) = dirs::home_dir() {
            dirs_.push(h.join(".local").join("bin"));
            dirs_.push(h.join("bin"));
        }
    }
    dirs_.into_iter().map(|d| d.join(&name)).find(|c| c.is_file())
}

/// A tool path from settings (if it exists) or found automatically.
pub fn resolve_tool(setting: &str, exe: &str) -> Option<PathBuf> {
    let s = setting.trim().trim_matches('"');
    if s.is_empty() {
        return which(exe);
    }
    let p = PathBuf::from(s);
    // A folder is fine too: look for the exe inside it (or its bin folder).
    if p.is_dir() {
        let name = exe_name(exe);
        return [p.join(&name), p.join("bin").join(&name)].into_iter().find(|c| c.is_file());
    }
    p.is_file().then_some(p)
}

pub fn strip_json_comments(s: &str) -> String {
    let s = s.trim_start_matches('\u{feff}');
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let (mut i, mut in_str) = (0usize, false);
    while i < b.len() {
        let c = b[i];
        if in_str {
            out.push(c);
            if c == b'\\' && i + 1 < b.len() {
                out.push(b[i + 1]);
                i += 2;
                continue;
            }
            if c == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            in_str = true;
            out.push(c);
            i += 1;
        } else if c == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if c == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
        } else {
            out.push(c);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

pub fn mime_for(ext: &str) -> &'static str {
    match ext {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

/// Download category key for a file extension.
pub fn category_for(ext: &str) -> &'static str {
    match ext {
        "pdf" | "doc" | "docx" | "hwp" | "hwpx" | "ppt" | "pptx" | "xls" | "xlsx" | "txt" | "rtf"
        | "odt" | "ods" | "odp" | "csv" | "md" | "epub" | "key" | "pages" | "numbers" | "show"
        | "cell" => "doc",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "heic" | "tif" | "tiff"
        | "avif" | "psd" | "ai" => "image",
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "flv" | "m4v" | "ts" | "3gp" => "video",
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" => "audio",
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "alz" | "egg" | "iso" | "tgz" => "archive",
        "exe" | "msi" | "apk" | "dmg" | "bat" | "cmd" | "ps1" | "msix" | "appx" | "jar" | "crx"
        | "xpi" => "program",
        _ => "other",
    }
}

pub fn category_folder(cat: &str, lang: &str) -> &'static str {
    match (lang, cat) {
        ("ko", "doc") => "문서",
        ("ko", "image") => "이미지",
        ("ko", "video") => "동영상",
        ("ko", "audio") => "음악",
        ("ko", "archive") => "압축파일",
        ("ko", "program") => "프로그램",
        ("ko", _) => "기타",
        ("ja", "doc") => "ドキュメント",
        ("ja", "image") => "画像",
        ("ja", "video") => "動画",
        ("ja", "audio") => "音楽",
        ("ja", "archive") => "圧縮ファイル",
        ("ja", "program") => "プログラム",
        ("ja", _) => "その他",
        (_, "doc") => "Documents",
        (_, "image") => "Images",
        (_, "video") => "Videos",
        (_, "audio") => "Music",
        (_, "archive") => "Archives",
        (_, "program") => "Programs",
        _ => "Other",
    }
}

/// Shared HTTP client. Cloning is cheap and every clone uses the same
/// connection pool, so repeated requests (search suggestions, favicons)
/// skip new TCP/TLS handshakes.
pub fn agent() -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT
        .get_or_init(|| {
            ureq::Agent::config_builder()
                .middleware(crate::http_policy::route)
                .timeout_connect(Some(Duration::from_secs(15)))
                .timeout_recv_response(Some(Duration::from_secs(30)))
                .max_idle_connections(16)
                .max_idle_connections_per_host(4)
                .max_idle_age(Duration::from_secs(90))
                .user_agent(user_agent())
                .build()
                .into()
        })
        .clone()
}

/// `file:///C:/a/b.txt`
pub fn file_url(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let enc = percent_encoding::utf8_percent_encode(&s, PATH_SET).to_string();
    format!("file:///{}", enc.trim_start_matches('/'))
}

const PATH_SET: &percent_encoding::AsciiSet = &percent_encoding::CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

pub fn path_from_file_url(u: &str) -> Option<PathBuf> {
    let rest = u.strip_prefix("file:///").or_else(|| u.strip_prefix("file://"))?;
    let rest = rest.split(['?', '#']).next()?;
    let dec = percent_encoding::percent_decode_str(rest).decode_utf8().ok()?;
    if cfg!(windows) {
        Some(PathBuf::from(dec.replace('/', "\\")))
    } else {
        // `file:///home/a` -> `/home/a`
        Some(PathBuf::from(format!("/{}", dec.trim_start_matches('/'))))
    }
}

pub fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if k == key {
            let v = v.replace('+', " ");
            return percent_encoding::percent_decode_str(&v)
                .decode_utf8()
                .ok()
                .map(|s| s.to_string());
        }
    }
    None
}

pub fn url_encode(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

pub fn host_of(u: &str) -> String {
    url::Url::parse(u)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()))
        .unwrap_or_default()
}

pub fn human_size(n: i64) -> String {
    if n < 0 {
        return String::new();
    }
    let n = n as f64;
    if n < 1024.0 {
        format!("{n} B")
    } else if n < 1024.0 * 1024.0 {
        format!("{:.1} KB", n / 1024.0)
    } else if n < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", n / 1048576.0)
    } else {
        format!("{:.2} GB", n / 1073741824.0)
    }
}

/// The browser used to be called BRRR: move its profile to the new folder once.
fn migrate_from_brrr(old: &Path, new: &Path) {
    if new.exists() || !old.is_dir() {
        return;
    }
    if std::fs::rename(old, new).is_err() {
        return;
    }
    for f in ["settings.json", "session.json", "bookmarks.json", "downloads.json"] {
        let p = new.join(f);
        if let Ok(s) = std::fs::read_to_string(&p) {
            let s2 = s.replace("http://brrr.app", "http://rub.app").replace("brrr://", "rub://");
            if s2 != s {
                let _ = std::fs::write(&p, s2);
            }
        }
    }
    // Icons are regenerated with the new names.
    let _ = std::fs::remove_dir_all(new.join("icons"));
}

// ------------------------------------------------------------------ OS integration

#[cfg(windows)]
mod os {
    use std::path::Path;

    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW, SHFileOperationW, ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR};

    /// Opens a file with its default application.
    pub fn open_path(path: &Path) {
        let file = HSTRING::from(path.as_os_str());
        unsafe {
            ShellExecuteW(
                None,
                &HSTRING::from("open"),
                &file,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }

    pub fn show_in_folder(path: &Path) {
        use std::os::windows::process::CommandExt;
        if path.is_dir() {
            let _ = std::process::Command::new("explorer").arg(path).spawn();
        } else {
            let _ = std::process::Command::new("explorer")
                .raw_arg(format!("/select,\"{}\"", path.display()))
                .spawn();
        }
    }

    /// Moves a file to the recycle bin.
    pub fn recycle(path: &Path) -> bool {
        let mut from: Vec<u16> = path.as_os_str().encode_wide_vec();
        from.push(0);
        from.push(0);
        let mut op = SHFILEOPSTRUCTW {
            hwnd: HWND::default(),
            wFunc: FO_DELETE,
            pFrom: PCWSTR(from.as_ptr()),
            pTo: PCWSTR::null(),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
            ..Default::default()
        };
        unsafe { SHFileOperationW(&mut op) == 0 }
    }

    trait EncodeWideVec {
        fn encode_wide_vec(&self) -> Vec<u16>;
    }
    impl EncodeWideVec for std::ffi::OsStr {
        fn encode_wide_vec(&self) -> Vec<u16> {
            use std::os::windows::ffi::OsStrExt;
            self.encode_wide().collect()
        }
    }
    /// Local time stamp like `20261128_142530`.
    pub fn local_stamp() -> String {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        format!(
            "{:04}{:02}{:02}_{:02}{:02}{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        )
    }
    /// Windows accent color as `#rrggbb` (HKCU\Software\Microsoft\Windows\DWM\AccentColor, ABGR).
    pub fn system_accent() -> Option<String> {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        let mut v: u32 = 0;
        let mut sz = 4u32;
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(r"Software\Microsoft\Windows\DWM"),
                &HSTRING::from("AccentColor"),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut v as *mut u32 as *mut _),
                Some(&mut sz),
            )
        };
        if r.is_err() {
            return None;
        }
        let (r, g, b) = (v & 0xff, (v >> 8) & 0xff, (v >> 16) & 0xff);
        Some(format!("#{r:02x}{g:02x}{b:02x}"))
    }
    /// Open a URI with its registered handler (ms-settings:, https:, ...).
    pub fn open_uri(uri: &str) {
        unsafe {
            ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(uri), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
    }
}

#[cfg(not(windows))]
mod os {
    use std::path::Path;
    use std::process::{Command, Stdio};

    fn spawn(cmd: &str, args: &[&std::ffi::OsStr]) -> bool {
        Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
    }

    /// Opens a file with its default application.
    pub fn open_path(path: &Path) {
        spawn("xdg-open", &[path.as_os_str()]);
    }

    /// Show a file in the file manager (selected when the file manager supports it).
    pub fn show_in_folder(path: &Path) {
        if path.is_file() {
            let uri = super::file_url(path);
            let ok = Command::new("dbus-send")
                .args([
                    "--session",
                    "--dest=org.freedesktop.FileManager1",
                    "--type=method_call",
                    "/org/freedesktop/FileManager1",
                    "org.freedesktop.FileManager1.ShowItems",
                    &format!("array:string:{uri}"),
                    "string:",
                ])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                return;
            }
            if let Some(d) = path.parent() {
                spawn("xdg-open", &[d.as_os_str()]);
            }
        } else {
            spawn("xdg-open", &[path.as_os_str()]);
        }
    }

    /// Moves a file to the trash.
    pub fn recycle(path: &Path) -> bool {
        Command::new("gio").arg("trash").arg(path).status().map(|s| s.success()).unwrap_or(false)
    }

    /// Local time stamp like `20261128_142530`.
    pub fn local_stamp() -> String {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as libc::time_t).unwrap_or(0);
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe {
            libc::localtime_r(&now, &mut tm);
        }
        format!("{:04}{:02}{:02}_{:02}{:02}{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
    }

    /// No portable accent color on Linux desktops.
    pub fn system_accent() -> Option<String> {
        None
    }

    /// Open a URI with its registered handler.
    pub fn open_uri(uri: &str) {
        spawn("xdg-open", &[std::ffi::OsStr::new(uri)]);
    }
}

pub use os::*;
