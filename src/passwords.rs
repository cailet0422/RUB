//! Password manager (Windows; on Linux the vault format is shared but saving is off
//! until there is an OS-backed key store and an isolated script world to watch forms).
//!
//! - Passwords are encrypted with Windows DPAPI (tied to the Windows account).
//! - Login forms are watched by a script running in an isolated JavaScript world
//!   (page scripts cannot see it or talk to its channel), wired up through the
//!   DevTools protocol: `Runtime.addBinding` + `Page.addScriptToEvaluateOnNewDocument`.
//! - Revealing, copying or exporting passwords asks for Windows Hello when available.

use std::time::{Duration, Instant};

#[cfg(windows)]
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use wry::WebView;
#[cfg(windows)]
use {
    crate::hooks::{Proxy, pwstr_get},
    webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
    webview2_com::{CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler},
    windows::Win32::Foundation::{HLOCAL, LocalFree},
    windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData},
    windows::core::HSTRING,
    wry::WebViewExtWindows,
};

use crate::app::App;
use crate::hooks::{Src, run};
use crate::util::{self, now_ms};

// ------------------------------------------------------------------ vault

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Cred {
    pub id: u64,
    pub origin: String,
    pub username: String,
    /// base64 of the DPAPI-protected password
    pub pw: String,
    pub note: String,
    pub created: u64,
    pub updated: u64,
    pub used: u64,
    pub times: u32,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Vault {
    pub next_id: u64,
    pub creds: Vec<Cred>,
    pub never: Vec<String>,
}

#[cfg(windows)]
const ENTROPY: &[u8] = b"BRRR-password-vault-v1";

/// Saving is only available where the OS protects the key (DPAPI on Windows).
pub const SUPPORTED: bool = cfg!(windows);

#[cfg(not(windows))]
pub fn protect(_plain: &str) -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn unprotect(_b64: &str) -> Option<String> {
    None
}

#[cfg(windows)]
pub fn protect(plain: &str) -> Option<String> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: plain.len() as u32, pbData: plain.as_ptr() as *mut u8 };
        let ent = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(&input, &HSTRING::from("RUB"), Some(&ent), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
        Some(base64::engine::general_purpose::STANDARD.encode(bytes))
    }
}

#[cfg(windows)]
pub fn unprotect(b64: &str) -> Option<String> {
    let data = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let ent = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&input, None, Some(&ent), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
        String::from_utf8(bytes).ok()
    }
}

impl Vault {
    pub fn for_origin(&self, origin: &str) -> Vec<&Cred> {
        let mut v: Vec<&Cred> = self.creds.iter().filter(|c| c.origin == origin).collect();
        v.sort_by(|a, b| b.used.max(b.updated).cmp(&a.used.max(a.updated)));
        v
    }
    pub fn get_mut(&mut self, id: u64) -> Option<&mut Cred> {
        self.creds.iter_mut().find(|c| c.id == id)
    }
    pub fn add(&mut self, origin: &str, user: &str, pass: &str, note: &str) -> Option<u64> {
        let pw = protect(pass)?;
        self.next_id += 1;
        let id = self.next_id;
        let now = now_ms();
        self.creds.push(Cred { id, origin: origin.into(), username: user.into(), pw, note: note.into(), created: now, updated: now, used: 0, times: 0 });
        Some(id)
    }
}

pub fn origin_of(url: &str) -> Option<String> {
    let u = url::Url::parse(url.trim()).ok()?;
    match u.scheme() {
        "http" | "https" => Some(u.origin().ascii_serialization()),
        _ => None,
    }
}

// ------------------------------------------------------------------ runtime state

pub struct Pending {
    pub tab: u64,
    pub ctx: u64,
    pub origin: String,
    pub user: String,
    pub pass: String,
    pub update_id: Option<u64>,
    pub at: Instant,
}

#[derive(Default)]
pub struct PwState {
    pub pending: Option<Pending>,
    pub verified_until: Option<Instant>,
    pub clip: Option<(Instant, String)>,
    /// ID typed on the first step of a two-step login, per tab: (origin, ID, when).
    pub step_user: std::collections::HashMap<u64, (String, String, Instant)>,
}

impl PwState {
    pub fn tick(&mut self) {
        if let Some((at, text)) = &self.clip {
            if at.elapsed() > Duration::from_secs(30) {
                // Clear the copied password if it is still on the clipboard.
                if let Ok(mut c) = arboard::Clipboard::new() {
                    if c.get_text().map(|t| &t == text).unwrap_or(false) {
                        let _ = c.clear();
                    }
                }
                self.clip = None;
            }
        }
        if self.pending.as_ref().map(|p| p.at.elapsed() > Duration::from_secs(600)).unwrap_or(false) {
            self.pending = None;
        }
        self.step_user.retain(|_, (_, _, at)| at.elapsed() < Duration::from_secs(STEP_USER_SECS));
    }
    pub fn verified(&self) -> bool {
        self.verified_until.map(|t| Instant::now() < t).unwrap_or(false)
    }
}

/// How long an ID from a login's first step waits for its password step.
const STEP_USER_SECS: u64 = 15 * 60;

// ------------------------------------------------------------------ page wiring

const PW_JS: &str = r#"(() => {
  if (window.__brrrPwInit) return; window.__brrrPwInit = true;
  const post = (o) => { try { __brrrPw(JSON.stringify(o)); } catch (e) {} };
  const vis = (el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== 'hidden'; };
  const pwFields = () => [...document.querySelectorAll('input[type=password]')].filter(vis);
  const typeOf = (i) => (i.getAttribute('type') || '').toLowerCase();
  const isText = (i) => ['text', 'email', 'tel', ''].includes(typeOf(i)) && vis(i) && !i.disabled;
  const USER_RE = /user|login|mail|account|identifier|^id$|_id$|아이디|사용자/i;
  const hint = (i) => (i.name || '') + ' ' + (i.id || '') + ' ' + (i.autocomplete || '') + ' ' + (i.placeholder || '') + ' ' + (i.getAttribute('aria-label') || '');
  const looksUser = (i) => typeOf(i) === 'email' || USER_RE.test(hint(i));
  const userFieldFor = (pw) => {
    const scope = pw.form || document;
    const inputs = [...scope.querySelectorAll('input')].filter(isText);
    let best = null;
    for (const i of inputs) { if (i.compareDocumentPosition(pw) & Node.DOCUMENT_POSITION_FOLLOWING) best = i; }
    if (!best) best = inputs.find(looksUser);
    return best || null;
  };
  // Two-step logins (Google, Microsoft...): on the password step the ID is no longer an
  // editable box; it is kept in a hidden input or shown as a label.
  const hiddenUser = () => {
    for (const i of document.querySelectorAll('input')) {
      const v = (i.value || '').trim();
      if (!v || v.length > 200 || ['password', 'checkbox', 'radio', 'submit', 'button', 'image', 'file'].includes(typeOf(i))) continue;
      if ((i.autocomplete || '').toLowerCase().includes('username') || /^(identifier|username|user_?name|email|login|loginfmt|user_?id|login_?id|account)$/i.test(i.name || '')) return v;
    }
    for (const el of document.querySelectorAll('[data-email],[data-identifier],[data-username]')) {
      const v = (el.getAttribute('data-email') || el.getAttribute('data-identifier') || el.getAttribute('data-username') || '').trim();
      if (v && v.length <= 200) return v;
    }
    return '';
  };
  // An ID box shown without a password box (first step of a two-step login).
  // strict: only boxes the site marks as the login ID (autocomplete="username").
  const userStep = (strict) => {
    if (pwFields().length) return null;
    const ins = [...document.querySelectorAll('input')].filter(isText);
    return ins.find((i) => (i.autocomplete || '').toLowerCase().includes('username')) || (strict ? null : ins.find(looksUser)) || null;
  };
  let lastSent = '';
  const capture = () => {
    const pw = pwFields().find((p) => p.value);
    if (!pw || pw.autocomplete === 'one-time-code') return;
    const u = userFieldFor(pw);
    const user = (u ? u.value.trim() : '') || hiddenUser();
    const key = user + '\u0000' + pw.value;
    if (key === lastSent) return;
    lastSent = key;
    post({ t: 'capture', origin: location.origin, user, pass: pw.value });
  };
  let lastUser = '';
  const rememberUser = () => {
    const f = userStep(false);
    const v = f ? f.value.trim() : '';
    if (!v || v.length > 200 || v === lastUser) return;
    lastUser = v;
    post({ t: 'user', origin: location.origin, user: v });
  };
  let hasLoginCandidate = false;
  const quickHasLogin = () => !!document.querySelector('input[type=password],input[autocomplete*=username],input[type=email]');
  const onSubmitLike = () => { if (!hasLoginCandidate && !quickHasLogin()) return; capture(); rememberUser(); };
  document.addEventListener('submit', onSubmitLike, true);
  // Read the fields right away (this capture-phase listener runs before the page's own
  // handler, which may swap the form out) and once more after it (values it set).
  document.addEventListener('click', (e) => {
    if (!hasLoginCandidate && !document.querySelector('input[type=password],input[autocomplete*=username]')) return;
    const b = e.target && e.target.closest && e.target.closest('button,input[type=submit],input[type=button],input[type=image],[role=button],a');
    if (!b) return;
    if (pwFields().some((p) => p.value)) { capture(); setTimeout(capture, 0); }
    else if (userStep(false)) { rememberUser(); setTimeout(rememberUser, 0); }
  }, true);
  document.addEventListener('focusin', (e) => {
    const t = e.target;
    if (t && t.tagName === 'INPUT' && (typeOf(t) === 'password' || looksUser(t))) {
      hasLoginCandidate = true;
      if (queries < 4) schedule();
    }
  }, true);
  document.addEventListener('keydown', (e) => { if (e.key === 'Enter' && e.target && e.target.tagName === 'INPUT') { onSubmitLike(); setTimeout(onSubmitLike, 0); } }, true);
  window.addEventListener('pagehide', onSubmitLike, true);
  const setVal = (el, v) => {
    const d = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
    el.focus();
    d.set.call(el, v);
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };
  window.__brrrPwFill = (user, pass, force) => {
    const pw = pwFields()[0];
    if (!pw) {
      // First step of a two-step login: only the ID.
      const f = userStep(true);
      if (!f || !user || (f.value && !force)) return false;
      setVal(f, user);
      return true;
    }
    if (pw.value && !force) return false;
    const u = userFieldFor(pw);
    if (u && user && (!u.value || force)) setVal(u, user);
    setVal(pw, pass);
    pw.blur();
    return true;
  };
  let queries = 0, timer = null, mutTimer = null;
  const query = () => {
    if (queries >= 4) return;
    if (!quickHasLogin()) return;
    hasLoginCandidate = true;
    if (!pwFields().length && !userStep(true)) return;
    queries++;
    post({ t: 'query', origin: location.origin });
  };
  const schedule = () => { clearTimeout(timer); timer = setTimeout(query, 350); };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', schedule); else schedule();
  // Debounced observer so massive SPAs (e.g. YouTube Shorts/comments) never run full-DOM queries per mutation.
  try {
    const mo = new MutationObserver(() => {
      if (queries >= 4) { mo.disconnect(); return; }
      if (mutTimer) return;
      mutTimer = setTimeout(() => {
        mutTimer = null;
        if (queries < 4 && document.querySelector('input[type=password],input[autocomplete*=username]')) {
          hasLoginCandidate = true;
          schedule();
        }
      }, 900);
    });
    mo.observe(document.documentElement, { childList: true, subtree: true });
  } catch (e) {}
})();"#;

#[cfg(windows)]
fn cdp_fire(core: &ICoreWebView2, method: &str, params: &Value) {
    let m = method.to_string();
    unsafe {
        let h = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, json| {
            if cfg!(debug_assertions) && m != "Runtime.evaluate" {
                eprintln!("[cdp] {m} -> {:?} {}", hr.err().map(|e| e.message().to_string()), json.chars().take(200).collect::<String>());
            }
            Ok(())
        }));
        if let Err(e) = core.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params.to_string()), &h) {
            if cfg!(debug_assertions) {
                eprintln!("[cdp] {method} call failed: {}", e.message());
            }
        }
    }
}

#[cfg(windows)]
/// Install the login-form watcher in a tab.
pub fn attach(wv: &WebView, tab: u64, proxy: &Proxy) {
    let core = wv.webview();
    unsafe {
        if let Ok(recv) = core.GetDevToolsProtocolEventReceiver(&HSTRING::from("Runtime.bindingCalled")) {
            let p = proxy.clone();
            let mut tok = 0i64;
            let _ = recv.add_DevToolsProtocolEventReceived(
                &DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                    let Some(a) = args else { return Ok(()) };
                    let json = pwstr_get(|x| a.ParameterObjectAsJson(x));
                    if cfg!(debug_assertions) {
                        eprintln!("[pw] event {}", json.chars().take(120).collect::<String>());
                    }
                    let Ok(v) = serde_json::from_str::<Value>(&json) else { return Ok(()) };
                    let payload = v.get("payload").and_then(Value::as_str).unwrap_or("").to_string();
                    match v.get("name").and_then(Value::as_str) {
                        Some("__brrrPw") => {
                            let ctx = v.get("executionContextId").and_then(Value::as_u64).unwrap_or(0);
                            run(&p, move |app| app.on_pw_msg(tab, ctx, &payload));
                        }
                        Some("__rubInput") => run(&p, move |app| crate::hooks::content_input(app, tab, &payload)),
                        _ => {}
                    }
                    Ok(())
                })),
                &mut tok,
            );
            RECEIVERS.with(|m| m.borrow_mut().insert(tab, recv));
        }
    }
    // WebView2 forwards protocol events only for enabled domains.
    cdp_fire(&core, "Runtime.enable", &json!({}));
    inject(&core, tab);
}

#[cfg(windows)]
thread_local! {
    static RECEIVERS: std::cell::RefCell<std::collections::HashMap<u64, webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DevToolsProtocolEventReceiver>> = std::cell::RefCell::new(std::collections::HashMap::new());
    static SCRIPT_IDS: std::cell::RefCell<std::collections::HashMap<u64, String>> = std::cell::RefCell::new(std::collections::HashMap::new());
    static LAST_ORIGINS: std::cell::RefCell<std::collections::HashMap<u64, String>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

#[cfg(windows)]
/// (Re)register the isolated-world script. Chromium drops it when a tab moves to
/// another renderer process (cross-site navigation / redirect / target=_blank).
/// Registers the new script BEFORE removing the old one to avoid any commit race.
pub fn inject(core: &ICoreWebView2, tab: u64) {
    let old_id = SCRIPT_IDS.with(|m| m.borrow().get(&tab).cloned());
    cdp_fire(core, "Runtime.addBinding", &json!({ "name": "__brrrPw", "executionContextName": "brrr" }));
    cdp_fire(core, "Runtime.addBinding", &json!({ "name": "__rubInput", "executionContextName": "brrr" }));
    let params = json!({ "source": PW_JS, "worldName": "brrr", "runImmediately": true });
    let core_after = core.clone();
    unsafe {
        let h = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, json| {
            if hr.is_ok() {
                if let Some(id) = serde_json::from_str::<Value>(&json).ok().and_then(|v| v.get("identifier").and_then(Value::as_str).map(String::from)) {
                    SCRIPT_IDS.with(|m| m.borrow_mut().insert(tab, id));
                    if let Some(old) = old_id.as_ref() {
                        cdp_fire(&core_after, "Page.removeScriptToEvaluateOnNewDocument", &json!({ "identifier": old }));
                    }
                }
            }
            Ok(())
        }));
        let _ = core.CallDevToolsProtocolMethod(&HSTRING::from("Page.addScriptToEvaluateOnNewDocument"), &HSTRING::from(params.to_string()), &h);
    }
}

#[cfg(windows)]
pub fn forget(tab: u64) {
    SCRIPT_IDS.with(|m| m.borrow_mut().remove(&tab));
    RECEIVERS.with(|m| m.borrow_mut().remove(&tab));
    LAST_ORIGINS.with(|m| m.borrow_mut().remove(&tab));
}

#[cfg(windows)]
pub fn eval_in_tab(wv: &WebView, expr: &str) {
    let core = wv.webview();
    let expr = expr.to_string();
    cdp_fire(&core, "Runtime.addBinding", &json!({ "name": "__rubInput", "executionContextName": "brrr" }));
    let core2 = core.clone();
    unsafe {
        let h = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, tree_json| {
            if !hr.is_ok() {
                return Ok(());
            }
            let frame_id = serde_json::from_str::<Value>(&tree_json)
                .ok()
                .and_then(|v| v.pointer("/frameTree/frame/id").and_then(Value::as_str).map(String::from));
            let Some(frame_id) = frame_id else { return Ok(()) };
            let core3 = core2.clone();
            let expr2 = expr.clone();
            let params = json!({ "frameId": frame_id, "worldName": "brrr" });
            let h2 = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr2, world_json| {
                if !hr2.is_ok() {
                    return Ok(());
                }
                let ctx_id = serde_json::from_str::<Value>(&world_json)
                    .ok()
                    .and_then(|v| v.get("executionContextId").and_then(Value::as_u64));
                if let Some(ctx_id) = ctx_id {
                    cdp_fire(&core3, "Runtime.evaluate", &json!({ "expression": expr2, "contextId": ctx_id }));
                }
                Ok(())
            }));
            let _ = core2.CallDevToolsProtocolMethod(&HSTRING::from("Page.createIsolatedWorld"), &HSTRING::from(params.to_string()), &h2);
            Ok(())
        }));
        let _ = core.CallDevToolsProtocolMethod(&HSTRING::from("Page.getFrameTree"), &HSTRING::from("{}"), &h);
    }
}

#[cfg(not(windows))]
pub fn eval_in_tab(wv: &WebView, expr: &str) {
    let _ = wv.evaluate_script(expr);
}

#[cfg(windows)]
pub fn start_ad_picker(wv: &WebView, lang: &str) {
    const PICKER_JS: &str = include_str!("../ui/shared/adblock-picker.js");
    let lang_js = serde_json::to_string(lang).unwrap_or_else(|_| "\"ko\"".into());
    let expr = format!("window.__rubPickerLang = {lang_js};\n{PICKER_JS}");
    eval_in_tab(wv, &expr);
}

#[cfg(not(windows))]
pub fn start_ad_picker(_wv: &WebView, _lang: &str) {}

#[cfg(not(windows))]
pub fn forget(_tab: u64) {}

#[cfg(not(windows))]
pub fn hello_available() -> bool {
    false
}

#[cfg(not(windows))]
fn hello_verify(_hwnd: isize, _message: &str) -> Result<bool, String> {
    Ok(true)
}

/// Re-arm early on cross-origin navigation so password autofill works before load finishes.
pub fn inject_tab_for(wv: &WebView, tab: u64, url: &str) {
    #[cfg(windows)]
    {
        let origin = origin_of(url).unwrap_or_default();
        if !origin.is_empty() {
            let same = LAST_ORIGINS.with(|m| m.borrow().get(&tab).is_some_and(|prev| prev == &origin));
            if same {
                return;
            }
            LAST_ORIGINS.with(|m| {
                m.borrow_mut().insert(tab, origin);
            });
        }
        inject(&wv.webview(), tab);
    }
    #[cfg(not(windows))]
    let _ = (wv, tab, url);
}

/// Ensure isolated-world gestures & bindings are active in the final committed renderer process
/// (handles redirects, cross-site process swaps, target=_blank adoption, and BFCache restores).
pub fn ensure_tab_committed(wv: &WebView, tab: u64, url: &str) {
    #[cfg(windows)]
    {
        if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with("file:")) {
            return;
        }
        if let Some(origin) = origin_of(url) {
            LAST_ORIGINS.with(|m| {
                m.borrow_mut().insert(tab, origin);
            });
        }
        inject(&wv.webview(), tab);
    }
    #[cfg(not(windows))]
    let _ = (wv, tab, url);
}

#[cfg(windows)]
/// Ask Windows Hello to confirm the user (blocking; run off the UI thread).
fn hello_verify(hwnd: isize, message: &str) -> Result<bool, String> {
    use windows_future::IAsyncOperation;
    use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability};
    use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    let avail = UserConsentVerifier::CheckAvailabilityAsync().and_then(|op| op.join()).map_err(|e| e.message().to_string())?;
    if avail != UserConsentVerifierAvailability::Available {
        // No Windows Hello configured: nothing to verify against.
        return Ok(true);
    }
    let interop = windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>().map_err(|e| e.message().to_string())?;
    let op: IAsyncOperation<UserConsentVerificationResult> = unsafe {
        interop
            .RequestVerificationForWindowAsync(windows::Win32::Foundation::HWND(hwnd as _), &HSTRING::from(message))
            .map_err(|e| e.message().to_string())?
    };
    let res = op.join().map_err(|e| e.message().to_string())?;
    Ok(res == UserConsentVerificationResult::Verified)
}

#[cfg(windows)]
pub fn hello_available() -> bool {
    use windows::Security::Credentials::UI::{UserConsentVerifier, UserConsentVerifierAvailability};
    std::thread::spawn(|| {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        UserConsentVerifier::CheckAvailabilityAsync()
            .and_then(|op| op.join())
            .map(|a| a == UserConsentVerifierAvailability::Available)
            .unwrap_or(false)
    })
    .join()
    .unwrap_or(false)
}

fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

fn weak(p: &str) -> bool {
    let classes = [p.chars().any(|c| c.is_ascii_lowercase()), p.chars().any(|c| c.is_ascii_uppercase()), p.chars().any(|c| c.is_ascii_digit()), p.chars().any(|c| !c.is_ascii_alphanumeric())]
        .iter()
        .filter(|b| **b)
        .count();
    p.chars().count() < 8 || classes < 2
}

fn parse_csv(s: &str) -> Vec<Vec<String>> {
    let mut rows = vec![];
    let mut row = vec![];
    let mut cur = String::new();
    let mut q = false;
    let mut it = s.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = it.next() {
        if q {
            if c == '"' {
                if it.peek() == Some(&'"') {
                    cur.push('"');
                    it.next();
                } else {
                    q = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            q = true;
        } else if c == ',' {
            row.push(std::mem::take(&mut cur));
        } else if c == '\n' {
            row.push(std::mem::take(&mut cur));
            rows.push(std::mem::take(&mut row));
        } else if c != '\r' {
            cur.push(c);
        }
    }
    if !cur.is_empty() || !row.is_empty() {
        row.push(cur);
        rows.push(row);
    }
    rows
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

// ------------------------------------------------------------------ App integration

impl App {
    fn eval_in(&self, tab: u64, ctx: u64, expr: String) {
        if let Some(wv) = self.tab(tab).and_then(|t| t.wv.as_ref()) {
            #[cfg(windows)]
            cdp_fire(&wv.webview(), "Runtime.evaluate", &json!({ "expression": expr, "contextId": ctx }));
            #[cfg(not(windows))]
            let _ = (wv, ctx, expr);
        }
    }

    pub fn on_pw_msg(&mut self, tab: u64, ctx: u64, payload: &str) {
        if cfg!(debug_assertions) {
            eprintln!("[pw] msg tab={tab} ctx={ctx} {}", payload.chars().take(60).collect::<String>());
        }
        let Ok(v) = serde_json::from_str::<Value>(payload) else { return };
        let origin = v.get("origin").and_then(Value::as_str).unwrap_or("").to_string();
        if !origin.starts_with("http") {
            return;
        }
        match v.get("t").and_then(Value::as_str) {
            Some("query") => {
                let creds: Vec<Cred> = self.store.vault.for_origin(&origin).into_iter().cloned().collect();
                if let Some(t) = self.tab_mut(tab) {
                    t.pw = Some((ctx, origin.clone(), creds.len()));
                }
                self.push_tab(tab);
                if self.store.settings.pw_autofill {
                    if let Some(c) = creds.first() {
                        if let Some(p) = unprotect(&c.pw) {
                            self.eval_in(tab, ctx, format!("window.__brrrPwFill&&__brrrPwFill({},{},false)", js_str(&c.username), js_str(&p)));
                        }
                    }
                }
            }
            Some("user") => {
                // First step of a two-step login: keep the ID for the password step.
                let user = v.get("user").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if !user.is_empty() && user.chars().count() <= 200 {
                    self.pw.step_user.insert(tab, (origin, user, Instant::now()));
                }
            }
            Some("capture") => {
                if !self.store.settings.pw_offer_save || self.store.vault.never.contains(&origin) {
                    return;
                }
                let mut user = v.get("user").and_then(Value::as_str).unwrap_or("").trim().to_string();
                // The password step of a two-step login no longer shows the ID box.
                if let Some((o, u, at)) = self.pw.step_user.get(&tab) {
                    if user.is_empty() && *o == origin && at.elapsed() < Duration::from_secs(STEP_USER_SECS) {
                        user = u.clone();
                    }
                }
                self.pw.step_user.remove(&tab);
                let pass = v.get("pass").and_then(Value::as_str).unwrap_or("").to_string();
                if pass.is_empty() || pass.len() > 512 {
                    return;
                }
                let existing: Vec<Cred> = self.store.vault.for_origin(&origin).into_iter().cloned().collect();
                let mut update_id = None;
                for c in &existing {
                    let same_user = c.username == user || (user.is_empty() && existing.len() == 1);
                    if same_user {
                        if unprotect(&c.pw).as_deref() == Some(pass.as_str()) {
                            if let Some(m) = self.store.vault.get_mut(c.id) {
                                m.used = now_ms();
                                m.times += 1;
                            }
                            self.store.save_vault();
                            return;
                        }
                        update_id = Some(c.id);
                    }
                }
                let user = if user.is_empty() { update_id.and_then(|id| existing.iter().find(|c| c.id == id)).map(|c| c.username.clone()).unwrap_or_default() } else { user };
                self.pw.pending = Some(Pending { tab, ctx, origin, user, pass, update_id, at: Instant::now() });
                self.push_tab(tab);
                if let Some(w) = self.win_of_tab(tab) {
                    if self.win(w).map(|w| w.active == tab).unwrap_or(false) {
                        self.cur = w;
                        self.ui_send_to(w, "pw_prompt", json!({}));
                    }
                }
            }
            _ => {}
        }
    }

    pub fn pw_popup_data(&self, kind: &str) -> Value {
        let a = self.active();
        if kind == "pw_save" {
            if let Some(p) = self.pw.pending.as_ref().filter(|p| p.tab == a || self.tab(p.tab).is_some()) {
                return json!({ "origin": p.origin, "host": util::host_of(&p.origin), "user": p.user, "pass": p.pass, "update": p.update_id.is_some() });
            }
        }
        let (origin, has) = match self.tab(a).and_then(|t| t.pw.clone()) {
            Some((_, o, _)) => (o, true),
            None => (self.tab(a).and_then(|t| origin_of(&t.url)).unwrap_or_default(), false),
        };
        let accounts: Vec<Value> = self.store.vault.for_origin(&origin).iter().map(|c| json!({ "id": c.id, "username": c.username })).collect();
        json!({ "origin": origin, "host": util::host_of(&origin), "accounts": accounts, "canFill": has })
    }

    /// Save (or update) the pending login from the prompt.
    pub fn pw_save_pending(&mut self, user: &str, pass: &str) {
        let Some(p) = self.pw.pending.take() else { return };
        let pass = if pass.is_empty() { p.pass.clone() } else { pass.to_string() };
        match p.update_id {
            Some(id) => {
                if let (Some(enc), Some(c)) = (protect(&pass), self.store.vault.get_mut(id)) {
                    c.pw = enc;
                    c.username = user.to_string();
                    c.updated = now_ms();
                }
            }
            None => {
                self.store.vault.add(&p.origin, user, &pass, "");
            }
        }
        self.store.save_vault();
        if let Some(t) = self.tab_mut(p.tab) {
            if let Some(pw) = t.pw.as_mut() {
                pw.2 = pw.2.max(1);
            }
        }
        self.push_tab(p.tab);
        self.pages_send("passwords_changed", json!({}));
        self.toast("info", json!({ "text": "pw_saved", "name": util::host_of(&p.origin) }));
    }

    pub fn pw_never(&mut self) {
        if let Some(p) = self.pw.pending.take() {
            if !self.store.vault.never.contains(&p.origin) {
                self.store.vault.never.push(p.origin.clone());
            }
            self.store.save_vault();
            self.push_tab(p.tab);
            self.pages_send("passwords_changed", json!({}));
        }
    }

    pub fn pw_dismiss(&mut self) {
        if let Some(p) = self.pw.pending.take() {
            self.push_tab(p.tab);
        }
    }

    /// Fill a saved login into the active tab.
    pub fn pw_fill(&mut self, id: u64) {
        let a = self.active();
        let Some((ctx, origin, _)) = self.tab(a).and_then(|t| t.pw.clone()) else { return };
        let Some(c) = self.store.vault.creds.iter().find(|c| c.id == id && c.origin == origin).cloned() else { return };
        if let Some(p) = unprotect(&c.pw) {
            self.eval_in(a, ctx, format!("window.__brrrPwFill&&__brrrPwFill({},{},true)", js_str(&c.username), js_str(&p)));
            if let Some(m) = self.store.vault.get_mut(id) {
                m.used = now_ms();
                m.times += 1;
            }
            self.store.save_vault();
        }
    }

    // -------------------------------------------------- manager page

    pub fn pw_list(&self) -> Value {
        let plains: Vec<(u64, String)> = self.store.vault.creds.iter().map(|c| (c.id, unprotect(&c.pw).unwrap_or_default())).collect();
        let mut counts = std::collections::HashMap::new();
        for (_, p) in &plains {
            *counts.entry(p.clone()).or_insert(0) += 1;
        }
        let items: Vec<Value> = self
            .store
            .vault
            .creds
            .iter()
            .map(|c| {
                let p = plains.iter().find(|(id, _)| *id == c.id).map(|(_, p)| p.as_str()).unwrap_or("");
                json!({
                    "id": c.id, "origin": c.origin, "host": util::host_of(&c.origin), "username": c.username, "note": c.note,
                    "created": c.created, "updated": c.updated, "used": c.used, "times": c.times,
                    "weak": !p.is_empty() && weak(p), "reused": counts.get(p).copied().unwrap_or(0) > 1, "len": p.chars().count(),
                })
            })
            .collect();
        static HELLO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let hello = *HELLO.get_or_init(hello_available);
        json!({ "items": items, "never": self.store.vault.never, "offer": self.store.settings.pw_offer_save, "autofill": self.store.settings.pw_autofill, "hello": hello })
    }

    /// Run `f` after the user confirmed with Windows Hello (cached for a minute).
    pub fn pw_with_verify(&mut self, reason: &str, f: impl FnOnce(&mut App, bool) + Send + 'static) {
        if self.pw.verified() {
            f(self, true);
            return;
        }
        let hwnd = self.cw().hwnd;
        let p = self.proxy.clone();
        let msg = reason.to_string();
        std::thread::spawn(move || {
            let ok = hello_verify(hwnd, &msg).unwrap_or(false);
            run(&p, move |app| {
                if ok {
                    app.pw.verified_until = Some(Instant::now() + Duration::from_secs(60));
                }
                f(app, ok);
            });
        });
    }

    pub fn pw_dispatch(&mut self, src: Src, cmd: &str, m: &Value, reply: Option<(Src, u64)>) -> Option<Value> {
        let s = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let id = m.get("id").and_then(Value::as_u64).unwrap_or(0);
        let lang = self.store.settings.language.clone();
        let reason = match lang.as_str() {
            "en" => "Confirm it's you to view saved passwords",
            "ja" => "保存したパスワードを表示するには本人確認が必要です",
            _ => "저장된 비밀번호를 보려면 본인 확인이 필요합니다",
        };
        let ok = Some(json!({ "ok": true }));
        match cmd {
            "pw_popup_save" => {
                self.hide_popup();
                self.pw_save_pending(&s("user"), &s("pass"));
                ok
            }
            "pw_popup_never" => {
                self.hide_popup();
                self.pw_never();
                ok
            }
            "pw_popup_dismiss" => {
                self.hide_popup();
                self.pw_dismiss();
                ok
            }
            "pw_popup_fill" => {
                self.hide_popup();
                self.pw_fill(id);
                ok
            }
            "get_passwords" => Some(self.pw_list()),
            "pw_reveal" | "pw_copy" => {
                let field = s("field");
                let is_copy = cmd == "pw_copy";
                if is_copy && field == "user" {
                    if let Some(c) = self.store.vault.creds.iter().find(|c| c.id == id) {
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            let _ = cb.set_text(c.username.clone());
                        }
                    }
                    return ok;
                }
                let Some((src_s, rid)) = reply else { return ok };
                self.pw_with_verify(reason, move |app, verified| {
                    if !verified {
                        app.respond(src_s, rid, json!({ "ok": false, "error": "verify" }));
                        return;
                    }
                    let plain = app.store.vault.creds.iter().find(|c| c.id == id).and_then(|c| unprotect(&c.pw));
                    match plain {
                        Some(p) if is_copy => {
                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                let _ = cb.set_text(p.clone());
                            }
                            app.pw.clip = Some((Instant::now(), p));
                            app.respond(src_s, rid, json!({ "ok": true }));
                        }
                        Some(p) => app.respond(src_s, rid, json!({ "ok": true, "password": p })),
                        None => app.respond(src_s, rid, json!({ "ok": false, "error": "decrypt" })),
                    }
                });
                None
            }
            "pw_add" => {
                let Some(origin) = origin_of(&s("url")).or_else(|| origin_of(&format!("https://{}", s("url")))) else {
                    return Some(json!({ "ok": false, "error": "url" }));
                };
                let r = self.store.vault.add(&origin, &s("username"), &s("password"), &s("note"));
                self.store.save_vault();
                self.pages_send("passwords_changed", json!({}));
                Some(json!({ "ok": r.is_some() }))
            }
            "pw_update" => {
                let pass = s("password");
                let enc = if pass.is_empty() { None } else { protect(&pass) };
                if let Some(c) = self.store.vault.get_mut(id) {
                    if let Some(u) = m.get("username").and_then(Value::as_str) {
                        c.username = u.to_string();
                    }
                    if let Some(n) = m.get("note").and_then(Value::as_str) {
                        c.note = n.to_string();
                    }
                    if let Some(o) = m.get("url").and_then(Value::as_str).and_then(origin_of) {
                        c.origin = o;
                    }
                    if let Some(e) = enc {
                        c.pw = e;
                    }
                    c.updated = now_ms();
                }
                self.store.save_vault();
                self.pages_send("passwords_changed", json!({}));
                ok
            }
            "pw_delete" => {
                self.store.vault.creds.retain(|c| c.id != id);
                self.store.save_vault();
                self.pages_send("passwords_changed", json!({}));
                ok
            }
            "pw_never_remove" => {
                let o = s("origin");
                self.store.vault.never.retain(|x| *x != o);
                self.store.save_vault();
                self.pages_send("passwords_changed", json!({}));
                ok
            }
            "pw_import" => {
                let Some(path) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).pick_file() else { return Some(json!({ "ok": false, "error": "cancel" })) };
                let text = std::fs::read(&path).map(|b| crate::docview::decode_text(&b)).unwrap_or_default();
                let rows = parse_csv(&text);
                let Some(head) = rows.first() else { return Some(json!({ "ok": false, "error": "empty" })) };
                let col = |names: &[&str]| head.iter().position(|h| names.iter().any(|n| h.trim().eq_ignore_ascii_case(n)));
                let (cu, cn, cp, cnote) = (col(&["url", "origin", "login_uri"]), col(&["username", "login_username", "user"]), col(&["password", "login_password"]), col(&["note", "notes"]));
                let (Some(cu), Some(cp)) = (cu, cp) else { return Some(json!({ "ok": false, "error": "format" })) };
                let mut n = 0;
                for r in rows.iter().skip(1) {
                    let get = |i: Option<usize>| i.and_then(|i| r.get(i)).cloned().unwrap_or_default();
                    let (url, user, pass, note) = (get(Some(cu)), get(cn), get(Some(cp)), get(cnote));
                    let Some(origin) = origin_of(&url) else { continue };
                    if pass.is_empty() {
                        continue;
                    }
                    let dup = self.store.vault.creds.iter().any(|c| c.origin == origin && c.username == user && unprotect(&c.pw).as_deref() == Some(pass.as_str()));
                    if !dup && self.store.vault.add(&origin, &user, &pass, &note).is_some() {
                        n += 1;
                    }
                }
                self.store.save_vault();
                self.pages_send("passwords_changed", json!({}));
                Some(json!({ "ok": true, "count": n }))
            }
            "pw_export" => {
                let Some((src_s, rid)) = reply else { return ok };
                self.pw_with_verify(reason, move |app, verified| {
                    if !verified {
                        app.respond(src_s, rid, json!({ "ok": false, "error": "verify" }));
                        return;
                    }
                    let Some(path) = rfd::FileDialog::new().set_file_name("RUB 비밀번호.csv").add_filter("CSV", &["csv"]).save_file() else {
                        app.respond(src_s, rid, json!({ "ok": false, "error": "cancel" }));
                        return;
                    };
                    let mut out = String::from("name,url,username,password,note\n");
                    for c in &app.store.vault.creds {
                        let p = unprotect(&c.pw).unwrap_or_default();
                        out.push_str(&format!("{},{},{},{},{}\n", csv_field(&util::host_of(&c.origin)), csv_field(&c.origin), csv_field(&c.username), csv_field(&p), csv_field(&c.note)));
                    }
                    let okw = std::fs::write(&path, format!("\u{feff}{out}")).is_ok();
                    app.respond(src_s, rid, json!({ "ok": okw }));
                });
                None
            }
            _ => {
                let _ = src;
                None
            }
        }
    }
}
