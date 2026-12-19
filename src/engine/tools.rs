//! Page tools shared by the Windows and Linux Servo hosts.

mod history;
mod inspect;
mod page;
mod print;
mod snapshot;

use std::cell::RefCell;
use std::collections::HashMap;

use servo::WebViewId;

use super::WebView;
use crate::hooks::{Proxy, run};

pub(crate) use history::{
    Retained, attach_history, can_nav, get_nav_history, history_changed, history_step, nav_to_history_entry,
    retain_history, title_changed,
};
pub(crate) use page::show_pending_source;
pub(crate) use snapshot::{expire_snapshot, snapshot};

#[derive(Default)]
struct ViewState {
    history: history::History,
    source: Option<String>,
    find_request: u64,
    inspector_target: Option<inspect::Target>,
}

thread_local! {
    // Own no strong references to Servo views. A discarded tab gets a new ID,
    // even if the tab itself survives.
    static STATE: RefCell<HashMap<WebViewId, ViewState>> = RefCell::new(HashMap::new());
}

pub(crate) fn tick(app: &mut crate::app::App) {
    expire_snapshot(app);
    inspect::expire(app);
}

pub(crate) fn forget_view(view: &servo::WebView) {
    let _ = STATE.try_with(|state| state.borrow_mut().remove(&view.id()));
    snapshot::forget(view.id());
}

fn next_request(id: WebViewId) -> u64 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let request = &mut state.entry(id).or_default().find_request;
        *request = request.wrapping_add(1);
        *request
    })
}

fn find(wv: &WebView, tab: u64, query: &str, case_sensitive: bool, step: i8, proxy: &Proxy) {
    let id = wv.inner().id();
    let request = next_request(id);
    let epoch = wv.document_epoch();
    let script = format!("{}({}, {case_sensitive}, {step})", include_str!("find.js"), serde_json::json!(query));
    let proxy = proxy.clone();
    wv.evaluate_script_with_callback(&script, move |value| {
        // Servo returns JS numbers as doubles, even for integer counts.
        let [active, total] = serde_json::from_str::<[f64; 2]>(&value).unwrap_or_default();
        run(&proxy, move |app| {
            if app.tab(tab).and_then(|t| t.wv.as_ref()).is_some_and(|v| v.matches_document(id, epoch))
                && STATE.with(|state| state.borrow().get(&id).is_some_and(|s| s.find_request == request))
            {
                app.on_find_stats(tab, active as u32, total as u32);
            }
        });
    });
}

pub(crate) fn find_start(wv: &WebView, tab: u64, query: &str, case_sensitive: bool, proxy: &Proxy) {
    find(wv, tab, query, case_sensitive, 0, proxy);
}

pub(crate) fn find_next(wv: &WebView, tab: u64, query: &str, case_sensitive: bool, proxy: &Proxy) {
    find(wv, tab, query, case_sensitive, 1, proxy);
}

pub(crate) fn find_prev(wv: &WebView, tab: u64, query: &str, case_sensitive: bool, proxy: &Proxy) {
    find(wv, tab, query, case_sensitive, -1, proxy);
}

pub(crate) fn find_stop(wv: &WebView) {
    next_request(wv.inner().id());
    wv.evaluate_script("window.__rubFind?.clear?.()");
}
