//! The UI lives on a reserved, intercepted origin. No local server or DNS lookup.

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use include_dir::{Dir, include_dir};
use crate::engine::bridge::Responder;
use http::{Request, Response, header};

use crate::{docview, util};

static UI: Dir = include_dir!("$CARGO_MANIFEST_DIR/ui");

pub const ORIGIN: &str = "https://rub.invalid";

const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src * data: blob:; media-src * data: blob:; connect-src 'self'; font-src 'self' data:; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

pub struct ProtoCtx {
    pub data_dir: PathBuf,
    pub dev_dir: Option<PathBuf>,
    pub capture: Mutex<Option<Vec<u8>>>,
    pub lang: Mutex<String>,
}

/// Only the canonical origin is eligible to load trusted assets. Reject
/// credentials, ports, trailing dots, and lookalike hosts.
pub fn is_internal(url: &str) -> bool {
    url.strip_prefix(ORIGIN).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

pub fn is_reserved(url: &url::Url) -> bool {
    url.host_str().is_some_and(|host| {
        let host = host.trim_end_matches('.');
        host == "rub.invalid" || host.ends_with(".rub-extension.invalid")
    })
}

pub fn is_page(path: &str) -> bool {
    matches!(path, "/" | "/newtab" | "/settings" | "/bookmarks" | "/downloads" |
        "/extensions" | "/history" | "/about" | "/task" | "/passwords" | "/inspect")
}

/// Convert typed addresses and local session records from both old platforms.
pub fn to_internal(url: &str) -> String {
    for prefix in ["rub://app/", "rub://", "brrr://"] {
        if let Some(rest) = url.strip_prefix(prefix) {
            return format!("{ORIGIN}/{}", rest.trim_start_matches('/'));
        }
    }
    url.to_string()
}

pub fn from_saved(url: &str) -> String {
    // A WebView2 extension tab may be the active tab at a channel switch.
    // Never transfer its path, arguments or old authority to a Servo package.
    if url.starts_with("chrome-extension://") {
        return format!("{ORIGIN}/extensions");
    }
    if let Some(path) = url.strip_prefix("http://rub.app/") {
        return format!("{ORIGIN}/{path}");
    }
    to_internal(url)
}

pub fn to_display(url: &str) -> String {
    let prefix = format!("{ORIGIN}/");
    match url.strip_prefix(prefix.as_str()) {
        Some("") | Some("newtab") => String::new(),
        Some(rest) => format!("rub://{rest}"),
        None => url.to_string(),
    }
}

fn respond(responder: Responder, status: u16, mime: &str, body: Cow<'static, [u8]>) {
    let mut b = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header("Referrer-Policy", "same-origin")
        .header("Cross-Origin-Resource-Policy", "same-origin");
    if mime.starts_with("text/html") {
        b = b.header("Content-Security-Policy", CSP);
    }
    match b.body(body) {
        Ok(r) => responder.respond(r),
        Err(_) => responder.respond(Response::new(Cow::Borrowed(&b""[..]))),
    }
}

fn not_found(responder: Responder) {
    respond(responder, 404, "text/plain", Cow::Borrowed(b"not found"));
}

fn internal_referer(req: &Request<Vec<u8>>) -> bool {
    req.headers()
        .get(header::REFERER)
        .and_then(|v| v.to_str().ok())
        .map(is_internal)
        .unwrap_or(false)
}

/// Keep an accidental large background or download preview from consuming the
/// document decoder's memory budget. Follow a regular file through a single handle.
fn read_image(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    const MAX: u64 = 16 * 1024 * 1024;
    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX { return None; }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX).then_some(bytes)
}

fn sniff_mime(b: &[u8]) -> &'static str {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if b.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if b.starts_with(b"GIF8") {
        "image/gif"
    } else if b.starts_with(&[0, 0, 1, 0]) {
        "image/x-icon"
    } else if b.starts_with(b"RIFF") {
        "image/webp"
    } else if b.iter().take(256).any(|c| *c == b'<') {
        "image/svg+xml"
    } else {
        "application/octet-stream"
    }
}

fn static_file(ctx: &ProtoCtx, rel: &str) -> Option<Cow<'static, [u8]>> {
    if rel.contains("..") || rel.contains('\\') || rel.contains(':') {
        return None;
    }
    if let Some(dev) = &ctx.dev_dir {
        if let Ok(b) = std::fs::read(dev.join(rel)) {
            return Some(Cow::Owned(b));
        }
    }
    UI.get_file(rel).map(|f| Cow::Borrowed(f.contents()))
}

fn safe_join(base: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    if p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(base.join(p))
}

pub fn handle(ctx: Arc<ProtoCtx>, req: Request<Vec<u8>>, responder: Responder) {
    let path = req.uri().path().to_string();
    let query = req.uri().query().unwrap_or("").to_string();

    let page = match path.as_str() {
        "/" | "/newtab" => Some("pages/newtab.html"),
        "/settings" => Some("pages/settings.html"),
        "/bookmarks" => Some("pages/bookmarks.html"),
        "/downloads" => Some("pages/downloads.html"),
        "/extensions" => Some("pages/extensions.html"),
        "/history" => Some("pages/history.html"),
        "/inspect" => Some("pages/inspect.html"),
        "/about" => Some("pages/about.html"),
        "/task" => Some("pages/task.html"),
        "/passwords" => Some("pages/passwords.html"),
        "/chrome" => Some("chrome/index.html"),
        "/popup" => Some("popup/index.html"),
        _ => None,
    };
    if let Some(p) = page {
        match static_file(&ctx, p) {
            Some(b) => respond(responder, 200, "text/html; charset=utf-8", b),
            None => not_found(responder),
        }
        return;
    }

    match path.as_str() {
        "/pages/engine-notices.txt" => {
            const ENGINE: &str = concat!(
                "RUB ", env!("CARGO_PKG_VERSION"), " · Servo 0.9 and local changes\n",
                "https://github.com/cailet0422/RUB/tree/v", env!("CARGO_PKG_VERSION"), "\n\n",
                include_str!("../vendor/servo-paint/LICENSE"), "\n\n",
                include_str!("../docs/yuv-license.md"), "\n",
                include_str!("../docs/render-licenses.md"), "\n",
                include_str!("../docs/hangul-license.md"), "\n",
            );
            #[cfg(windows)]
            const EXTRA: &str = include_str!("../packaging/windows/launcher/NOTICE.txt");
            #[cfg(target_os = "linux")]
            const EXTRA: &str = include_str!("../docs/dav1d-licenses.md");
            #[cfg(not(any(windows, target_os = "linux")))]
            const EXTRA: &str = "";
            respond(responder, 200, "text/plain; charset=utf-8",
                Cow::Owned([ENGINE, EXTRA].concat().into_bytes()));
        }
        "/viewer" => {
            let Some(p) = util::query_param(&query, "path") else { return not_found(responder) };
            let lang = ctx.lang.lock().map(|l| l.clone()).unwrap_or_else(|_| "ko".into());
            crate::engine::bridge::schedule(move || {
                let page = util::query_param(&query, "page").and_then(|p| p.parse().ok()).unwrap_or(1);
                let html = docview::render_page_at(Path::new(&p), &lang, page);
                respond(responder, 200, "text/html; charset=utf-8", Cow::Owned(html.into_bytes()));
            });
        }
        "/api/favicon" => {
            if !internal_referer(&req) {
                return not_found(responder);
            }
            let domain = util::query_param(&query, "domain").unwrap_or_default();
            crate::engine::bridge::schedule(move || match favicon(&ctx, &domain) {
                Some(b) => {
                    let m = sniff_mime(&b);
                    respond(responder, 200, m, Cow::Owned(b))
                }
                None => not_found(responder),
            });
        }
        "/api/file" => {
            if !internal_referer(&req) {
                return not_found(responder);
            }
            let Some(p) = util::query_param(&query, "path") else { return not_found(responder) };
            crate::engine::bridge::schedule(move || {
                let ext = util::ext_of(&p);
                let ok = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "avif" | "ico");
                match ok.then(|| read_image(Path::new(&p))).flatten() {
                    Some(b) => respond(responder, 200, util::mime_for(&ext), Cow::Owned(b)),
                    None => not_found(responder),
                }
            });
        }
        "/api/ext-icon" => {
            let dir = util::query_param(&query, "dir").unwrap_or_default();
            let file = util::query_param(&query, "file").unwrap_or_default();
            let p = crate::extensions::profile::icon(&ctx.data_dir, &dir, &file);
            match p.as_deref().and_then(read_image) {
                Some(b) => {
                    let m = sniff_mime(&b);
                    respond(responder, 200, m, Cow::Owned(b))
                }
                None => not_found(responder),
            }
        }
        "/api/capture" => {
            let b = ctx.capture.lock().ok().and_then(|c| c.clone());
            match b {
                Some(b) => respond(responder, 200, "image/png", Cow::Owned(b)),
                None => not_found(responder),
            }
        }
        "/api/theme" => {
            let id = util::query_param(&query, "id").unwrap_or_default();
            let file = util::query_param(&query, "file").unwrap_or_default();
            let p = safe_join(&ctx.data_dir.join("themes"), &id).and_then(|d| safe_join(&d, &file));
            match p.as_deref().and_then(read_image) {
                Some(b) => {
                    let m = sniff_mime(&b);
                    respond(responder, 200, m, Cow::Owned(b))
                }
                None => not_found(responder),
            }
        }
        "/api/bg" => {
            let name = util::query_param(&query, "name").unwrap_or_default();
            let p = safe_join(&ctx.data_dir.join("backgrounds"), &name);
            match p.as_deref().and_then(read_image) {
                Some(b) => {
                    let m = sniff_mime(&b);
                    respond(responder, 200, m, Cow::Owned(b))
                }
                None => not_found(responder),
            }
        }
        _ => {
            let rel = path.trim_start_matches('/');
            match static_file(&ctx, rel) {
                Some(b) => {
                    let ext = util::ext_of(rel);
                    respond(responder, 200, util::mime_for(&ext), b)
                }
                None => not_found(responder),
            }
        }
    }
}

#[cfg(windows)]
pub fn favicon_bytes(ctx: &ProtoCtx, domain: &str) -> Option<Vec<u8>> {
    favicon(ctx, domain)
}

fn favicon(ctx: &ProtoCtx, domain: &str) -> Option<Vec<u8>> {
    let d: String = domain
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
        .take(120)
        .collect();
    if d.is_empty() || !d.contains('.') {
        return None;
    }
    let dir = ctx.data_dir.join("favicons");
    let _ = std::fs::create_dir_all(&dir);
    let cache = dir.join(format!("{d}.img"));
    if let Some(b) = read_image(&cache) {
        return Some(b);
    }
    let miss = dir.join(format!("{d}.miss"));
    if let Ok(m) = std::fs::metadata(&miss).and_then(|m| m.modified()) {
        if m.elapsed().unwrap_or_default() < Duration::from_secs(86400) {
            return None;
        }
    }
    let agent = util::agent();
    let urls = [
        format!("https://www.google.com/s2/favicons?domain={d}&sz=128"),
        format!("https://icons.duckduckgo.com/ip3/{d}.ico"),
        format!("https://{d}/favicon.ico"),
    ];
    for u in urls {
        if let Ok(mut r) = agent.get(&u).call() {
            if let Ok(b) = r.body_mut().with_config().limit(2 * 1024 * 1024).read_to_vec() {
                if b.len() > 64 && sniff_mime(&b) != "application/octet-stream" {
                    let _ = std::fs::write(&cache, &b);
                    return Some(b);
                }
            }
        }
    }
    let _ = std::fs::write(&miss, b"");
    None
}
