//! Browser extensions: Chrome Web Store (CRX), Firefox Add-ons (XPI, converted), local files.
//! Extensions run in WebView2's extension host; this module installs and manages them.
//! (WebKitGTK has no extension host, so on Linux only Chrome Web Store themes work.)
#![cfg_attr(not(windows), allow(dead_code))]

use std::io::Read;
use std::path::{Path, PathBuf};

use base64::Engine;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
#[cfg(windows)]
use {
    crate::hooks::pwstr_get,
    webview2_com::Microsoft::Web::WebView2::Win32::*,
    webview2_com::{
        BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler, ProfileAddBrowserExtensionCompletedHandler,
        ProfileGetBrowserExtensionsCompletedHandler,
    },
    windows::core::{HSTRING, Interface},
    wry::WebViewExtWindows,
};
use wry::WebView;

use crate::app::App;
use crate::hooks::{Src, run};
use crate::store::ExtInfo;
use crate::util;

#[derive(Clone, Serialize, Default)]
pub struct ExtState {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

#[cfg(windows)]
pub const STORE_BRIDGE_JS: &str = include_str!("../ui/shared/store-bridge.js");

/// Keep extension popouts in the runtime that owns their chrome.windows window ID.
#[cfg(windows)]
pub fn native_extension_popout(target: &str, has_window_bounds: bool) -> bool {
    if !target.starts_with("chrome-extension://") {
        return false;
    }
    let Ok(url) = url::Url::parse(target) else { return false };
    let Some(id) = url.host_str() else { return false };
    if id.len() != 32 || !id.bytes().all(|b| matches!(b, b'a'..=b'p')) {
        return false;
    }
    // Some WebView2 extension requests omit the window features. Bitwarden also
    // identifies its independent windows in the URL, before the route fragment.
    has_window_bounds || url.query_pairs().any(|(key, value)| key == "uilocation" && value == "popout")
}

pub fn store_kind(url: &str) -> &'static str {
    if (url.contains("chromewebstore.google.com/detail/") || url.contains("chrome.google.com/webstore/detail/")) && chrome_id_from(url).is_some() {
        "chrome"
    } else if url.contains("addons.mozilla.org/") && url.contains("/addon/") {
        "firefox"
    } else {
        ""
    }
}

pub fn chrome_id_from(s: &str) -> Option<String> {
    let decoded = percent_encoding::percent_decode_str(s).decode_utf8_lossy();
    decoded
        .split(['/', '\\', '?', '#', '&', '=', '_', '.', '-'])
        .find_map(|p| {
            if p.len() == 32 && p.bytes().all(|b| matches!(b.to_ascii_lowercase(), b'a'..=b'p')) {
                Some(p.to_ascii_lowercase())
            } else {
                None
            }
        })
}

pub fn amo_slug_from(s: &str) -> Option<String> {
    let s = s.trim();
    if s.contains("://") {
        let mut it = s.split('/').skip_while(|p| *p != "addon");
        it.next()?;
        return it.next().filter(|x| !x.is_empty()).map(|x| x.to_string());
    }
    (!s.is_empty() && !s.contains(' ')).then(|| s.to_string())
}

fn ext_root() -> PathBuf {
    let d = util::data_dir().join("extensions");
    let _ = std::fs::create_dir_all(&d);
    d
}

#[cfg(windows)]
fn profile7(wv: &WebView) -> Option<ICoreWebView2Profile7> {
    unsafe { wv.webview().cast::<ICoreWebView2_13>().ok()?.Profile().ok()?.cast::<ICoreWebView2Profile7>().ok() }
}

// ------------------------------------------------------------------ package handling

fn read_varint(b: &[u8], pos: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    let mut shift = 0;
    while *pos < b.len() {
        let c = b[*pos];
        *pos += 1;
        v |= ((c & 0x7f) as u64) << shift;
        if c & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
    None
}

/// Iterate (field, wiretype, payload) for length-delimited fields of a protobuf message.
fn proto_fields(b: &[u8]) -> Vec<(u64, Vec<u8>)> {
    let mut out = vec![];
    let mut pos = 0;
    while pos < b.len() {
        let Some(tag) = read_varint(b, &mut pos) else { break };
        let (field, wt) = (tag >> 3, tag & 7);
        match wt {
            0 => {
                if read_varint(b, &mut pos).is_none() {
                    break;
                }
            }
            1 => pos += 8,
            5 => pos += 4,
            2 => {
                let Some(len) = read_varint(b, &mut pos) else { break };
                let end = pos + len as usize;
                if end > b.len() {
                    break;
                }
                out.push((field, b[pos..end].to_vec()));
                pos = end;
            }
            _ => break,
        }
    }
    out
}

fn id_from_bytes(h: &[u8]) -> String {
    h.iter().take(16).flat_map(|b| [(b'a' + (b >> 4)) as char, (b'a' + (b & 0xf)) as char]).collect()
}

fn id_from_key(pk: &[u8]) -> String {
    id_from_bytes(&Sha256::digest(pk))
}

/// Returns (public key, zip bytes, extension id)
fn parse_crx(b: &[u8]) -> Result<(Vec<u8>, &[u8], Option<String>), String> {
    if b.starts_with(b"PK") {
        return Ok((vec![], b, None));
    }
    if b.len() < 16 || &b[0..4] != b"Cr24" {
        return Err("CRX 형식이 아닙니다".into());
    }
    let ver = u32::from_le_bytes(b[4..8].try_into().unwrap());
    if ver == 2 {
        let pk_len = u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
        let sig_len = u32::from_le_bytes(b[12..16].try_into().unwrap()) as usize;
        let pk = b.get(16..16 + pk_len).ok_or("CRX2 손상")?.to_vec();
        let zip = b.get(16 + pk_len + sig_len..).ok_or("CRX2 손상")?;
        let id = id_from_key(&pk);
        return Ok((pk, zip, Some(id)));
    }
    if ver != 3 {
        return Err(format!("지원하지 않는 CRX 버전 {ver}"));
    }
    let hlen = u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
    let header = b.get(12..12 + hlen).ok_or("CRX3 손상")?;
    let zip = b.get(12 + hlen..).ok_or("CRX3 손상")?;
    let fields = proto_fields(header);
    let mut keys = vec![];
    let mut crx_id = None;
    for (f, payload) in &fields {
        match f {
            2 | 3 => {
                for (pf, pv) in proto_fields(payload) {
                    if pf == 1 {
                        keys.push(pv);
                    }
                }
            }
            10000 => {
                for (sf, sv) in proto_fields(payload) {
                    if sf == 1 && sv.len() == 16 {
                        crx_id = Some(id_from_bytes(&sv));
                    }
                }
            }
            _ => {}
        }
    }
    let key = match &crx_id {
        Some(id) => keys.iter().find(|k| &id_from_key(k) == id).cloned(),
        None => keys.first().cloned(),
    }
    .unwrap_or_default();
    Ok((key, zip, crx_id))
}

fn extract_zip(bytes: &[u8], dest: &Path) -> Result<(), String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("압축 해제 실패: {e}"))?;
    if dest.exists() {
        let _ = std::fs::remove_dir_all(dest);
    }
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = f.enclosed_name() else { continue };
        let out = dest.join(rel);
        if f.is_dir() {
            let _ = std::fs::create_dir_all(&out);
            continue;
        }
        if let Some(p) = out.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        std::fs::write(&out, buf).map_err(|e| e.to_string())?;
    }
    // Some archives wrap everything in one folder.
    if !dest.join("manifest.json").is_file() {
        if let Ok(rd) = std::fs::read_dir(dest) {
            let dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.join("manifest.json").is_file()).collect();
            if dirs.len() == 1 {
                let inner = dirs[0].clone();
                let tmp = dest.with_extension("tmp_inner");
                let _ = std::fs::rename(&inner, &tmp);
                let _ = std::fs::remove_dir_all(dest);
                let _ = std::fs::rename(&tmp, dest);
            }
        }
    }
    if !dest.join("manifest.json").is_file() {
        return Err("manifest.json이 없습니다".into());
    }
    Ok(())
}

fn read_manifest(dir: &Path) -> Result<Value, String> {
    let s = std::fs::read_to_string(dir.join("manifest.json")).map_err(|e| e.to_string())?;
    serde_json::from_str(&util::strip_json_comments(&s)).map_err(|e| format!("manifest.json 오류: {e}"))
}

fn write_manifest(dir: &Path, m: &Value) -> Result<(), String> {
    let s = serde_json::to_string_pretty(m).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("manifest.json"), s).map_err(|e| e.to_string())
}

fn resolve_msg(dir: &Path, m: &Value, s: &str, lang: &str) -> String {
    let Some(key) = s.strip_prefix("__MSG_").and_then(|r| r.strip_suffix("__")) else { return s.to_string() };
    let def = m.get("default_locale").and_then(Value::as_str).unwrap_or("en");
    for loc in [lang, &lang.replace('-', "_"), def, "en", "en_US"] {
        let p = dir.join("_locales").join(loc).join("messages.json");
        if let Ok(t) = std::fs::read_to_string(&p) {
            if let Ok(v) = serde_json::from_str::<Value>(&util::strip_json_comments(&t)) {
                if let Some(obj) = v.as_object() {
                    if let Some((_, e)) = obj.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
                        if let Some(msg) = e.get("message").and_then(Value::as_str) {
                            return msg.to_string();
                        }
                    }
                }
            }
        }
    }
    s.to_string()
}

fn pick_icon(m: &Value) -> String {
    let from_obj = |v: &Value| -> Option<String> {
        if let Some(s) = v.as_str() {
            return Some(s.to_string());
        }
        let o = v.as_object()?;
        let mut best: Option<(u32, String)> = None;
        for (k, p) in o {
            let size: u32 = k.parse().unwrap_or(0);
            let p = p.as_str()?.to_string();
            let score = if size >= 32 && size <= 128 { 1000 - size } else { size };
            if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                best = Some((score, p));
            }
        }
        best.map(|b| b.1)
    };
    m.get("icons")
        .and_then(from_obj)
        .or_else(|| m.get("action").and_then(|a| a.get("default_icon")).and_then(from_obj))
        .or_else(|| m.get("browser_action").and_then(|a| a.get("default_icon")).and_then(from_obj))
        .unwrap_or_default()
        .trim_start_matches('/')
        .to_string()
}

fn meta_from(dir: &Path, m: &Value, lang: &str) -> ExtInfo {
    let s = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let popup = ["action", "browser_action", "page_action"]
        .iter()
        .find_map(|k| m.get(*k).and_then(|a| a.get("default_popup")).and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    let options = m
        .get("options_ui")
        .and_then(|o| o.get("page"))
        .and_then(Value::as_str)
        .or_else(|| m.get("options_page").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    ExtInfo {
        name: resolve_msg(dir, m, &s("name"), lang),
        version: s("version"),
        description: resolve_msg(dir, m, &s("description"), lang),
        dir: dir.file_name().map(|d| d.to_string_lossy().to_string()).unwrap_or_default(),
        popup,
        options,
        newtab: Some(manifest_newtab(m).to_owned()),
        icon: pick_icon(m),
        enabled: true,
        installed: util::now_ms(),
        window_helper: WINDOWS_JS_VERSION,
        ..Default::default()
    }
}

fn manifest_newtab(m: &Value) -> &str {
    m.pointer("/chrome_url_overrides/newtab").and_then(Value::as_str).unwrap_or("")
}

#[cfg(windows)]
fn newtab_page(dir: &Path, id: &str, raw: &str) -> Option<String> {
    if id.len() != 32 || !id.bytes().all(|b| matches!(b, b'a'..=b'p')) || raw.trim() != raw || raw.chars().any(char::is_control) {
        return None;
    }
    let path = raw.split(['?', '#']).next()?;
    let path = path.strip_prefix('/').unwrap_or(path);
    let mut file = dir.to_path_buf();
    for component in path.split('/') {
        let decoded = percent_encoding::percent_decode_str(component).decode_utf8().ok()?;
        if matches!(decoded.as_ref(), "" | "." | "..") || decoded.contains(['/', '\\', ':']) || decoded.chars().any(char::is_control) {
            return None;
        }
        file.push(decoded.as_ref());
    }
    let file = file.canonicalize().ok()?;
    if !file.starts_with(dir) || !file.is_file() {
        return None;
    }
    let ext = file.extension()?.to_str()?;
    if !["html", "htm", "xhtml"].iter().any(|e| ext.eq_ignore_ascii_case(e)) {
        return None;
    }
    let url = url::Url::parse(&format!("chrome-extension://{id}/")).ok()?.join(raw).ok()?;
    (url.scheme() == "chrome-extension" && url.host_str() == Some(id)).then(|| url.into())
}

#[cfg(windows)]
pub fn profile_newtab(root: &Path, items: &mut [ExtInfo], states: &[ExtState]) -> Option<String> {
    // Registry order breaks ties for installs completed in the same millisecond.
    let mut candidates: Vec<_> = items.iter_mut().rev().filter(|e| {
        states.iter().find(|s| s.id == e.id).map_or(e.enabled, |s| s.enabled)
            && e.newtab.as_deref() != Some("")
            && Path::new(&e.dir).file_name() == Some(e.dir.as_ref())
    }).collect();
    if candidates.is_empty() { return None; }
    candidates.sort_by_key(|e| std::cmp::Reverse(e.installed));
    let root = root.canonicalize().ok()?;
    candidates.into_iter().find_map(|e| {
        let dir = root.join(&e.dir);
        if dir.canonicalize().ok()? != dir { return None; }
        if e.newtab.is_none() {
            if !dir.join("manifest.json").canonicalize().ok()?.starts_with(&dir) { return None; }
            e.newtab = Some(manifest_newtab(&read_manifest(&dir).ok()?).to_owned());
        }
        newtab_page(&dir, &e.id, e.newtab.as_deref()?)
    })
}

fn is_firefox(m: &Value) -> bool {
    m.get("browser_specific_settings").is_some()
        || m.get("applications").is_some()
        || (m.get("manifest_version").and_then(Value::as_u64) == Some(3) && m.pointer("/background/scripts").is_some())
}

const POLYFILL: &str = r#"(function(){try{var g=typeof globalThis!=='undefined'?globalThis:self;if(typeof g.browser==='undefined'||!g.browser||!g.browser.runtime){g.browser=g.chrome;}if(g.chrome&&g.chrome.action){if(!g.chrome.browserAction)g.chrome.browserAction=g.chrome.action;if(!g.chrome.pageAction)g.chrome.pageAction=g.chrome.action;}}catch(e){}})();
"#;

/// Convert a Firefox WebExtension so Chromium's extension system can load it.
fn convert_firefox(dir: &Path, m: &mut Value) -> Result<(), String> {
    std::fs::write(dir.join("brrr_polyfill.js"), POLYFILL).map_err(|e| e.to_string())?;
    let o = m.as_object_mut().ok_or("manifest 형식 오류")?;
    o.remove("browser_specific_settings");
    o.remove("applications");
    o.remove("developer");
    let mv = o.get("manifest_version").and_then(Value::as_u64).unwrap_or(2);
    if mv == 2 {
        o.insert("manifest_version".into(), json!(3));
        // browser_action / page_action -> action
        let act = o.remove("browser_action").or_else(|| o.remove("page_action"));
        if let Some(a) = act {
            o.insert("action".into(), a);
        }
        o.remove("page_action");
        // permissions split
        if let Some(Value::Array(perms)) = o.remove("permissions") {
            let (hosts, api): (Vec<Value>, Vec<Value>) = perms
                .into_iter()
                .partition(|p| p.as_str().map(|s| s.contains("://") || s == "<all_urls>").unwrap_or(false));
            let api: Vec<Value> = api
                .into_iter()
                .filter(|p| !matches!(p.as_str(), Some("webRequestBlocking") | Some("menus") | Some("theme") | Some("browserSettings") | Some("geckoProfiler")))
                .collect();
            let mut api = api;
            if !api.iter().any(|p| p == "scripting") {
                api.push(json!("scripting"));
            }
            o.insert("permissions".into(), Value::Array(api));
            if !hosts.is_empty() {
                o.insert("host_permissions".into(), Value::Array(hosts));
            }
        }
        if let Some(Value::Array(war)) = o.remove("web_accessible_resources") {
            if war.iter().all(|v| v.is_string()) && !war.is_empty() {
                o.insert("web_accessible_resources".into(), json!([{ "resources": war, "matches": ["<all_urls>"] }]));
            } else if !war.is_empty() {
                o.insert("web_accessible_resources".into(), Value::Array(war));
            }
        }
        if let Some(csp) = o.remove("content_security_policy") {
            if csp.is_string() {
                // MV3 forbids remote code / unsafe-eval; use the default policy.
            } else {
                o.insert("content_security_policy".into(), csp);
            }
        }
    }
    // background scripts -> service worker wrapper
    if let Some(bg) = o.get("background").cloned() {
        let mut scripts: Vec<String> = bg
            .get("scripts")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect())
            .unwrap_or_default();
        if let Some(page) = bg.get("page").and_then(Value::as_str) {
            if let Ok(html) = std::fs::read_to_string(dir.join(page)) {
                let base = Path::new(page).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
                for part in html.split("<script").skip(1) {
                    if let Some(src) = part.split("src=").nth(1) {
                        let q = src.chars().next().unwrap_or('"');
                        let v: String = src.trim_start_matches(['"', '\'']).chars().take_while(|c| *c != q && *c != '>' && *c != ' ').collect();
                        if !v.is_empty() && !v.starts_with("http") {
                            let p = if v.starts_with('/') || base.is_empty() { v.trim_start_matches('/').to_string() } else { format!("{base}/{v}") };
                            scripts.push(p);
                        }
                    }
                }
            }
        }
        if !scripts.is_empty() {
            let mut js = String::from("try{importScripts('/brrr_polyfill.js');}catch(e){}\n");
            for s in &scripts {
                js.push_str(&format!("try{{importScripts('/{}');}}catch(e){{console.error('RUB: background script failed', '{}', e);}}\n", s.trim_start_matches('/'), s));
            }
            std::fs::write(dir.join("brrr_background.js"), js).map_err(|e| e.to_string())?;
            o.insert("background".into(), json!({ "service_worker": "brrr_background.js" }));
        } else if bg.get("service_worker").is_none() {
            o.remove("background");
        }
    }
    // content scripts get the browser.* alias first
    if let Some(Value::Array(cs)) = o.get_mut("content_scripts") {
        for c in cs.iter_mut() {
            if let Some(Value::Array(js)) = c.get_mut("js") {
                js.insert(0, json!("brrr_polyfill.js"));
            }
        }
    }
    // extension pages get it via a script tag
    inject_polyfill_tags(dir, dir);
    Ok(())
}

fn inject_polyfill_tags(root: &Path, dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().map(|n| n != "_locales" && n != "node_modules").unwrap_or(true) {
                inject_polyfill_tags(root, &p);
            }
        } else if p.extension().map(|x| x == "html" || x == "htm").unwrap_or(false) {
            if let Ok(s) = std::fs::read_to_string(&p) {
                if s.contains("brrr_polyfill.js") {
                    continue;
                }
                let tag = "<script src=\"/brrr_polyfill.js\"></script>";
                let out = if let Some(i) = s.to_ascii_lowercase().find("<head>") {
                    format!("{}{}{}", &s[..i + 6], tag, &s[i + 6..])
                } else {
                    format!("{tag}{s}")
                };
                let _ = std::fs::write(&p, out);
            }
        }
    }
    let _ = root;
}

const WINDOWS_JS: &str = include_str!("extension_windows.js");
/// Raise this when `extension_windows.js` changes, to update installed extensions.
const WINDOWS_JS_VERSION: u32 = 1;

/// Bundlers may put the call in any script the worker loads, so look at all of them.
fn opens_windows(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    entries.flatten().any(|e| {
        let path = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => opens_windows(&path),
            Ok(t) if t.is_file() && path.extension().is_some_and(|x| x == "js" || x == "mjs") => {
                std::fs::read(&path).is_ok_and(|js| memmem(&js, b"windows.create"))
            }
            _ => false,
        }
    })
}

fn memmem(data: &[u8], needle: &[u8]) -> bool {
    data.windows(needle.len()).any(|w| w == needle)
}

/// Load `extension_windows.js` before a background worker that opens windows.
/// Returns whether the manifest changed.
fn wrap_window_worker(dir: &Path, m: &mut Value) -> Result<bool, String> {
    let Some(worker) = m.pointer("/background/service_worker").and_then(Value::as_str).map(|s| s.trim_start_matches('/').to_owned()) else {
        return Ok(false);
    };
    let path = Path::new(&worker);
    if path.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        return Ok(false);
    }
    let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else { return Ok(false) };
    if name == "rub_worker.js" {
        // Keep the helper current for extensions installed by an earlier RUB.
        std::fs::write(dir.join(folder).join("rub_windows.js"), WINDOWS_JS).map_err(|e| e.to_string())?;
        return Ok(false);
    }
    if !dir.join(path).is_file() || !opens_windows(dir) {
        return Ok(false);
    }
    let original = json!(format!("./{name}"));
    let wrapper = if m.pointer("/background/type").and_then(Value::as_str) == Some("module") {
        format!("import \"./rub_windows.js\";\nimport {original};\n")
    } else {
        format!("importScripts(\"./rub_windows.js\", {original});\n")
    };
    let folder_abs = dir.join(folder);
    std::fs::write(folder_abs.join("rub_windows.js"), WINDOWS_JS).map_err(|e| e.to_string())?;
    std::fs::write(folder_abs.join("rub_worker.js"), wrapper).map_err(|e| e.to_string())?;
    m["background"]["service_worker"] = json!(worker[..worker.len() - name.len()].to_owned() + "rub_worker.js");
    Ok(true)
}

/// Prepare an unpacked extension folder from raw package bytes.
fn install_package(bytes: &[u8], hint_id: Option<&str>, source: &str, lang: &str) -> Result<(PathBuf, ExtInfo), String> {
    let (key, zip, crx_id) = parse_crx(bytes)?;
    let id = crx_id.clone().or_else(|| hint_id.map(String::from));
    let dir_name = match (&id, source) {
        (Some(i), _) => i.clone(),
        (None, s) => format!("{s}-{}", util::now_ms()),
    };
    let dir = ext_root().join(&dir_name);
    extract_zip(zip, &dir)?;
    let mut m = read_manifest(&dir)?;
    let mut converted = false;
    let mut src = source.to_string();
    if is_firefox(&m) {
        convert_firefox(&dir, &mut m)?;
        converted = true;
        src = "firefox".into();
    }
    if !key.is_empty() && m.get("key").is_none() {
        m["key"] = json!(base64::engine::general_purpose::STANDARD.encode(&key));
    }
    // Chromium refuses unknown update URLs pointing elsewhere; drop them.
    if let Some(o) = m.as_object_mut() {
        o.remove("update_url");
    }
    wrap_window_worker(&dir, &mut m)?;
    write_manifest(&dir, &m)?;
    let mut info = meta_from(&dir, &m, lang);
    info.source = src;
    info.store_id = if source == "chrome" { id.unwrap_or_default() } else { hint_id.unwrap_or("").to_string() };
    info.converted = converted;
    Ok((dir, info))
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let p = e.path();
        let t = dst.join(e.file_name());
        if p.is_dir() {
            if e.file_name() != ".git" && e.file_name() != "node_modules" {
                copy_dir(&p, &t)?;
            }
        } else {
            std::fs::copy(&p, &t)?;
        }
    }
    Ok(())
}

fn ext_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(std::time::Duration::from_secs(20)))
        .timeout_recv_response(Some(std::time::Duration::from_secs(60)))
        .timeout_recv_body(Some(std::time::Duration::from_secs(180)))
        .user_agent(util::user_agent())
        .build()
        .into()
}

fn fetch_bytes(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
    let mut r = agent.get(url).call().map_err(|e| format!("다운로드 실패: {e}"))?;
    r.body_mut()
        .with_config()
        .limit(200 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("다운로드 실패: {e}"))
}

fn prepare(source: &str, value: &str, lang: &str) -> Result<(PathBuf, ExtInfo), String> {
    let agent = ext_agent();
    match source {
        "chrome" => {
            let id = chrome_id_from(value).ok_or("크롬 웹스토어 주소나 확장앱 ID(32자)를 입력하세요")?;
            let urls = [
                format!(
                    "https://clients2.google.com/service/update2/crx?response=redirect&os=win&arch=x64&prod=chromecrx&prodchannel=stable&prodversion=135.0.0.0&acceptformat=crx2,crx3&x=id%3D{id}%26installsource%3Dondemand%26uc"
                ),
                format!(
                    "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=158.0&acceptformat=crx2,crx3&x=id%3D{id}%26uc"
                ),
            ];
            let mut last_err = String::from("웹스토어에서 확장앱을 받지 못했습니다");
            for url in &urls {
                match fetch_bytes(&agent, url) {
                    Ok(b) if b.len() >= 100 && (b.starts_with(b"Cr24") || b.starts_with(b"PK")) => {
                        return install_package(&b, Some(&id), "chrome", lang);
                    }
                    Ok(b) => {
                        last_err = format!("웹스토어에서 확장앱을 받지 못했습니다 ({} bytes)", b.len());
                    }
                    Err(e) => {
                        last_err = e;
                    }
                }
            }
            Err(last_err)
        }
        "url" => {
            let b = fetch_bytes(&agent, value)?;
            if b.len() < 100 {
                return Err("확장앱 파일을 받지 못했습니다".into());
            }
            let hint = chrome_id_from(value);
            install_package(&b, hint.as_deref(), if hint.is_some() { "chrome" } else { "local" }, lang)
        }
        "firefox" => {
            let slug = amo_slug_from(value).ok_or("Firefox 부가기능 주소를 입력하세요")?;
            let api = format!("https://addons.mozilla.org/api/v5/addons/addon/{}/", util::url_encode(&slug));
            let mut r = agent.get(&api).call().map_err(|e| format!("부가기능 정보 실패: {e}"))?;
            let v: Value = serde_json::from_slice(&r.body_mut().with_config().limit(8 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            let file = v.pointer("/current_version/file/url").and_then(Value::as_str).ok_or("다운로드 주소 없음")?.to_string();
            let b = fetch_bytes(&agent, &file)?;
            let safe: String = slug.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(60).collect();
            let (dir, mut info) = install_package(&b, Some(&format!("ff-{safe}")), "firefox", lang)?;
            info.source = "firefox".into();
            info.store_id = slug;
            Ok((dir, info))
        }
        "file" => {
            let b = std::fs::read(value).map_err(|e| e.to_string())?;
            install_package(&b, None, "local", lang)
        }
        "folder" => {
            let src = PathBuf::from(value);
            if !src.join("manifest.json").is_file() {
                return Err("선택한 폴더에 manifest.json이 없습니다".into());
            }
            let dir = ext_root().join(format!("local-{}", util::now_ms()));
            copy_dir(&src, &dir).map_err(|e| e.to_string())?;
            let mut m = read_manifest(&dir)?;
            let mut converted = false;
            if is_firefox(&m) {
                convert_firefox(&dir, &mut m)?;
                converted = true;
            }
            if wrap_window_worker(&dir, &mut m)? || converted {
                write_manifest(&dir, &m)?;
            }
            let mut info = meta_from(&dir, &m, lang);
            info.source = if converted { "firefox".into() } else { "local".into() };
            info.converted = converted;
            Ok((dir, info))
        }
        _ => Err("unknown source".into()),
    }
}

// ------------------------------------------------------------------ App integration

impl App {
    fn ext_host(&self) -> Option<&WebView> {
        // Extensions live in the regular profile, never in InPrivate tabs.
        let ok = |w: &&crate::app::Win| w.kind != crate::hooks::WinKind::Incognito;
        let cur = Some(self.cw()).filter(ok).and_then(|w| w.tabs.iter().find(|t| t.id == w.active)).and_then(|t| t.wv.as_ref());
        cur.or_else(|| self.wins.iter().filter(ok).flat_map(|w| w.tabs.iter()).find_map(|t| t.wv.as_ref()))
    }

    pub fn ext_list_json(&self) -> Value {
        let items: Vec<Value> = self
            .store
            .exts
            .items
            .iter()
            .map(|e| {
                let st = self.ext_cache.iter().find(|s| s.id == e.id);
                let mut v = serde_json::to_value(e).unwrap_or_default();
                v["enabled"] = json!(st.map(|s| s.enabled).unwrap_or(e.enabled));
                v["installed_ok"] = json!(st.is_some());
                v["pinned"] = json!(self.store.settings.pinned_extensions.contains(&e.id));
                v
            })
            .collect();
        json!(items)
    }

    pub fn pinned_ext_json(&self) -> Value {
        let v: Vec<Value> = self
            .store
            .settings
            .pinned_extensions
            .iter()
            .filter_map(|id| self.store.exts.items.iter().find(|e| &e.id == id))
            .filter(|e| self.ext_cache.iter().find(|s| s.id == e.id).map(|s| s.enabled).unwrap_or(e.enabled))
            .map(|e| json!({ "id": e.id, "name": e.name, "icon": e.icon, "dir": e.dir }))
            .collect();
        json!(v)
    }

    pub fn push_extensions(&mut self) {
        let list = self.ext_list_json();
        self.pages_send("extensions", list);
        let p = self.pinned_ext_json();
        self.ui_send("pinned_ext", p);
    }

    #[cfg(windows)]
    /// Query WebView2 for installed extensions and re-add any that went missing.
    pub fn refresh_extensions(&mut self, reply: Option<(Src, u64)>) {
        let Some(p7) = self.ext_host().and_then(profile7) else {
            if let Some((s, r)) = reply {
                let l = self.ext_list_json();
                self.respond(s, r, l);
            }
            return;
        };
        let proxy = self.proxy.clone();
        let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |hr, list| {
            let mut states = vec![];
            if hr.is_ok() {
                if let Some(list) = list {
                    unsafe {
                        let mut n = 0u32;
                        let _ = list.Count(&mut n);
                        for i in 0..n {
                            if let Ok(e) = list.GetValueAtIndex(i) {
                                let mut en = windows::core::BOOL::default();
                                let _ = e.IsEnabled(&mut en);
                                states.push(ExtState { id: pwstr_get(|p| e.Id(p)), name: pwstr_get(|p| e.Name(p)), enabled: en.as_bool() });
                            }
                        }
                    }
                }
            }
            run(&proxy, move |app| app.on_ext_list(states, reply));
            Ok(())
        }));
        unsafe {
            let _ = p7.GetBrowserExtensions(&handler);
        }
    }

    #[cfg(windows)]
    fn on_ext_list(&mut self, states: Vec<ExtState>, reply: Option<(Src, u64)>) {
        self.ext_cache = states.clone();
        // Drop entries RUB did not install (WebView2 ships hidden component extensions).
        let before = self.store.exts.items.len();
        self.store.exts.items.retain(|e| !e.dir.is_empty());
        let changed = before != self.store.exts.items.len();
        // Registry entries whose extension disappeared: re-add from their folder.
        let missing: Vec<ExtInfo> = self
            .store
            .exts
            .items
            .iter()
            .filter(|e| !states.iter().any(|s| s.id == e.id) && !e.dir.is_empty() && ext_root().join(&e.dir).join("manifest.json").is_file())
            .cloned()
            .collect();
        let handled = self.update_window_helpers(&states);
        for m in missing.into_iter().filter(|m| !handled.contains(&m.id)) {
            let dir = ext_root().join(&m.dir);
            self.ext_add_dir(dir, m, None, true);
        }
        if changed {
            self.store.save_exts();
        }
        if let Some((s, r)) = reply {
            let l = self.ext_list_json();
            self.respond(s, r, l);
        }
        self.push_extensions();
    }

    #[cfg(windows)]
    pub fn sync_store_tab(&self, tab_id: u64) {
        let Some(t) = self.tab(tab_id) else { return };
        let installed = match store_kind(&t.url) {
            "chrome" => chrome_id_from(&t.url).is_some_and(|id| self.store.exts.items.iter().any(|e| e.store_id == id || e.id == id)),
            "firefox" => amo_slug_from(&t.url).is_some_and(|slug| self.store.exts.items.iter().any(|e| e.source == "firefox" && e.store_id.eq_ignore_ascii_case(&slug))),
            _ => false,
        };
        if installed {
            if let Some(wv) = &t.wv {
                let _ = wv.evaluate_script("window.__rubStoreState&&window.__rubStoreState(\"installed\")");
            }
        }
    }

    #[cfg(windows)]
    fn notify_store_tabs(&self, store_id: &str, state: &str) {
        if store_id.is_empty() {
            return;
        }
        let target = store_id.to_ascii_lowercase();
        let js = format!("window.__rubStoreState&&window.__rubStoreState({})", json!(state));
        for w in &self.wins {
            for t in &w.tabs {
                let kind = store_kind(&t.url);
                let matched = match kind {
                    "chrome" => chrome_id_from(&t.url).is_some_and(|id| id == target),
                    "firefox" => amo_slug_from(&t.url).is_some_and(|slug| slug.eq_ignore_ascii_case(&target)),
                    _ => false,
                };
                if matched {
                    if let Some(wv) = &t.wv {
                        let _ = wv.evaluate_script(&js);
                    }
                }
            }
        }
    }

    #[cfg(windows)]
    pub fn ext_install(&mut self, source: &str, value: &str, reply: Option<(Src, u64)>) {
        let store_id = match source {
            "chrome" => chrome_id_from(value).unwrap_or_default(),
            "firefox" => amo_slug_from(value).unwrap_or_default(),
            _ => String::new(),
        };
        if source == "chrome" && !store_id.is_empty() {
            if self.store.exts.items.iter().any(|e| e.store_id == store_id || e.id == store_id) {
                if let Some((s, r)) = reply {
                    self.respond(s, r, json!({ "ok": false, "error": "already" }));
                } else {
                    self.toast("info", json!({ "text": "ext_already" }));
                }
                self.notify_store_tabs(&store_id, "installed");
                return;
            }
        }
        if source == "firefox" && !store_id.is_empty() {
            if self.store.exts.items.iter().any(|e| e.source == "firefox" && e.store_id.eq_ignore_ascii_case(&store_id)) {
                if let Some((s, r)) = reply {
                    self.respond(s, r, json!({ "ok": false, "error": "already" }));
                } else {
                    self.toast("info", json!({ "text": "ext_already" }));
                }
                self.notify_store_tabs(&store_id, "installed");
                return;
            }
        }
        let lang = self.store.settings.language.clone();
        let proxy = self.proxy.clone();
        let (source, value) = (source.to_string(), value.to_string());
        self.toast("info", json!({ "text": "ext_installing" }));
        self.notify_store_tabs(&store_id, "installing");
        std::thread::spawn(move || {
            let res = prepare(&source, &value, &lang);
            if let Err(e) = &res {
                eprintln!("[ext] prepare failed ({source}): {e}");
            }
            run(&proxy, move |app| match res {
                Ok((dir, info)) => app.ext_add_dir(dir, info, reply, false),
                Err(e) => {
                    if let Some((s, r)) = reply {
                        app.respond(s, r, json!({ "ok": false, "error": e.clone() }));
                    }
                    app.notify_store_tabs(&store_id, "error");
                    app.toast("info", json!({ "text": "ext_failed", "error": e }));
                }
            });
        });
    }

    /// Add the window helper to extensions installed by an earlier RUB and load them again.
    #[cfg(windows)]
    /// Returns the ids it takes care of, including those WebView2 no longer lists.
    fn update_window_helpers(&mut self, states: &[ExtState]) -> Vec<String> {
        if self.ext_workers_checked {
            return vec![];
        }
        let old: Vec<ExtInfo> = self
            .store
            .exts
            .items
            .iter()
            .filter(|e| {
                e.window_helper < WINDOWS_JS_VERSION
                    && ext_root().join(&e.dir).join("manifest.json").is_file()
                    && states.iter().find(|s| s.id == e.id).is_none_or(|s| s.enabled)
            })
            .cloned()
            .collect();
        if old.is_empty() {
            return vec![];
        }
        self.ext_workers_checked = true;
        let ids: Vec<String> = old.iter().map(|e| e.id.clone()).collect();
        let listed: Vec<bool> = ids.iter().map(|id| states.iter().any(|s| &s.id == id)).collect();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            for (mut info, listed) in old.into_iter().zip(listed) {
                let dir = ext_root().join(&info.dir);
                let patched = read_manifest(&dir).and_then(|mut m| {
                    let changed = wrap_window_worker(&dir, &mut m)?;
                    if changed {
                        write_manifest(&dir, &m)?;
                    }
                    Ok(changed)
                });
                if patched.is_ok() {
                    info.window_helper = WINDOWS_JS_VERSION;
                }
                let load = !listed || patched == Ok(true);
                run(&proxy, move |app| {
                    let Some(e) = app.store.exts.items.iter_mut().find(|e| e.id == info.id && e.dir == info.dir) else { return };
                    e.window_helper = info.window_helper;
                    app.store.save_exts();
                    if load {
                        app.ext_add_dir(dir, info, None, true);
                    }
                });
            }
        });
        ids
    }

    #[cfg(windows)]
    fn ext_add_dir(&mut self, dir: PathBuf, info: ExtInfo, reply: Option<(Src, u64)>, silent: bool) {
        let Some(p7) = self.ext_host().and_then(profile7) else {
            if let Some((s, r)) = reply {
                self.respond(s, r, json!({ "ok": false, "error": "WebView2 확장 기능을 사용할 수 없습니다 (런타임 업데이트 필요)" }));
            }
            return;
        };
        let proxy = self.proxy.clone();
        let dir2 = dir.clone();
        let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |hr, ext| {
            let res = match (hr, ext) {
                (Ok(()), Some(e)) => unsafe { Ok((pwstr_get(|p| e.Id(p)), pwstr_get(|p| e.Name(p)))) },
                (Err(e), _) => Err(e.message().to_string()),
                _ => Err("unknown".to_string()),
            };
            run(&proxy, move |app| app.on_ext_added(dir2, info, res, reply, silent));
            Ok(())
        }));
        unsafe {
            if let Err(e) = p7.AddBrowserExtension(&HSTRING::from(dir.as_os_str()), &handler) {
                let msg = e.message().to_string();
                if let Some((s, r)) = reply {
                    self.respond(s, r, json!({ "ok": false, "error": msg }));
                }
            }
        }
    }

    #[cfg(windows)]
    fn on_ext_added(&mut self, dir: PathBuf, mut info: ExtInfo, res: Result<(String, String), String>, reply: Option<(Src, u64)>, silent: bool) {
        match res {
            Ok((id, name)) => {
                if !name.is_empty() && (info.name.is_empty() || info.name.starts_with("__MSG_")) {
                    info.name = name;
                }
                let old = self.store.exts.items.iter().position(|e| e.id == id || (!e.dir.is_empty() && e.dir == info.dir));
                info.id = id.clone();
                info.enabled = true;
                match old {
                    Some(i) => {
                        let prev = &self.store.exts.items[i];
                        info.installed = prev.installed.max(1);
                        self.store.exts.items[i] = info.clone();
                    }
                    None => self.store.exts.items.push(info.clone()),
                }
                self.store.save_exts();
                if !self.ext_cache.iter().any(|s| s.id == id) {
                    self.ext_cache.push(ExtState { id: id.clone(), name: info.name.clone(), enabled: true });
                }
                if let Some((s, r)) = reply {
                    self.respond(s, r, json!({ "ok": true, "name": info.name, "id": id }));
                }
                if !silent {
                    self.toast("info", json!({ "text": "ext_installed", "name": info.name }));
                }
                let sid = if !info.store_id.is_empty() { info.store_id.clone() } else { id.clone() };
                self.notify_store_tabs(&sid, "installed");
                self.push_extensions();
            }
            Err(e) => {
                eprintln!("[ext] add failed for {}: {e}", dir.display());
                if !silent && !cfg!(debug_assertions) {
                    let _ = std::fs::remove_dir_all(&dir);
                }
                if let Some((s, r)) = reply {
                    self.respond(s, r, json!({ "ok": false, "error": e.clone() }));
                }
                if !silent {
                    self.toast("info", json!({ "text": "ext_failed", "error": e }));
                }
                let sid = if !info.store_id.is_empty() { info.store_id.clone() } else { info.id.clone() };
                self.notify_store_tabs(&sid, "error");
            }
        }
    }

    /// Find an extension object and run `f` on it.
    #[cfg(windows)]
    fn with_ext(&mut self, id: &str, f: impl FnOnce(&mut App, Option<ICoreWebView2BrowserExtension>) + 'static) {
        let Some(p7) = self.ext_host().and_then(profile7) else {
            f(self, None);
            return;
        };
        // The callback runs on the UI thread; route back through the event loop.
        let id = id.to_string();
        let slot: std::rc::Rc<std::cell::RefCell<Option<Box<dyn FnOnce(&mut App, Option<ICoreWebView2BrowserExtension>)>>>> =
            std::rc::Rc::new(std::cell::RefCell::new(Some(Box::new(f))));
        EXT_JOBS.with(|j| j.borrow_mut().push(slot.clone()));
        let proxy = self.proxy.clone();
        let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |_, list| {
            let mut found = None;
            if let Some(list) = list {
                unsafe {
                    let mut n = 0u32;
                    let _ = list.Count(&mut n);
                    for i in 0..n {
                        if let Ok(e) = list.GetValueAtIndex(i) {
                            if pwstr_get(|p| e.Id(p)) == id {
                                found = Some(e);
                            }
                        }
                    }
                }
            }
            PENDING_EXT.with(|p| p.borrow_mut().push_back(found));
            run(&proxy, |app| {
                let ext = PENDING_EXT.with(|p| p.borrow_mut().pop_front()).flatten();
                let job = EXT_JOBS.with(|j| {
                    let mut v = j.borrow_mut();
                    if v.is_empty() { None } else { Some(v.remove(0)) }
                });
                if let Some(job) = job {
                    if let Some(f) = job.borrow_mut().take() {
                        f(app, ext);
                    }
                }
            });
            Ok(())
        }));
        unsafe {
            let _ = p7.GetBrowserExtensions(&handler);
        }
    }

    #[cfg(windows)]
    pub fn ext_toggle(&mut self, id: &str, on: bool, reply: Option<(Src, u64)>) {
        let idc = id.to_string();
        self.with_ext(id, move |app, ext| {
            let Some(ext) = ext else {
                if let Some((s, r)) = reply {
                    app.respond(s, r, json!({ "ok": false }));
                }
                return;
            };
            let proxy = app.proxy.clone();
            let h = BrowserExtensionEnableCompletedHandler::create(Box::new(move |_| {
                run(&proxy, move |app| {
                    if let Some(s) = app.ext_cache.iter_mut().find(|s| s.id == idc) {
                        s.enabled = on;
                    }
                    if let Some(e) = app.store.exts.items.iter_mut().find(|e| e.id == idc) {
                        e.enabled = on;
                    }
                    app.store.save_exts();
                    if let Some((s, r)) = reply {
                        app.respond(s, r, json!({ "ok": true }));
                    }
                    app.push_extensions();
                });
                Ok(())
            }));
            unsafe {
                let _ = ext.Enable(on, &h);
            }
        });
    }

    #[cfg(windows)]
    pub fn ext_remove(&mut self, id: &str, reply: Option<(Src, u64)>) {
        let idc = id.to_string();
        self.with_ext(id, move |app, ext| {
            let finish = move |app: &mut App| {
                let dir = app.store.exts.items.iter().find(|e| e.id == idc).map(|e| e.dir.clone()).unwrap_or_default();
                app.store.exts.items.retain(|e| e.id != idc);
                app.ext_cache.retain(|s| s.id != idc);
                app.store.settings.pinned_extensions.retain(|p| p != &idc);
                app.store.save_settings();
                app.store.save_exts();
                if !dir.is_empty() {
                    let _ = std::fs::remove_dir_all(ext_root().join(dir));
                }
                if let Some((s, r)) = reply {
                    app.respond(s, r, json!({ "ok": true }));
                }
                app.push_extensions();
            };
            match ext {
                Some(ext) => {
                    let proxy = app.proxy.clone();
                    let h = BrowserExtensionRemoveCompletedHandler::create(Box::new(move |_| {
                        run(&proxy, finish);
                        Ok(())
                    }));
                    unsafe {
                        let _ = ext.Remove(&h);
                    }
                }
                None => finish(app),
            }
        });
    }

    /// Linux: no extension host.
    #[cfg(not(windows))]
    pub fn refresh_extensions(&mut self, reply: Option<(Src, u64)>) {
        if let Some((s, r)) = reply {
            let l = self.ext_list_json();
            self.respond(s, r, l);
        }
    }

    #[cfg(not(windows))]
    fn ext_unsupported(&mut self, reply: Option<(Src, u64)>) {
        if let Some((s, r)) = reply {
            self.respond(s, r, json!({ "ok": false, "error": "linux_unsupported" }));
        }
        self.toast("info", json!({ "text": "linux_unsupported" }));
    }

    #[cfg(not(windows))]
    pub fn ext_install(&mut self, _source: &str, _value: &str, reply: Option<(Src, u64)>) {
        self.ext_unsupported(reply);
    }

    #[cfg(not(windows))]
    pub fn ext_toggle(&mut self, _id: &str, _on: bool, reply: Option<(Src, u64)>) {
        self.ext_unsupported(reply);
    }

    #[cfg(not(windows))]
    pub fn ext_remove(&mut self, id: &str, reply: Option<(Src, u64)>) {
        self.store.exts.items.retain(|e| e.id != id);
        self.store.save_exts();
        if let Some((s, r)) = reply {
            self.respond(s, r, json!({ "ok": true }));
        }
        self.push_extensions();
    }

    pub fn ext_pin(&mut self, id: &str) {
        let p = &mut self.store.settings.pinned_extensions;
        if let Some(i) = p.iter().position(|x| x == id) {
            p.remove(i);
        } else {
            p.push(id.to_string());
        }
        self.store.save_settings();
        self.push_extensions();
    }

    pub fn ext_popup_data(&self) -> Value {
        let url = self.tab(self.active()).map(|t| t.url.clone()).unwrap_or_default();
        json!({ "items": self.ext_list_json(), "store": store_kind(&url), "url": url })
    }
}

#[cfg(windows)]
thread_local! {
    static PENDING_EXT: std::cell::RefCell<std::collections::VecDeque<Option<ICoreWebView2BrowserExtension>>> = std::cell::RefCell::new(std::collections::VecDeque::new());
    #[allow(clippy::type_complexity)]
    static EXT_JOBS: std::cell::RefCell<Vec<std::rc::Rc<std::cell::RefCell<Option<Box<dyn FnOnce(&mut App, Option<ICoreWebView2BrowserExtension>)>>>>>> = std::cell::RefCell::new(Vec::new());
}

// ------------------------------------------------------------------ Chrome Web Store themes

fn rgb_hex(v: &Value) -> Option<String> {
    let a = v.as_array()?;
    let c = |i: usize| a.get(i).and_then(Value::as_f64).map(|x| x.clamp(0.0, 255.0) as u8);
    Some(format!("#{:02x}{:02x}{:02x}", c(0)?, c(1)?, c(2)?))
}

fn prepare_theme(value: &str, lang: &str) -> Result<Value, String> {
    let id = chrome_id_from(value).ok_or("크롬 웹스토어 테마 주소나 ID(32자)를 입력하세요")?;
    let url = format!("https://clients2.google.com/service/update2/crx?response=redirect&os=win&arch=x64&prod=chromecrx&prodchannel=stable&prodversion=135.0.0.0&acceptformat=crx2,crx3&x=id%3D{id}%26uc");
    let b = fetch_bytes(&ext_agent(), &url)?;
    let (_, zip, _) = parse_crx(&b)?;
    let dir = util::data_dir().join("themes").join(&id);
    extract_zip(zip, &dir)?;
    let m = read_manifest(&dir)?;
    let theme = m.get("theme").ok_or("테마가 아닌 확장앱입니다")?;
    let colors = theme.get("colors").cloned().unwrap_or(json!({}));
    let images = theme.get("images").cloned().unwrap_or(json!({}));
    let img = |k: &str| {
        images.get(k).and_then(Value::as_str).filter(|p| dir.join(p).is_file()).map(|p| format!("/api/theme?id={id}&file={}", util::url_encode(p)))
    };
    let name = resolve_msg(&dir, &m, m.get("name").and_then(Value::as_str).unwrap_or("Theme"), lang);
    let ntp_file = images.get("theme_ntp_background").and_then(Value::as_str).map(|p| dir.join(p)).filter(|p| p.is_file());
    let mut ntp_name = None;
    if let Some(f) = ntp_file {
        let ext = util::ext_of(&f.to_string_lossy());
        let bg = util::data_dir().join("backgrounds");
        let _ = std::fs::create_dir_all(&bg);
        let n = format!("theme_{id}.{ext}");
        if std::fs::copy(&f, bg.join(&n)).is_ok() {
            ntp_name = Some(n);
        }
    }
    Ok(json!({
        "ok": true,
        "theme": {
            "name": name,
            "frame": colors.get("frame").and_then(rgb_hex),
            "toolbar": colors.get("toolbar").and_then(rgb_hex),
            "frameText": colors.get("tab_background_text").and_then(rgb_hex),
            "toolbarText": colors.get("tab_text").or_else(|| colors.get("bookmark_text")).and_then(rgb_hex),
            "accent": colors.get("ntp_link").or_else(|| colors.get("ntp_header")).and_then(rgb_hex),
            "frameImage": img("theme_frame"),
            "toolbarImage": img("theme_toolbar"),
        },
        "ntp": ntp_name,
    }))
}

impl App {
    pub fn theme_import(&mut self, value: &str, reply: Option<(Src, u64)>) {
        let lang = self.store.settings.language.clone();
        let p = self.proxy.clone();
        let v = value.to_string();
        std::thread::spawn(move || {
            let res = prepare_theme(&v, &lang).unwrap_or_else(|e| json!({ "ok": false, "error": e }));
            run(&p, move |app| {
                if let Some((s, r)) = reply {
                    app.respond(s, r, res);
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{chrome_id_from, store_kind};

    #[cfg(windows)]
    #[test]
    fn new_tabs_use_the_latest_enabled_override_inside_its_installed_package() {
        use super::{ExtInfo, ExtState, newtab_page, profile_newtab};
        use std::fs;

        let root = std::env::temp_dir().join(format!("rub-newtab-{}-{}", std::process::id(), crate::util::now_ms()));
        fs::create_dir(&root).unwrap();
        let older = "a".repeat(32);
        let newer = "b".repeat(32);
        let mut entries = Vec::new();
        for id in [&older, &newer] {
            let dir = root.join(id);
            fs::create_dir_all(dir.join("pages")).unwrap();
            fs::write(dir.join("pages/new tab.html"), "").unwrap();
            fs::write(dir.join("manifest.json"), r#"{"chrome_url_overrides":{"newtab":"pages/new%20tab.html#home"}}"#).unwrap();
            entries.push(ExtInfo { id: id.clone(), dir: id.clone(), enabled: true, installed: 123, ..Default::default() });
        }
        let current = |id: &str| Some(format!("chrome-extension://{id}/pages/new%20tab.html#home"));
        assert_eq!(profile_newtab(&root, &mut entries, &[]), current(&newer));
        let disabled = ExtState { id: newer.clone(), enabled: false, ..Default::default() };
        assert_eq!(profile_newtab(&root, &mut entries, &[disabled]), current(&older));
        entries[1].installed = 122;
        assert_eq!(profile_newtab(&root, &mut entries, &[]), current(&older));
        fs::remove_file(root.join(&older).join("pages/new tab.html")).unwrap();
        assert_eq!(profile_newtab(&root, &mut entries, &[]), current(&newer));
        entries[1].enabled = false;
        assert_eq!(profile_newtab(&root, &mut entries, &[]), None);

        let dir = root.join(&newer).canonicalize().unwrap();
        for invalid in ["../manifest.json", "%2e%2e/newtab.html", "pages%2fnew%20tab.html", "//host/page.html", "https://example.org/a.html", "C:\\x.html", "manifest.json"] {
            assert_eq!(newtab_page(&dir, &newer, invalid), None, "{invalid}");
        }
        assert_eq!(newtab_page(&dir, "not-an-extension-id", "pages/new%20tab.html"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn separate_extension_windows_do_not_capture_web_links_or_ordinary_extension_tabs() {
        use super::native_extension_popout;

        let page = "chrome-extension://nngceckbapebfimnlniiiahkandclblb/popup/index.html";
        assert!(native_extension_popout(&format!("{page}?uilocation=popout#/fido2"), false));
        assert!(native_extension_popout(page, true));
        assert!(!native_extension_popout(page, false));
        assert!(!native_extension_popout(&format!("{page}#?uilocation=popout"), false));
        assert!(!native_extension_popout("https://example.org/?uilocation=popout", true));
    }

    #[test]
    fn background_workers_that_open_windows_get_the_window_helper_once() {
        use super::{Value, json, wrap_window_worker};
        let dir = std::env::temp_dir().join(format!("rub-worker-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("js")).unwrap();
        std::fs::write(dir.join("js/bg.js"), "importScripts('chunk.js')").unwrap();
        let mut quiet = json!({ "background": { "service_worker": "js/bg.js" } });
        assert_eq!(wrap_window_worker(&dir, &mut quiet), Ok(false));
        assert_eq!(quiet["background"]["service_worker"], "js/bg.js");
        std::fs::write(dir.join("js/chunk.js"), "chrome.windows.create({})").unwrap();
        let mut classic = json!({ "background": { "service_worker": "js/bg.js" } });
        assert_eq!(wrap_window_worker(&dir, &mut classic), Ok(true));
        assert_eq!(classic["background"]["service_worker"], "js/rub_worker.js");
        assert_eq!(std::fs::read_to_string(dir.join("js/rub_worker.js")).unwrap(), "importScripts(\"./rub_windows.js\", \"./bg.js\");\n");
        assert!(dir.join("js/rub_windows.js").is_file());
        assert_eq!(wrap_window_worker(&dir, &mut classic), Ok(false));
        let mut module = json!({ "background": { "service_worker": "/js/bg.js", "type": "module" } });
        assert_eq!(wrap_window_worker(&dir, &mut module), Ok(true));
        assert!(std::fs::read_to_string(dir.join("js/rub_worker.js")).unwrap().contains("import \"./bg.js\";"));
        for other in [json!({ "background": { "service_worker": "missing.js" } }), json!({ "background": { "service_worker": "../bg.js" } }), json!({})] {
            let mut m: Value = other.clone();
            assert_eq!(wrap_window_worker(&dir, &mut m), Ok(false));
            assert_eq!(m, other);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn extracts_chrome_id_from_store_crx_and_encoded_urls() {
        let id = "bgnkhhnnamicmpeenaelnjfhikgbkllg";
        assert_eq!(chrome_id_from("https://chromewebstore.google.com/detail/adguard-adblocker/bgnkhhnnamicmpeenaelnjfhikgbkllg?hl=ko").as_deref(), Some(id));
        assert_eq!(chrome_id_from("BGNKHHNNAMICMPEENAELNJFHIKGBKLLG_5_6_2_9.crx").as_deref(), Some(id));
        assert_eq!(chrome_id_from("bgnkhhnnamicmpeenaelnjfhikgbkllg_150_abc.crx").as_deref(), Some(id));
        assert_eq!(
            chrome_id_from("https://clients2.google.com/service/update2/crx?response=redirect&x=id%3Dbgnkhhnnamicmpeenaelnjfhikgbkllg%26uc").as_deref(),
            Some(id)
        );
        assert_eq!(store_kind("https://chromewebstore.google.com/detail/adguard-adblocker/bgnkhhnnamicmpeenaelnjfhikgbkllg?hl=ko"), "chrome");
    }
}
