//! Small helpers shared across modules.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW,
    SHFileOperationW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR};

pub static USER_AGENT: OnceLock<String> = OnceLock::new();

pub fn user_agent() -> String {
    USER_AGENT.get().cloned().unwrap_or_else(|| {
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36 Edg/158.0.0.0".into()
    })
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn data_dir() -> PathBuf {
    let d = match std::env::var_os("RUB_DATA_DIR") {
        Some(p) => PathBuf::from(p),
        None => {
            let base = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
            let d = base.join("RUB");
            migrate_from_brrr(&base.join("BRRR"), &d);
            d
        }
    };
    let _ = std::fs::create_dir_all(&d);
    d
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

pub fn ext_of(path: &str) -> String {
    let p = path.split(['?', '#']).next().unwrap_or(path);
    let name = p.rsplit(['/', '\\']).next().unwrap_or(p);
    match name.rsplit_once('.') {
        Some((_, e)) if !e.is_empty() && e.len() <= 8 => e.to_ascii_lowercase(),
        _ => String::new(),
    }
}

pub fn file_name_of(path: &str) -> String {
    let p = path.split(['?', '#']).next().unwrap_or(path);
    p.trim_end_matches(['/', '\\'])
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

pub fn sanitize_filename(s: &str) -> String {
    let mut o: String = s
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 32 => '_',
            c => c,
        })
        .collect();
    o = o.trim().trim_end_matches('.').to_string();
    if o.chars().count() > 120 {
        o = o.chars().take(120).collect();
    }
    if o.is_empty() { "download".into() } else { o }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp~");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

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

/// Find an executable on PATH (adds .exe automatically).
pub fn which(exe: &str) -> Option<PathBuf> {
    let name = if exe.ends_with(".exe") { exe.to_string() } else { format!("{exe}.exe") };
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let c = dir.join(&name);
        if c.is_file() {
            return Some(c);
        }
    }
    let local = data_dir().join("tools").join(&name);
    local.is_file().then_some(local)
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

pub fn agent() -> ureq::Agent {
    let cfg = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .user_agent(user_agent())
        .build();
    cfg.into()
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
    Some(PathBuf::from(dec.replace('/', "\\")))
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

/// Open a URI with its registered handler (ms-settings:, https:, ...).
pub fn open_uri(uri: &str) {
    unsafe {
        ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(uri), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}
