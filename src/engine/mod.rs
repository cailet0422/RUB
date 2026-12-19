//! RUB's webview host. The chrome, popup and tab surfaces have different trust
//! levels but use a single Servo instance. No operating system webview is used.
pub(crate) mod bridge;
pub mod compositor;
pub(crate) mod controls;
mod delegate;
mod input;
pub mod media;
pub(crate) mod memory;
mod preferences;
pub mod tools;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use compositor::{Compositor, Layer};
use delegate::Delegate;
use euclid::Scale;
use serde_json::Value;
use servo::{JSValue, Servo, ServoBuilder, UserContentManager, UserScript};
use url::Url;
use winit::window::Window;

use crate::hooks::{self, Proxy, Src, UserEvent, WinKind};
use crate::protocol::{self, ProtoCtx};
use crate::store::Store;
use crate::util;

pub const VERSION: &str = "0.9.0";

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A burst of layout, network and animation messages only needs one OS wake.
#[derive(Clone)]
struct Waker {
    proxy: Proxy,
    pending: Arc<AtomicBool>,
}

impl servo::EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn servo::EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            let _ = self.proxy.send_event(UserEvent::Pump);
        }
    }
}

#[derive(Clone)]
pub struct Env {
    pub servo: Servo,
    wake: Waker,
    pub user_agent: String,
    pub accelerated: bool,
    pub private: bool,
    pub(crate) force_dark: Rc<Cell<bool>>,
    scripts: Rc<ScriptSets>,
}

// Servo copies each added script to its constellation. Have one set per trust
// boundary so a new tab does not duplicate browser script registrations. A
// settings change updates the scripts for every subsequent document load.
struct ScriptSets {
    ui: Rc<UserContentManager>,
    web: Rc<UserContentManager>,
    video: RefCell<Option<Rc<UserScript>>>,
}

impl ScriptSets {
    fn new(servo: &Servo, private: bool) -> Self {
        let ui = Rc::new(UserContentManager::new(servo));
        let web = Rc::new(UserContentManager::new(servo));
        let content = include_str!("content.js")
            .replace("/* gestures */", include_str!("../../ui/shared/mouse-gestures.js"));
        for source in [include_str!("../tab_media_visibility.js").to_owned(), include_str!("dark.js").to_owned(), content] {
            web.add_script(Rc::new(UserScript::new(source, None)));
        }
        if !private {
            web.add_script(Rc::new(UserScript::new(crate::extensions::STORE_BRIDGE_JS.into(), None)));
        }
        Self { ui, web, video: RefCell::new(None) }
    }
}

impl Env {
    pub fn new(store: &Store, proxy: &Proxy, kind: WinKind) -> Self {
        let private = kind == WinKind::Incognito;
        let accelerated = store.settings.hw_accel;
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        if let Err(error) = media::init(accelerated) {
            eprintln!("GStreamer initialization failed: {error}");
        }
        if !private {
            media::observe_video_output();
        }
        let (opts, prefs) = preferences::build(store, kind);
        crate::http_policy::install(&prefs);
        let user_agent = prefs.user_agent.clone();
        let wake = Waker { proxy: proxy.clone(), pending: Arc::default() };
        let events = proxy.clone();
        net::navigation_body::set_receiver(move |body| {
            hooks::run(&events, move |app| app.on_navigation_body(body));
        });
        crate::downloads::register_generated_downloads(proxy.clone());
        let servo = ServoBuilder::default()
            .preferences(prefs)
            .opts(opts)
            .event_loop_waker(Box::new(wake.clone()))
            .build();
        servo.set_delegate(Rc::new(delegate::BrowserDelegate));
        let scripts = Rc::new(ScriptSets::new(&servo, private));
        let force_dark = Rc::new(Cell::new(store.settings.force_dark_web));
        let env = Self { servo, wake, user_agent, accelerated, private, force_dark, scripts };
        env.update_adblock_script(&store.settings);
        env
    }

    pub(crate) fn update_adblock_script(&self, settings: &crate::store::Settings) {
        if let Some(script) = self.scripts.video.take() {
            self.scripts.web.remove_script(script);
        }
        if settings.ad_blocking {
            let allowed = settings.adblock_allowlist.iter().map(|h| crate::adblock::normalize_host(h)).collect();
            let source = crate::adblock::video_script(true, &allowed);
            let script = Rc::new(UserScript::new(source, None));
            self.scripts.web.add_script(script.clone());
            self.scripts.video.replace(Some(script));
        }
    }

    pub fn pump(&self) {
        self.wake.pending.store(false, Ordering::Release);
        self.servo.spin_event_loop();
    }

    pub fn clear_site_data(&self) {
        let manager = self.servo.site_data_manager();
        let storage = servo::StorageType::all();
        let sites: Vec<_> = manager.site_data(storage).iter().map(|s| s.name()).collect();
        manager.clear_site_data(&sites.iter().map(String::as_str).collect::<Vec<_>>(), storage);
        manager.clear_cookies(None);
        self.servo.network_manager().clear_cache();
    }
}

thread_local! {
    // A compositor can die as soon as the last view in its window goes away.
    static WINDOWS: RefCell<HashMap<isize, Weak<Compositor>>> = RefCell::new(HashMap::new());
}

pub fn register_window(handle: isize, window: Arc<Window>, env: &Env) -> Result<Rc<Compositor>, String> {
    let compositor = Compositor::new(window, env.accelerated, env.wake.proxy.clone())?;
    WINDOWS.with_borrow_mut(|windows| windows.insert(handle, Rc::downgrade(&compositor)));
    Ok(compositor)
}

pub fn unregister_window(handle: isize) {
    WINDOWS.with_borrow_mut(|windows| windows.remove(&handle));
}

fn compositor(handle: isize) -> Result<Rc<Compositor>, String> {
    WINDOWS.with_borrow(|windows| windows.get(&handle).and_then(Weak::upgrade))
        .ok_or_else(|| "RUB window closed".to_string())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Role {
    Chrome,
    Popup,
    Page,
    Extension,
    Viewer,
    Web,
}

impl Role {
    pub fn for_tab(url: &Url) -> Self {
        if crate::extensions::extension_id(url).is_some() { return Self::Extension; }
        if !protocol::is_internal(url.as_str()) {
            Self::Web
        } else if url.path() == "/viewer" {
            Self::Viewer
        } else {
            Self::Page
        }
    }

    pub fn privileged(self) -> bool {
        matches!(self, Self::Chrome | Self::Popup | Self::Page)
    }

    /// Never infer privileges from a location chosen by a document. A transition
    /// to a different role always requires the host to construct a different view.
    fn permits(self, url: &Url) -> bool {
        match self {
            Self::Web => {
                matches!(url.scheme(), "http" | "https" | "file" | "data" | "blob") &&
                    !protocol::is_reserved(url) || url.as_str() == "about:blank"
            }
            Self::Extension => crate::extensions::extension_id(url).is_some(),
            Self::Viewer => protocol::is_internal(url.as_str()) && url.path() == "/viewer",
            Self::Chrome => protocol::is_internal(url.as_str()) && url.path() == "/chrome",
            Self::Popup => protocol::is_internal(url.as_str()) && url.path() == "/popup",
            Self::Page => protocol::is_internal(url.as_str()) && protocol::is_page(url.path()),
        }
    }
}

pub struct ViewSpec<'a> {
    pub src: Src,
    pub url: &'a str,
    pub bounds: Rect,
    pub visible: bool,
    pub parent: isize,
    pub kind: WinKind,
    pub scope: Option<String>,
    pub theme: u8,
}

pub struct WebView {
    view: servo::WebView,
    layer: Rc<Layer>,
    delegate: Rc<Delegate>,
}

impl WebView {
    pub fn new(env: &Env, proto: &Arc<ProtoCtx>, spec: ViewSpec<'_>) -> Result<Self, String> {
        Self::build(env, proto, spec, None)
    }

    fn build(
        env: &Env,
        proto: &Arc<ProtoCtx>,
        spec: ViewSpec<'_>,
        related: Option<servo::CreateNewWebViewRequest>,
    ) -> Result<Self, String> {
        let url = Url::parse(spec.url).map_err(|e| e.to_string())?;
        let role = match spec.src {
            Src::Ui(_) => Role::Chrome,
            Src::Popup => Role::Popup,
            Src::Tab(_) => Role::for_tab(&url),
            Src::ExtPopup => Role::Extension,
        };
        if !role.permits(&url) || (related.is_some() && role != Role::Web) || (role == Role::Extension && env.private) {
            return Err("Invalid address for this view".into());
        }
        let compositor = compositor(spec.parent)?;
        let surface = compositor.surface(spec.src, spec.bounds)?;
        let delegate = Rc::new(Delegate {
            src: spec.src,
            role,
            parent: spec.parent,
            kind: spec.kind,
            scope: spec.scope,
            proxy: env.wake.proxy.clone(),
            proto: proto.clone(),
            layer: OnceCell::new(),
            epoch: Cell::new(0),
            force_dark: env.force_dark.clone(),
            host_navigation: Cell::new(related.is_none() && matches!(url.scheme(), "http" | "https")),
            last_url: RefCell::new(url.clone()),
            bounds: Cell::new(spec.bounds),
            muted: Cell::new(std::env::var_os("RUB_MUTE_AUDIO").is_some()),
            pending_control: RefCell::new(None),
        });
        let mut builder = if let Some(request) = related {
            request.builder(surface.context())
        } else {
            servo::WebViewBuilder::new(&env.servo, surface.context()).url(url)
        };
        let scripts = match role {
            Role::Extension => crate::extensions::package_scripts(&env.servo, &delegate.last_url.borrow())?,
            Role::Web => env.scripts.web.clone(),
            _ => env.scripts.ui.clone(),
        };
        builder = builder.user_content_manager(scripts);
        let view = builder
            .hidpi_scale_factor(Scale::new(compositor.scale_factor() as f32))
            .delegate(delegate.clone())
            .build();
        let layer = compositor.attach(surface, view.clone(), spec.visible);
        delegate.layer.set(Rc::downgrade(&layer)).ok();
        let webview = Self { view, layer, delegate };
        hooks::set_theme(&webview, hooks::theme_of(spec.theme));
        Ok(webview)
    }

    pub(crate) fn set_theme(&self, requested: servo::Theme) {
        let web = self.delegate.role == Role::Web;
        let force = web && self.delegate.force_dark.get();
        self.view.notify_theme_change(if force { servo::Theme::Dark } else { requested });
        if web {
            self.view.evaluate_javascript(&format!("window.__rubDark?.({force})"), |_| {});
        }
    }

    pub fn take_activation(&self) -> Option<winit::event::MouseButton> {
        self.layer.take_activation()
    }

    pub fn inner(&self) -> &servo::WebView { &self.view }

    pub(crate) fn accepts_generated_download(&self, view: servo::WebViewId, page: &str) -> bool {
        self.delegate.role == Role::Web && self.view.id() == view && self.layer.visible()
            && self.delegate.last_url.borrow().as_str() == page
            && self.view.url().is_some_and(|url| url.as_str() == page)
            && self.take_activation() == Some(winit::event::MouseButton::Left)
    }

    pub(crate) fn accepts_body(&self, body: &net::navigation_body::NavigationBody) -> bool {
        if self.delegate.role != Role::Web || self.view.id() != body.view { return false; }
        let current = self.delegate.last_url.borrow();
        if current.as_str().split('#').next() != body.url.split('#').next() { return false; }
        let host = self.delegate.host_navigation.replace(false);
        host || body.user_activation || self.take_activation() == Some(winit::event::MouseButton::Left)
    }

    pub fn can_load(&self, address: &str) -> bool {
        Url::parse(address).is_ok_and(|u| self.delegate.role.permits(&u) && (self.delegate.role != Role::Extension || u.origin() == self.delegate.last_url.borrow().origin()))
    }

    pub fn privileged(&self) -> bool { self.delegate.role.privileged() }

    pub fn document_epoch(&self) -> u64 { self.delegate.epoch.get() }

    pub fn matches_document(&self, id: servo::WebViewId, epoch: u64) -> bool {
        self.view.id() == id && self.delegate.epoch.get() == epoch
    }

    pub fn load_url(&self, address: &str) -> Result<(), String> {
        let url = Url::parse(address).map_err(|e| e.to_string())?;
        if !self.delegate.role.permits(&url) {
            return Err("Incompatible navigation".into());
        }
        self.delegate.invalidate();
        self.delegate.host_navigation.set(true);
        self.view.load(url);
        Ok(())
    }

    pub fn reload(&self) {
        self.view.reload()
    }

    pub fn set_bounds(&self, bounds: Rect) {
        self.delegate.bounds.set(bounds);
        self.layer.set_bounds(bounds);
    }

    pub fn set_visible(&self, visible: bool) {
        self.layer.set_visible(visible);
    }

    pub fn set_background_color(&self, rgba: (u8, u8, u8, u8)) {
        self.layer.set_background_color(rgba);
    }

    pub fn focus(&self) { self.layer.focus() }

    pub fn reparent(&self, parent: isize) -> bool {
        compositor(parent).is_ok_and(|window| self.layer.reparent(&window))
    }

    pub fn evaluate_script(&self, script: &str) {
        let trusted = self.privileged();
        self.view.evaluate_javascript(script, move |result| {
            if trusted && let Err(error) = result {
                util::log(|| format!("RUB UI script failed: {error:?}"));
            }
        });
    }

    pub fn evaluate_script_with_callback(&self, script: &str, callback: impl FnOnce(String) + 'static) {
        self.view.evaluate_javascript(script, move |result| {
            callback(result.ok().map(js_value).unwrap_or(Value::Null).to_string());
        });
    }

    pub fn set_muted(&self, muted: bool) {
        let muted = muted || std::env::var_os("RUB_MUTE_AUDIO").is_some();
        self.delegate.muted.set(muted);
        self.evaluate_script(&format!("window.__rubSetMuted?.({muted})"));
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        self.delegate.invalidate();
        tools::forget_view(&self.view);
        memory::request();
    }
}

fn js_value(value: JSValue) -> Value {
    match value {
        JSValue::Null | JSValue::Undefined => Value::Null,
        JSValue::Boolean(b) => Value::Bool(b),
        JSValue::Number(n) => Value::from(n),
        JSValue::String(s) => Value::String(s),
        JSValue::Array(items) => Value::Array(items.into_iter().map(js_value).collect()),
        JSValue::Object(object) => Value::Object(object.into_iter().map(|(k,v)| (k,js_value(v))).collect()),
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_tab_cannot_become_chrome_by_navigating() {
        for url in ["https://rub.invalid/chrome", "https://rub.invalid/popup", "https://rub.invalid/api/capture",
                    "https://rub.invalid/api/file?path=anything", "https://rub.invalid/viewer", "file:///tmp/x"] {
            assert!(!Role::Page.permits(&Url::parse(url).unwrap()));
        }
        for url in ["https://rub.invalid/settings", "https://rub.invalid/chrome", "https://rub.invalid:81/chrome",
                    "https://user@rub.invalid/chrome", "javascript:alert(1)", "rub://app/settings"] {
            assert!(!Role::Web.permits(&Url::parse(url).unwrap()));
        }
        assert!(Role::Web.permits(&Url::parse("https://rub.invalid.example.com/").unwrap()));
    }
}
