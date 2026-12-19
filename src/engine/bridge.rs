//! Intercept the reserved UI origin before the network. Servo's load handles
//! live on the UI thread. Background work receives only an integer and a proxy.
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};

use content_security_policy::Destination;
use http::{Method, Request, Response, StatusCode, header};
use servo::{WebResourceLoad, WebResourceResponse};
use url::Url;

use super::Role;
use crate::hooks::{Proxy, run};
use crate::protocol::{self, ProtoCtx};

type Reply = Response<Cow<'static, [u8]>>;
type Job = Box<dyn FnOnce() + Send>;
static NEXT: AtomicU64 = AtomicU64::new(1);
thread_local! {
    static PENDING: RefCell<HashMap<u64, WebResourceLoad>> = RefCell::new(HashMap::new());
}

/// Bound both threads and queued favicon/document requests. A full queue drops
/// its Responder, which sends an explicit error instead of falling through to DNS.
pub(crate) fn schedule(work: impl FnOnce() + Send + 'static) {
    static JOBS: OnceLock<mpsc::SyncSender<Job>> = OnceLock::new();
    let jobs = JOBS.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<Job>(96);
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..3 {
            let queue = rx.clone();
            std::thread::Builder::new().name("rub-assets".into()).spawn(move || loop {
                let job = queue.lock().unwrap().recv();
                let Ok(job) = job else { break };
                job();
            }).expect("asset worker");
        }
        tx
    });
    let _ = jobs.try_send(Box::new(work));
}

pub(crate) struct Responder {
    id: Option<u64>,
    proxy: Proxy,
}

impl Responder {
    pub(crate) fn respond(mut self, response: Reply) {
        self.complete(Some(response));
    }

    fn complete(&mut self, response: Option<Reply>) {
        let Some(id) = self.id.take() else { return };
        let deliver = move |load| match response {
            Some(response) => send(load, response),
            None => reject(load, StatusCode::SERVICE_UNAVAILABLE),
        };
        // The static files finish synchronously without an extra wakeup.
        if let Some(load) = PENDING.with_borrow_mut(|p| p.remove(&id)) {
            deliver(load);
        } else {
            run(&self.proxy, move |_| {
                if let Some(load) = PENDING.with_borrow_mut(|p| p.remove(&id)) {
                    deliver(load);
                }
            });
        }
    }
}

impl Drop for Responder {
    fn drop(&mut self) { self.complete(None); }
}

pub fn reject(load: WebResourceLoad, code: StatusCode) {
    let response = WebResourceResponse::new(load.request().url.as_url().clone())
        .status_code(code)
        .status_message(code.canonical_reason().unwrap_or("Blocked").as_bytes().to_vec());
    load.intercept(response).finish();
}

pub fn send(load: WebResourceLoad, response: Reply) {
    let (mut parts, body) = response.into_parts();
    parts.headers.insert(header::CONTENT_LENGTH, body.len().into());
    let response = WebResourceResponse::new(load.request().url.as_url().clone())
        .status_code(parts.status)
        .status_message(parts.status.canonical_reason().unwrap_or("").as_bytes().to_vec())
        .headers(parts.headers);
    let mut stream = load.intercept(response);
    if !body.is_empty() { stream.send_body_data(body.into_owned()); }
    stream.finish();
}

fn allowed(role: Role, url: &Url, main: bool) -> bool {
    if !protocol::is_internal(url.as_str()) || matches!(role, Role::Web | Role::Extension) { return false; }
    if main { return role.permits(url); }
    let path = url.path();
    // Document contents and files from a user's profile are not UI code.
    if role == Role::Viewer {
        return matches!(path, "/shared/theme.css" | "/pages/viewer.css" | "/shared/i18n.js" |
            "/shared/brrr.js" | "/pages/viewer.js");
    }
    path.starts_with("/shared/") || path.starts_with("/pages/") ||
        path.starts_with("/chrome/") || path.starts_with("/popup/") ||
        matches!(path, "/api/favicon" | "/api/file" | "/api/ext-icon" | "/api/capture" | "/api/theme" | "/api/bg")
}

pub(super) fn serve(load: WebResourceLoad, role: Role, ctx: &Arc<ProtoCtx>, proxy: &Proxy) {
    let request = load.request();
    let url = request.url.as_url();
    if request.method != Method::GET || request.is_redirect ||
        (url.path().starts_with("/api/") && request.destination != Destination::Image) ||
        !allowed(role, url, request.is_for_main_frame) {
        reject(load, StatusCode::FORBIDDEN);
        return;
    }
    let Ok(mut req) = Request::get(url.as_str()).body(Vec::new()) else {
        reject(load, StatusCode::BAD_REQUEST);
        return;
    };
    if let Some(referer) = request.referrer_url.as_ref()
        && let Ok(value) = referer.as_url().as_str().parse() {
        req.headers_mut().insert(header::REFERER, value);
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    PENDING.with_borrow_mut(|p| p.insert(id, load));
    protocol::handle(ctx.clone(), req, Responder { id: Some(id), proxy: proxy.clone() });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn web_content_does_not_receive_ui_resources() {
        for path in ["/settings", "/shared/brrr.js", "/api/file?path=x", "/chrome", "/viewer?path=x"] {
            let url = Url::parse(&format!("{}{path}", protocol::ORIGIN)).unwrap();
            assert!(!allowed(Role::Web, &url, true));
            assert!(!allowed(Role::Web, &url, false));
            assert!(!allowed(Role::Extension, &url, false));
        }
    }
    #[test]
    fn converted_documents_are_isolated_from_profile_endpoints() {
        let url = |s: &str| Url::parse(&format!("{}{s}",protocol::ORIGIN)).unwrap();
        assert!(!allowed(Role::Viewer, &url("/api/capture"), false));
        assert!(allowed(Role::Viewer, &url("/pages/viewer.css"), false));
        assert!(!allowed(Role::Page, &url("/api/file?path=foo.svg"), true));
        assert!(!allowed(Role::Chrome, &url("/viewer"), false));
    }
}
