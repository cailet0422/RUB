//! `rub://` custom protocol: served as `http://rub.app/...` inside WebView2 (Windows)
//! and as `rub://app/...` in WebKitGTK (Linux), which uses custom schemes directly.

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use include_dir::{Dir, include_dir};
use wry::RequestAsyncResponder;
use wry::http::{Request, Response, header};

use crate::{docview, util};

static UI: Dir = include_dir!("$CARGO_MANIFEST_DIR/ui");

pub const ORIGIN: &str = if cfg!(windows) { "http://rub.app" } else { "rub://app" };

const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src * data: blob:; media-src * data: blob:; connect-src 'self'; font-src 'self' data:; frame-src 'none'; object-src 'none'";

pub struct ProtoCtx {
    pub data_dir: PathBuf,
    pub dev_dir: Option<PathBuf>,
    pub capture: Mutex<Option<Vec<u8>>>,
    pub lang: Mutex<String>,
}

/// Only migrate known pages from a Servo session. Never translate an
/// arbitrary reserved URL into a privileged file, popup or chrome request.
pub fn from_saved(saved: &str) -> String {
    if let Some(rest) = saved.strip_prefix("https://rub.invalid/") {
        let page = rest.split(['?', '#']).next().unwrap_or_default();
        return match page {
            "" | "newtab" | "settings" | "bookmarks" | "downloads" | "extensions"
            | "history" | "about" | "task" | "passwords" => format!("{ORIGIN}/{rest}"),
            _ => format!("{ORIGIN}/newtab"),
        };
    }
    if saved.starts_with("https://") && url::Url::parse(saved).is_ok_and(|u|
        u.host_str().is_some_and(|h| h.ends_with(".rub-extension.invalid")))
    {
        return format!("{ORIGIN}/extensions");
    }
    saved.to_string()
}

#[cfg(test)]
mod session_tests {
    use super::*;
    #[test]
    fn only_rewrites_known_beta_pages() {
        assert_eq!(from_saved("https://rub.invalid/settings#system"), format!("{ORIGIN}/settings#system"));
        assert_eq!(from_saved("https://rub.invalid/viewer?path=secret"), format!("{ORIGIN}/newtab"));
        assert_eq!(from_saved("https://id.rub-extension.invalid/popup"), format!("{ORIGIN}/extensions"));
        for url in ["https://rub.invalid.example/settings","https://rub.invalid@other.invalid/settings","https://example.com"] {
            assert_eq!(from_saved(url),url);
        }
    }
}

pub fn is_internal(url: &str) -> bool {
    match url.strip_prefix(ORIGIN) {
        Some(rest) => rest.is_empty() || rest.starts_with('/') || rest.starts_with('?'),
        // Linux: links like `rub://settings` load through the scheme directly.
        None => !cfg!(windows) && url.starts_with("rub://"),
    }
}

/// `rub://settings` -> `http://rub.app/settings` (old `brrr://` links still work)
pub fn to_internal(url: &str) -> String {
    if !cfg!(windows) && is_internal(url) && url.starts_with(ORIGIN) {
        return url.to_string();
    }
    match url.strip_prefix("rub://").or_else(|| url.strip_prefix("brrr://")) {
        Some(rest) => format!("{ORIGIN}/{}", rest.trim_start_matches('/')),
        None => url.to_string(),
    }
}

/// `http://rub.app/settings` -> `rub://settings`
pub fn to_display(url: &str) -> String {
    let prefix = format!("{ORIGIN}/");
    match url.strip_prefix(prefix.as_str()) {
        Some("") | Some("newtab") => String::new(),
        Some(rest) => format!("rub://{rest}"),
        None => url.to_string(),
    }
}

fn respond(responder: RequestAsyncResponder, status: u16, mime: &str, body: Cow<'static, [u8]>) {
    let mut b = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-cache");
    if mime.starts_with("text/html") {
        b = b.header("Content-Security-Policy", CSP);
    }
    match b.body(body) {
        Ok(r) => responder.respond(r),
        Err(_) => responder.respond(Response::new(Cow::Borrowed(&b""[..]))),
    }
}

fn not_found(responder: RequestAsyncResponder) {
    respond(responder, 404, "text/plain", Cow::Borrowed(b"not found"));
}

fn internal_referer(req: &Request<Vec<u8>>) -> bool {
    req.headers()
        .get(header::REFERER)
        .and_then(|v| v.to_str().ok())
        .map(is_internal)
        .unwrap_or(false)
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
    if rel.contains("..") {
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

pub fn handle(ctx: Arc<ProtoCtx>, req: Request<Vec<u8>>, responder: RequestAsyncResponder) {
    let mut path = req.uri().path().to_string();
    // `rub://settings` (Linux, typed or linked) means the page `settings`.
    let host = req.uri().host().unwrap_or("");
    if !host.is_empty() && host != "app" && host != "rub.app" {
        path = format!("/{host}{}", if path == "/" { "" } else { path.as_str() });
    }
    let query = req.uri().query().unwrap_or("").to_string();

    let page = match path.as_str() {
        "/" | "/newtab" => Some("pages/newtab.html"),
        "/settings" => Some("pages/settings.html"),
        "/bookmarks" => Some("pages/bookmarks.html"),
        "/downloads" => Some("pages/downloads.html"),
        "/extensions" => Some("pages/extensions.html"),
        "/history" => Some("pages/history.html"),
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
        "/viewer" => {
            let Some(p) = util::query_param(&query, "path") else { return not_found(responder) };
            let lang = ctx.lang.lock().map(|l| l.clone()).unwrap_or_else(|_| "ko".into());
            std::thread::spawn(move || {
                let html = docview::render_page(Path::new(&p), &lang);
                respond(responder, 200, "text/html; charset=utf-8", Cow::Owned(html.into_bytes()));
            });
        }
        "/api/favicon" => {
            if !internal_referer(&req) {
                return not_found(responder);
            }
            let domain = util::query_param(&query, "domain").unwrap_or_default();
            std::thread::spawn(move || match favicon(&ctx, &domain) {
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
            std::thread::spawn(move || {
                let ext = util::ext_of(&p);
                let ok = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "avif" | "ico");
                match ok.then(|| std::fs::read(&p).ok()).flatten() {
                    Some(b) => respond(responder, 200, util::mime_for(&ext), Cow::Owned(b)),
                    None => not_found(responder),
                }
            });
        }
        "/api/ext-icon" => {
            let dir = util::query_param(&query, "dir").unwrap_or_default();
            let file = util::query_param(&query, "file").unwrap_or_default();
            let base = ctx.data_dir.join("extensions");
            let p = safe_join(&base, &dir).and_then(|d| safe_join(&d, &file));
            match p.and_then(|p| std::fs::read(p).ok()) {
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
            match p.and_then(|p| std::fs::read(p).ok()) {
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
            match p.and_then(|p| std::fs::read(p).ok()) {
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
    if let Ok(b) = std::fs::read(&cache) {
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
