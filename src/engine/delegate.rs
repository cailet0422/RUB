//! All calls into RUB are deferred until the current Servo dispatch finishes.
//! A navigation or replacement invalidates in-flight work for an old document.
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Weak;
use std::sync::Arc;

use content_security_policy::Destination;
use http::StatusCode;
use servo::{
    EmbedderControl, JSValue, LoadStatus, MediaSessionEvent,
    MediaSessionPlaybackState, NavigationRequest, WebResourceLoad, WebView as View,
    WebViewDelegate,
};
use url::Url;

use super::compositor::Layer;
use super::{Rect, Role, ViewSpec, WebView, bridge, tools};
use crate::app::App;
use crate::hooks::{self, Proxy, Src, WinKind, ctx, run};
use crate::protocol::{self, ProtoCtx};
use crate::{adblock, media, util};

pub(super) struct BrowserDelegate;
impl servo::ServoDelegate for BrowserDelegate {
    fn notify_error(&self, error: servo::ServoError) {
        util::log(|| format!("Servo: {error:?}"));
    }

    fn load_web_resource(&self, load: WebResourceLoad) {
        // Requests without a live owner, including worker requests, never
        // inherit the UI's authority.
        if protocol::is_reserved(load.request().url.as_url()) {
            bridge::reject(load, StatusCode::FORBIDDEN);
        }
    }
}

pub(super) struct Delegate {
    pub src: Src,
    pub role: Role,
    pub force_dark: std::rc::Rc<Cell<bool>>,
    pub parent: isize,
    pub kind: WinKind,
    pub scope: Option<String>,
    pub proxy: Proxy,
    pub proto: Arc<ProtoCtx>,
    pub layer: OnceCell<Weak<Layer>>,
    pub epoch: Cell<u64>,
    pub host_navigation: Cell<bool>,
    pub last_url: RefCell<Url>,
    pub bounds: Cell<Rect>,
    pub muted: Cell<bool>,
    pub pending_control: RefCell<Option<EmbedderControl>>,
}

impl Delegate {
    pub fn invalidate(&self) {
        self.epoch.set(self.epoch.get().wrapping_add(1));
        if let Some(layer) = self.layer() { layer.activation.clear(); }
        self.cancel_control();
    }

    fn layer(&self) -> Option<std::rc::Rc<Layer>> { self.layer.get()?.upgrade() }

    fn post(&self, view: &View, action: impl FnOnce(&mut App, Src) + Send + 'static) {
        let (src, id, epoch) = (self.src, view.id(), self.epoch.get());
        run(&self.proxy, move |app| {
            if app.src_wv(src).is_some_and(|wv| wv.matches_document(id, epoch)) {
                action(app, src)
            }
        });
    }

    fn tab(&self, view: &View, action: impl FnOnce(&mut App, u64) + Send + 'static) {
        if let Src::Tab(tab) = self.src {
            self.post(view, move |app, _| action(app, tab))
        }
    }

    /// The console notification is only a wake-up, never a command. Read queued
    /// messages back from the top-level document, not from an arbitrary iframe,
    /// and re-check its view identity, role and navigation generation at dispatch.
    fn drain_messages(&self, view: &View) {
        let (src, id, epoch) = (self.src, view.id(), self.epoch.get());
        let proxy = self.proxy.clone();
        let role = self.role;
        view.evaluate_javascript("window.__rubDrain?.()", move |result| {
            let Ok(JSValue::Array(messages)) = result else { return };
            if messages.is_empty() { return; }
            run(&proxy, move |app| {
                for msg in messages.into_iter().take(256) {
                    let JSValue::String(body) = msg else { continue };
                    if body.len() > 2 * 1024 * 1024 { continue; }
                    let Some(current) = app.src_wv(src).filter(|v| v.matches_document(id, epoch)) else { break };
                    let Some(url) = current.inner().url().filter(|u| role.permits(u)) else { break };
                    match role {
                        Role::Web => {
                            if let Src::Tab(tab) = src { app.on_content_message(tab, &url, &body); }
                        }
                        Role::Viewer => app.on_viewer_message(src, &url, &body),
                        _ if role.privileged() => app.on_ipc(src, url.as_str(), &body),
                        _ => {}
                    }
                }
            });
        });
    }
}

impl WebViewDelegate for Delegate {
    fn screen_geometry(&self, _view: View) -> Option<servo::ScreenGeometry> {
        // The builder requests viewport metrics before attaching its
        // layer. Use the window itself for that first device-size query.
        match self.layer.get() {
            Some(layer) => layer.upgrade()?.owner.screen_geometry(),
            None => super::compositor(self.parent).ok()?.screen_geometry(),
        }
    }

    fn notify_new_frame_ready(&self, _view: View) {
        if let Some(layer) = self.layer() { layer.frame_ready(); }
    }

    fn notify_cursor_changed(&self, _view: View, cursor: servo::Cursor) {
        if let Some(layer) = self.layer() { layer.cursor_changed(cursor); }
    }

    fn notify_url_changed(&self, view: View, url: Url) {
        self.last_url.replace(url);
        self.tab(&view, |app, tab| app.on_tab_history(tab));
    }

    fn notify_history_changed(&self, view: View, entries: Vec<Url>, current: usize) {
        if let Src::Tab(_) = self.src {
            tools::history_changed(&view, entries, current);
            self.tab(&view, |app, tab| app.on_tab_history(tab));
        }
    }

    fn notify_page_title_changed(&self, view: View, title: Option<String>) {
        if let Some(title) = title {
            tools::title_changed(&view, &title);
            self.tab(&view, move |app, tab| app.on_tab_title(tab, title));
        }
    }

    fn notify_favicon_changed(&self, view: View) {
        if self.role != Role::Web { return; }
        let uri = view.favicon().as_deref().and_then(favicon).unwrap_or_default();
        self.tab(&view, move |app, id| app.on_tab_favicon(id, uri));
    }

    fn notify_load_status_changed(&self, view: View, status: LoadStatus) {
        let url = view.url().unwrap_or_else(|| self.last_url.borrow().clone());
        if status == LoadStatus::Started { self.invalidate(); }
        if self.role != Role::Web {
            util::log(|| format!("RUB {:?} {} {status:?}", self.src, url.path()));
        }
        match status {
            LoadStatus::Started => self.tab(&view, move |app, tab| app.on_tab_nav_start(tab, url.into())),
            LoadStatus::HeadParsed => {
                self.host_navigation.set(false);
                if self.role == Role::Web && self.kind != WinKind::Incognito {
                    crate::extensions::head_parsed(&view, &url);
                }
                if self.role == Role::Web && self.muted.get() {
                    view.evaluate_javascript("window.__rubSetMuted?.(true)", |_| {});
                }
            }
            LoadStatus::Complete | LoadStatus::Stopped => {
                if self.role != Role::Web { self.drain_messages(&view); }
                let finished = status == LoadStatus::Complete;
                if finished && self.role == Role::Web && self.force_dark.get() {
                    view.evaluate_javascript("window.__rubDark?.(true)", |_| {});
                }
                if finished && self.role == Role::Extension && matches!(self.src, Src::ExtPopup) {
                    self.post(&view, |app, _| app.resize_extension_popup());
                }
                self.tab(&view, move |app, tab| {
                    if finished {
                        app.on_tab_load(tab, true, url.to_string());
                    } else if let Some(t) = app.tab_mut(tab) {
                        t.loading = false;
                        app.push_tab(tab);
                    }
                });
            }
        }
    }

    fn notify_media_session_event(&self, view: View, event: MediaSessionEvent) {
        if let MediaSessionEvent::PlaybackStateChange(state) = event {
            self.tab(&view, move |app, tab| app.on_tab_audio(tab, matches!(state, MediaSessionPlaybackState::Playing)));
        }
    }

    fn notify_fullscreen_state_changed(&self, view: View, fullscreen: bool) {
        self.tab(&view, move |app, tab| app.on_tab_fullscreen(tab, fullscreen));
    }

    fn notify_closed(&self, view: View) {
        if self.role == Role::Extension && matches!(self.src, Src::ExtPopup) {
            self.post(&view, |app, _| app.hide_ext_popup());
            return;
        }
        self.tab(&view, |app, tab| app.close_tab(tab));
    }

    fn notify_crashed(&self, view: View, reason: String, _: Option<String>) {
        util::log(|| format!("Servo page crashed: {reason}"));
        self.tab(&view, |app, tab| {
            if let Some(t) = app.tab_mut(tab) {
                t.loading = false;
                t.title = "RUB · Page crashed".into();
                app.push_tab(tab);
            }
        });
    }

    fn request_navigation(&self, view: View, request: NavigationRequest) {
        let url = &request.url;
        if self.role == Role::Extension && self.last_url.borrow().origin() != url.origin() {
            if matches!(url.scheme(), "http" | "https") && !protocol::is_reserved(url) {
                let address = url.to_string();
                self.tab(&view, move |app, tab| app.navigate(tab, &address));
            }
            request.deny();
            return;
        }
        if self.role == Role::Web {
            if !self.role.permits(url) || (url.scheme() == "file" && self.last_url.borrow().scheme() != "file") {
                request.deny();
                return;
            }
            #[cfg(windows)]
            if self.scope.as_ref().is_some_and(|scope| !crate::webapp::in_scope(scope, url.as_str())) {
                let address = url.to_string();
                self.tab(&view, move |app, _| app.open_in_browser(Some(address)));
                request.deny();
                return;
            }
            if let Some(path) = util::path_from_file_url(url.as_str())
                && crate::docview::is_convertible(&util::ext_of(&path.to_string_lossy())) {
                request.deny();
                self.tab(&view, move |app, tab| app.open_viewer(Some(tab), &path));
                return;
            }
        } else if !self.role.permits(url) {
            if matches!(self.role, Role::Page | Role::Viewer) && matches!(url.scheme(), "https" | "http")
                && !protocol::is_reserved(url) {
                let address = url.to_string();
                self.tab(&view, move |app, tab| app.navigate(tab, &address));
            }
            request.deny();
            return;
        }
        request.allow();
    }

    fn request_create_new(&self, _view: View, request: servo::CreateNewWebViewRequest) {
        let Src::Tab(opener) = self.src else { return };
        if self.role != Role::Web { return; }
        let Some(cx) = ctx() else { return };
        let id = hooks::next_tab_id();
        let spec = ViewSpec {
            src: Src::Tab(id), parent: self.parent, kind: self.kind, scope: self.scope.clone(),
            bounds: self.bounds.get(), theme: cx.dark.get(), visible: false, url: "about:blank",
        };
        if let Ok(wv) = WebView::build(&cx.env, &cx.proto, spec, Some(request)) {
            hooks::ADOPT.with_borrow_mut(|views| views.insert(id, wv));
            run(&self.proxy, move |app| app.adopt_tab(id, opener, "about:blank".into(), true));
        }
    }

    fn load_web_resource(&self, view: View, load: WebResourceLoad) {
        let req = load.request();
        let url = req.url.as_url();
        if self.role == Role::Extension {
            if url.origin() != self.last_url.borrow().origin() || req.is_redirect ||
                req.method != http::Method::GET || !self.role.permits(url) {
                bridge::reject(load, StatusCode::FORBIDDEN);
            } else if let Some(response) = crate::extensions::asset(url) {
                bridge::send(load, response);
            } else {
                bridge::reject(load, StatusCode::NOT_FOUND);
            }
            return;
        }
        if protocol::is_reserved(url) {
            bridge::serve(load, self.role, &self.proto, &self.proxy);
            return;
        }
        if self.role != Role::Web {
            // Only external images can be used by the shell. A redirect must
            // never inject external script, style or a new document.
            // The Rust document converters produce embedded raster images,
            // including a single PNG for the selected page of a PDF.
            let allowed_image = req.destination == Destination::Image &&
                (url.scheme() == "data" || (self.role != Role::Viewer &&
                    matches!(url.scheme(), "http" | "https" | "blob")));
            if !allowed_image {
                bridge::reject(load, StatusCode::FORBIDDEN);
            }
            return;
        }
        let Src::Tab(id) = self.src else { return };
        if req.is_for_main_frame {
            self.last_url.replace(url.clone());
        } else if let Some(c) = ctx() {
            let page = self.last_url.borrow();
            if c.ad_blocking.get() && adblock::should_block(req, page.as_str(), &c.adblock_allowlist.borrow()) {
                let response = adblock::response_for(url.as_str());
                bridge::send(load, response);
                self.tab(&view, |app, id| app.on_tab_ad_blocked(id));
                return;
            }
        }
        if !req.is_for_main_frame && media::might_be_media(url.as_str(), "")
            && let Some(kind) = media::classify(url.as_str(), "", -1) {
            let uri = url.to_string();
            self.tab(&view, move |app, _| app.on_media_found(id, uri, kind, String::new(), -1));
        }
    }

    fn show_console_message(&self, view: View, level: servo::ConsoleLogLevel, message: String) {
        if message == "RUB:outbox" {
            self.drain_messages(&view);
        } else if self.role != Role::Web {
            util::log(|| format!("RUB UI {level:?}: {}", message.chars().take(500).collect::<String>()));
        }
    }

    fn request_permission(&self, _: View, request: servo::PermissionRequest) {
        // No silent device access. A granted permission needs origin-aware UI.
        request.deny();
    }

    fn show_embedder_control(&self, view: View, control: EmbedderControl) {
        let Some(layer) = self.layer().filter(|l| l.visible()) else { return };
        match control {
            EmbedderControl::InputMethod(ime) => layer.show_ime(&ime),
            EmbedderControl::FilePicker(mut picker) => {
                let dialog = rfd::FileDialog::new();
                let paths = match (picker.select_directory(), picker.allow_select_multiple()) {
                    (true, true) => dialog.pick_folders(),
                    (true, false) => dialog.pick_folder().map(|path| vec![path]),
                    (false, true) => dialog.pick_files(),
                    (false, false) => dialog.pick_file().map(|path| vec![path]),
                };
                if let Some(paths) = paths {
                    picker.select(&paths);
                    picker.submit();
                } else {
                    picker.dismiss();
                }
            }
            other => self.show_control(view, other),
        }
    }

    fn hide_embedder_control(&self, _: View, id: servo::EmbedderControlId) {
        if let Some(layer) = self.layer() { layer.hide_ime(id); }
        if self.pending_control.borrow().as_ref().is_some_and(|control| control.id() == id) {
            self.cancel_control();
        }
    }
}


fn favicon(source: &servo::Image) -> Option<String> {
    use base64::Engine;
    use image::{ImageEncoder, RgbaImage};
    use servo::PixelFormat;
    let (w, h) = (source.width, source.height);
    if w == 0 || h == 0 || w > 1024 || h > 1024 { return None }
    let bpp = match source.format {
        PixelFormat::K8 => 1,
        PixelFormat::KA8 => 2,
        PixelFormat::RGB8 => 3,
        PixelFormat::RGBA8 | PixelFormat::BGRA8 => 4,
    };
    if source.data().len() != (w * h * bpp) as usize { return None }
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for pixel in source.data().chunks_exact(bpp as usize) {
        let color = match source.format {
            PixelFormat::K8 => [pixel[0], pixel[0], pixel[0], 255],
            PixelFormat::KA8 => [pixel[0], pixel[0], pixel[0], pixel[1]],
            PixelFormat::RGB8 => [pixel[0], pixel[1], pixel[2], 255],
            PixelFormat::RGBA8 => [pixel[0], pixel[1], pixel[2], pixel[3]],
            PixelFormat::BGRA8 => [pixel[2], pixel[1], pixel[0], pixel[3]],
        };
        rgba.extend_from_slice(&color);
    }
    let mut image = RgbaImage::from_raw(w, h, rgba)?;
    if w.max(h) > 48 {
        image = image::imageops::thumbnail(&image, 48, 48);
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&image, image.width(), image.height(), image::ExtendedColorType::Rgba8).ok()?;
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)))
}
