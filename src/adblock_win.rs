use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::rc::Rc;

use adblock::Engine;
use adblock::lists::{FilterSet, ParseOptions, RuleTypes};
use adblock::request::Request;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{AddScriptToExecuteOnDocumentCreatedCompletedHandler, WebResourceRequestedEventHandler};
use windows::Win32::System::Com::IStream;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{HSTRING, Interface, w};
use wry::{WebView, WebViewExtWindows};

use crate::hooks::{Proxy, pwstr_get, run};
use crate::protocol;

const EXTRA_AD_RULES: &str = r#"
! YouTube video & tracking ad endpoints
||youtube.com/api/stats/ads
||youtube.com/pagead/
||youtube.com/ptracking
||youtube.com/get_midroll_info
||youtube.com/youtubei/v1/ad_break
||youtube.com/pcs/activeview
||m.youtube.com/api/stats/ads
||m.youtube.com/pagead/
||m.youtube.com/ptracking
||m.youtube.com/get_midroll_info
||m.youtube.com/youtubei/v1/ad_break
||ads.youtube.com^
||youtube-nocookie.com/youtubei/v1/ad_break
||googleads.g.doubleclick.net^
||pubads.g.doubleclick.net^
||securepubads.g.doubleclick.net^
||pagead2.googlesyndication.com^
||tpc.googlesyndication.com^
||adservice.google.com^
||adservice.google.co.kr^
||imasdk.googleapis.com^
||static.doubleclick.net^
! Global display & native ad networks
||criteo.com^
||criteo.net^
||taboola.com^
||outbrain.com^
||mgid.com^
||amazon-adsystem.com^
! Naver / Chzzk / Kakao / Korean ad networks
||gfp.veta.naver.com^
||nam.veta.naver.com^
||siape.veta.naver.com^
||glad.naver.com^
||glad-vod.pstatic.net^
||tivan.naver.com^
||adcr.naver.com^
||ssl.pstatic.net/tveta/
||ads.naver.com^
||ad.daum.net^
||display.ad.daum.net^
||tr.ad.daum.net^
||t1.daumcdn.net/kas/
||adex.ednplus.com^
||dable.io^
||api.dable.io^
||static.dable.io^
||mobon.net^
||img.mobon.net^
||www.mediacategory.com^
||realclick.co.kr^
||tenping.kr^
||ad.widerplanet.com^
||cdn-aitg.widerplanet.com^
||ad4989.co.kr^
||ads.tapzin.com^
||admaru.com^
||adnmore.co.kr^
||interworksmedia.co.kr^
! SOOP / AfreecaTV video ad endpoints
||ads.afreecatv.com^
||ad.sooplive.co.kr^
||ad.sooplive.com^
||vidstat.afreecatv.com/ad
! Korean portal / community cosmetic rules
naver.com###veta_top
naver.com###ad_timeboard
naver.com##.veta_bd
daum.net##[id^="kakaoAd"]
dcinside.com##.ad_bottom_list
dcinside.com##.right_banner
"#;

const VIDEO_ADBLOCK_JS: &str = include_str!("../ui/shared/adblock-video.js");

pub(crate) fn compile_filter_lists(lists: [String; 2]) -> Engine {
    let mut set = FilterSet::new(false);
    let opts = ParseOptions { rule_types: RuleTypes::All, ..ParseOptions::default() };
    for rules in lists {
        set.add_filter_list(rules, opts.clone());
    }
    set.add_filter_list(EXTRA_AD_RULES.to_string(), opts.clone());
    set.add_filter_list(include_str!("../assets/adblock/rub-domestic.txt").to_string(), opts);
    Engine::new_with_filter_set(set)
}

pub(crate) fn bundled_lists() -> [String; 2] {
    [
        include_bytes!("../assets/adblock/easylist.txt.gz").as_slice(),
        include_bytes!("../assets/adblock/easyprivacy.txt.gz").as_slice(),
    ].map(|data| {
        let mut list = String::new();
        flate2::read::GzDecoder::new(data).read_to_string(&mut list).expect("valid bundled filters");
        list
    })
}

pub(crate) fn prime_filters(lists: [String; 2]) {
    INITIAL_LISTS.with(|slot| slot.replace(Some(lists)));
}

/// Compile the starting lists on another thread so the first page does not wait for it.
pub(crate) fn compile_in_background() {
    let lists = INITIAL_LISTS.with(|slot| slot.borrow().clone());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(compile_filter_lists(lists.unwrap_or_else(bundled_lists)).serialize());
    });
    COMPILING.with(|slot| slot.replace(Some(rx)));
}

fn background_engine() -> Option<Engine> {
    let bytes = COMPILING.with(RefCell::take)?.recv().ok()?;
    let mut engine = Engine::default();
    engine.deserialize(&bytes).ok()?;
    drop(INITIAL_LISTS.with(RefCell::take));
    Some(engine)
}

pub(crate) fn use_compiled_filters(bytes: &[u8]) -> Result<(), String> {
    let mut next = Engine::default();
    next.deserialize(bytes).map_err(|e| format!("Filter engine: {e:?}"))?;
    ENGINE.with(|slot| *slot.borrow_mut() = Some(next));
    drop(INITIAL_LISTS.with(RefCell::take));
    drop(COMPILING.with(RefCell::take));
    GENERATION.with(|n| n.set(n.get().wrapping_add(1)));
    Ok(())
}

pub fn generation() -> u64 {
    GENERATION.with(Cell::get)
}

fn with_engine<T>(f: impl FnOnce(&Engine) -> T) -> T {
    ENGINE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let engine = slot.get_or_insert_with(|| background_engine().unwrap_or_else(|| {
            let lists = INITIAL_LISTS.with(RefCell::take).unwrap_or_else(bundled_lists);
            compile_filter_lists(lists)
        }));
        f(engine)
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilterMode {
    Off,
    All,
    YouTube,
    Gmail,
}

impl FilterMode {
    fn patterns(self) -> &'static [&'static str] {
        match self {
            FilterMode::Off => &[],
            FilterMode::All => &["http*://*"],
            FilterMode::YouTube => YT_AD_FILTERS,
            // The only ad host Gmail uses; the app itself loads without native interception.
            FilterMode::Gmail => &["*://mail-ads.google.com/*"],
        }
    }
}

const YT_AD_FILTERS: &[&str] = &[
    "*://*.doubleclick.net/*",
    "*://*.googlesyndication.com/*",
    "*://*.googleadservices.com/*",
    "*://*.google.com/pagead/*",
    "*://*.google.co.kr/pagead/*",
    "*://adservice.google.*/*",
    "*://imasdk.googleapis.com/*",
    "*://ads.youtube.com/*",
    "*://*.youtube.com/api/stats/ads*",
    "*://youtube.com/api/stats/ads*",
    "*://*.youtube.com/pagead/*",
    "*://youtube.com/pagead/*",
    "*://*.youtube.com/ptracking*",
    "*://*.youtube.com/get_midroll_info*",
    "*://*.youtube.com/youtubei/v1/ad_break*",
    "*://youtube.com/youtubei/v1/ad_break*",
    "*://*.youtube.com/pcs/activeview*",
    "*://*.googlevideo.com/videoplayback*oad=*",
    "*://*.googlevideo.com/videoplayback*adformat=*",
    "*://*.youtube-nocookie.com/youtubei/v1/ad_break*",
    "*://youtube-nocookie.com/youtubei/v1/ad_break*",
    "*://*.google-analytics.com/*",
];

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
    static INITIAL_LISTS: RefCell<Option<[String; 2]>> = const { RefCell::new(None) };
    static COMPILING: RefCell<Option<std::sync::mpsc::Receiver<Vec<u8>>>> = const { RefCell::new(None) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
    static VIDEO_SCRIPTS: RefCell<HashMap<u64, String>> = RefCell::new(HashMap::new());
    static FILTER_MODES: RefCell<HashMap<u64, FilterMode>> = RefCell::new(HashMap::new());
}

pub fn normalize_host(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

pub fn is_allowlisted(allowlist: &HashSet<String>, host: &str) -> bool {
    let h = normalize_host(host);
    if h.is_empty() {
        return false;
    }
    if allowlist.contains(&h) {
        return true;
    }
    let mut cur = h.as_str();
    while let Some((_, rest)) = cur.split_once('.') {
        if allowlist.contains(rest) {
            return true;
        }
        cur = rest;
    }
    false
}

fn is_googlevideo_ad_stream(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else { return false };
    let Some(host) = parsed.host_str() else { return false };
    if !(host == "googlevideo.com" || host.ends_with(".googlevideo.com")) {
        return false;
    }
    if !parsed.path().contains("/videoplayback") {
        return false;
    }
    parsed.query_pairs().any(|(k, _)| matches!(k.as_ref(), "oad" | "adformat"))
}

fn is_vast_ad_request(url: &str, kind: &str) -> bool {
    if !matches!(kind, "xmlhttprequest" | "other") {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    lower.contains("gampad/ads")
        || lower.contains("veta.naver.com")
        || lower.contains("glad.naver.com")
        || lower.contains("/vast")
        || lower.contains("vast.xml")
}

fn is_yt_pagead_id(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("doubleclick.net/pagead/id")
        || lower.contains("doubleclick.net/measurement/follow_on")
}

fn is_google_pagead_pixel(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("google.com/pagead/") || lower.contains("google.co.kr/pagead/")
}

fn is_yt_empty_json_ad(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    is_youtube_url(url)
        && (lower.contains("/youtubei/v1/ad_break")
            || lower.contains("/get_midroll_info")
            || lower.contains("/api/stats/ads")
            || lower.contains("/ptracking")
            || lower.contains("/pagead/")
            || lower.contains("/pcs/activeview"))
}

fn is_ad_status_surrogate(url: &str) -> bool {
    url.to_ascii_lowercase().contains("static.doubleclick.net/instream/ad_status.js")
}

fn is_youtube_host(host: &str) -> bool {
    host == "youtube.com" || host.ends_with(".youtube.com") || host == "youtu.be"
        || host == "youtube-nocookie.com" || host.ends_with(".youtube-nocookie.com")
}

pub fn is_youtube_url(url: &str) -> bool {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or("");
    let authority = rest.split('/').next().unwrap_or("");
    let host = authority.split(':').next().unwrap_or("").to_ascii_lowercase();
    is_youtube_host(&host)
}

pub fn is_gmail_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str() == Some("mail.google.com"))
}

/// Skip the EasyList engine on high-volume known-safe YouTube CDN/API endpoints
/// so Shorts comments/avatars and video playback start without UI-thread overhead.
fn is_fast_allow_yt(url: &str) -> bool {
    // Cheap substring pre-check before URL parsing.
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or("");
    let (authority, path_q) = rest.split_once('/').unwrap_or((rest, ""));
    let h = authority.split(':').next().unwrap_or("").to_ascii_lowercase();
    if h == "googlevideo.com" || h.ends_with(".googlevideo.com") {
        // Non-ad googlevideo streams bypass EasyList completely.
        return !path_q.contains("oad=") && !path_q.contains("adformat=");
    }
    if h == "ytimg.com"
        || h.ends_with(".ytimg.com")
        || h == "yt3.ggpht.com"
        || h == "yt3.googleusercontent.com"
        || h == "fonts.gstatic.com"
        || h == "fonts.googleapis.com"
        || h == "jnn-pa.googleapis.com"
        || h == "www.gstatic.com"
    {
        return true;
    }
    if is_youtube_host(&h) {
        let p = path_q.split(['?', '#']).next().unwrap_or("");
        if p.starts_with("youtubei/v1/") && !p.contains("ad_break") {
            return true;
        }
        if p.starts_with("s/player/") || p.starts_with("s/desktop/") || p.starts_with("s/_/") || p.starts_with("api/timedtext") || p.starts_with("api/jnn/") || p.starts_with("generate_204") {
            return true;
        }
    }
    false
}

fn cosmetic_host(address: &str) -> Option<String> {
    if protocol::is_internal(address) { return None; }
    let url = url::Url::parse(address).ok()?;
    let host = url.host_str()?;
    (matches!(url.scheme(), "http" | "https") && !is_youtube_host(host)).then(|| host.to_owned())
}

const COSMETIC_SCRIPT: &str = include_str!("../ui/shared/adblock-cosmetic.js");

fn cosmetic_rules(address: &str) -> (Vec<String>, bool) {
    with_engine(|engine| {
        let resources = engine.url_cosmetic_resources(address);
        (resources.hide_selectors.into_iter().collect(), !resources.generichide)
    })
}

#[cfg(test)]
fn cosmetic_selectors_for(address: &str) -> Vec<String> {
    cosmetic_host(address).map(|_| cosmetic_rules(address).0).unwrap_or_default()
}

fn configure_cosmetics(core: &ICoreWebView2, address: &str, enabled: bool, allowlist: &HashSet<String>) {
    let Some(host) = cosmetic_host(address) else { return };
    let address_json = serde_json::json!(address);
    let script = if enabled && !is_allowlisted(allowlist, &host) {
        let (rules, generic) = cosmetic_rules(address);
        format!("{COSMETIC_SCRIPT}({address_json}, {}, {generic}, {});", serde_json::json!(rules), generation())
    } else {
        format!("if (location.href === {address_json}) window.__rubCosmetics?.stop();")
    };
    unsafe {
        let _ = core.ExecuteScript(&HSTRING::from(script), None::<&ICoreWebView2ExecuteScriptCompletedHandler>);
    }
}

pub fn apply_cosmetic_css(wv: &WebView, url: &str, enabled: bool, allowlist: &HashSet<String>) {
    configure_cosmetics(&wv.webview(), url, enabled, allowlist);
}

fn attach_cosmetic_handler(wv: &WebView, enabled: Rc<Cell<bool>>, allowlist: Rc<RefCell<HashSet<String>>>) {
    use webview2_com::{DOMContentLoadedEventHandler, WebMessageReceivedEventHandler};
    let core = wv.webview();
    unsafe {
        if let Ok(events) = core.cast::<ICoreWebView2_2>() {
            let enabled = enabled.clone();
            let allowlist = allowlist.clone();
            let _ = events.add_DOMContentLoaded(&DOMContentLoadedEventHandler::create(Box::new(move |sender, _| {
                if let Some(sender) = sender {
                    let address = pwstr_get(|p| sender.Source(p));
                    configure_cosmetics(&sender, &address, enabled.get(), &allowlist.borrow());
                }
                Ok(())
            })), &mut 0);
        }
        let mut cached = None::<(u64, String, bool, HashSet<String>)>;
        let _ = core.add_WebMessageReceived(&WebMessageReceivedEventHandler::create(Box::new(move |sender, args| {
            let (Some(core), Some(args)) = (sender, args) else { return Ok(()) };
            if !enabled.get() { return Ok(()) }
            let message = pwstr_get(|p| args.TryGetWebMessageAsString(p));
            let Some(payload) = message.strip_prefix("rub-cosmetic:") else { return Ok(()) };
            if payload.len() > 144 * 1024 { return Ok(()) }
            let address = pwstr_get(|p| args.Source(p));
            let Some(host) = cosmetic_host(&address) else { return Ok(()) };
            if is_allowlisted(&allowlist.borrow(), &host) || address != pwstr_get(|p| core.Source(p)) { return Ok(()) }
            let Ok((classes, ids)) = serde_json::from_str::<(Vec<String>, Vec<String>)>(payload) else { return Ok(()) };
            if classes.len() > 128 || ids.len() > 128 || classes.iter().chain(&ids).any(|s| s.len() > 512) {
                return Ok(());
            }
            let selectors = with_engine(|engine| {
                let revision = generation();
                if !cached.as_ref().is_some_and(|(v, url, _, _)| *v == revision && url == &address) {
                    let resources = engine.url_cosmetic_resources(&address);
                    cached = Some((revision, address.clone(), resources.generichide, resources.exceptions));
                }
                let (_, _, generichide, exceptions) = cached.as_ref()?;
                if *generichide { return None }
                Some(engine.hidden_class_id_selectors(classes, ids, exceptions))
            });
            if let Some(selectors) = selectors.filter(|s| !s.is_empty()) {
                let script = format!("if (location.href === {} && window.__rubCosmetics?.generation === {}) window.__rubCosmetics.add({});",
                    serde_json::json!(address), generation(), serde_json::json!(selectors));
                let _ = core.ExecuteScript(&HSTRING::from(script), None::<&ICoreWebView2ExecuteScriptCompletedHandler>);
            }
            Ok(())
        })), &mut 0);
    }
}

pub fn custom_selectors_for(url: &str, custom_rules: &HashMap<String, Vec<String>>) -> Vec<String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) || custom_rules.is_empty() {
        return Vec::new();
    }
    let Ok(parsed) = url::Url::parse(url) else { return Vec::new() };
    let Some(host) = parsed.host_str() else { return Vec::new() };
    let h = normalize_host(host);
    if h.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut cur = h.as_str();
    loop {
        if let Some(list) = custom_rules.get(cur) {
            for sel in list {
                let s = sel.trim();
                if !s.is_empty() && s.len() <= 400 && seen.insert(s.to_string()) {
                    out.push(s.to_string());
                }
            }
        }
        let Some((_, rest)) = cur.split_once('.') else { break };
        cur = rest;
    }
    out
}

pub fn apply_custom_css(
    wv: &WebView,
    url: &str,
    enabled: bool,
    allowlist: &HashSet<String>,
    custom_rules: &HashMap<String, Vec<String>>,
) {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    let allowed = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| is_allowlisted(allowlist, h)))
        .unwrap_or(false);
    let sels = if enabled && !allowed { custom_selectors_for(url, custom_rules) } else { Vec::new() };
    if sels.is_empty() {
        let _ = wv.evaluate_script("(()=>{const s=document.getElementById('rub-custom-adblock');if(s)s.remove();})()");
        return;
    }
    let arr = serde_json::json!(sels);
    let js = format!(
        "(()=>{{const sels={arr};const valid=sels.filter(s=>{{try{{return CSS.supports('selector('+s+')');}}catch{{return false;}}}});let st=document.getElementById('rub-custom-adblock');if(!valid.length){{if(st)st.remove();return;}}if(!st){{st=document.createElement('style');st.id='rub-custom-adblock';(document.head||document.documentElement).appendChild(st);}}st.textContent=valid.join(',\\n')+' {{ display: none !important; }}';}})()"
    );
    let _ = wv.evaluate_script(&js);
}

fn blocked(url: &str, source: &str, kind: &str, method: &str) -> bool {
    if is_fast_allow_yt(url) {
        return false;
    }
    if is_googlevideo_ad_stream(url) {
        return true;
    }
    let Ok(request) = Request::new(url, source, kind, method) else { return false };
    with_engine(|engine| engine.check_network_request(&request).should_block())
}

fn install_video_script(
    core: &ICoreWebView2,
    tab: u64,
    enabled: bool,
    allowlist: &HashSet<String>,
    custom_rules: &HashMap<String, Vec<String>>,
) -> webview2_com::Result<()> {
    let cfg = serde_json::json!({ "enabled": enabled, "allowlist": allowlist, "customRules": custom_rules });
    let script = format!("{VIDEO_ADBLOCK_JS}({cfg});");
    let core = core.clone();
    let remove_from = core.clone();
    // Navigation (including a site-switch reload) must start after WebView2 acknowledges
    // registration. Keep the previous policy until its replacement is available.
    AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script), &handler).map_err(Into::into)
        }),
        Box::new(move |status, id| {
            status?;
            if let Some(old) = VIDEO_SCRIPTS.with(|ids| ids.borrow_mut().insert(tab, id)) {
                unsafe { remove_from.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old))?; }
            }
            Ok(())
        }),
    )
}

pub fn update_tab_script(
    wv: &WebView,
    tab: u64,
    enabled: bool,
    allowlist: &HashSet<String>,
    custom_rules: &HashMap<String, Vec<String>>,
) {
    if let Err(err) = install_video_script(&wv.webview(), tab, enabled, allowlist, custom_rules) {
        eprintln!("Could not update ad blocking for tab {tab}: {err}");
    }
}

fn desired_filter_mode(url: &str, enabled: bool, allowlist: &HashSet<String>) -> FilterMode {
    if !enabled {
        return FilterMode::Off;
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return FilterMode::All;
    }
    if !allowlist.is_empty() {
        let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or("");
        let authority = rest.split('/').next().unwrap_or("");
        let host = authority.split(':').next().unwrap_or("");
        if is_allowlisted(allowlist, host) {
            return FilterMode::Off;
        }
    }
    if is_youtube_url(url) {
        FilterMode::YouTube
    } else if is_gmail_url(url) {
        FilterMode::Gmail
    } else {
        FilterMode::All
    }
}

unsafe fn add_filter(core: &ICoreWebView2, pattern: &str) {
    let h = HSTRING::from(pattern);
    let context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
    unsafe {
        if let Ok(core22) = core.cast::<ICoreWebView2_22>() {
            let _ = core22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                &h,
                context,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT,
            );
        } else {
            let _ = core.AddWebResourceRequestedFilter(&h, context);
        }
    }
}

unsafe fn remove_filter(core: &ICoreWebView2, pattern: &str) {
    let h = HSTRING::from(pattern);
    let context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
    unsafe {
        if let Ok(core22) = core.cast::<ICoreWebView2_22>() {
            let _ = core22.RemoveWebResourceRequestedFilterWithRequestSourceKinds(
                &h,
                context,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT,
            );
        } else {
            let _ = core.RemoveWebResourceRequestedFilter(&h, context);
        }
    }
}

pub fn sync_core_filter(
    core: &ICoreWebView2,
    tab: u64,
    url: &str,
    enabled: bool,
    allowlist: &HashSet<String>,
) {
    let next = desired_filter_mode(url, enabled, allowlist);
    let prev = FILTER_MODES.with(|m| m.borrow().get(&tab).copied().unwrap_or(FilterMode::Off));
    if prev == next {
        return;
    }
    unsafe {
        for pat in prev.patterns() {
            remove_filter(core, pat);
        }
        for pat in next.patterns() {
            add_filter(core, pat);
        }
    }
    FILTER_MODES.with(|m| {
        m.borrow_mut().insert(tab, next);
    });
}

pub fn sync_tab_filter(
    wv: &WebView,
    tab: u64,
    url: &str,
    enabled: bool,
    allowlist: &HashSet<String>,
) {
    sync_core_filter(&wv.webview(), tab, url, enabled, allowlist);
}

pub fn forget(tab: u64) {
    VIDEO_SCRIPTS.with(|m| m.borrow_mut().remove(&tab));
    FILTER_MODES.with(|m| m.borrow_mut().remove(&tab));
}

pub fn attach(
    wv: &WebView,
    tab: u64,
    initial_url: Option<&str>,
    proxy: Proxy,
    enabled: Rc<Cell<bool>>,
    allowlist: Rc<RefCell<HashSet<String>>>,
    custom_rules: Rc<RefCell<HashMap<String, Vec<String>>>>,
) -> wry::Result<()> {
    let core = wv.webview();
    let environment = wv.environment();
    let exceptions = allowlist.borrow().clone();
    let custom = custom_rules.borrow().clone();
    install_video_script(&core, tab, enabled.get(), &exceptions, &custom)?;
    attach_cosmetic_handler(wv, enabled.clone(), allowlist.clone());
    sync_core_filter(&core, tab, initial_url.unwrap_or(""), enabled.get(), &allowlist.borrow());
    unsafe {
        let _ = core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                if !enabled.get() {
                    return Ok(());
                }
                let (Some(sender), Some(args)) = (sender, args) else { return Ok(()) };
                let request = args.Request()?;
                let uri = pwstr_get(|out| request.Uri(out));
                if protocol::is_internal(&uri) || !(uri.starts_with("https://") || uri.starts_with("http://")) || is_fast_allow_yt(&uri) {
                    return Ok(());
                }
                let mut page_url = String::new();
                if !allowlist.borrow().is_empty() {
                    page_url = pwstr_get(|out| sender.Source(out));
                    if let Ok(parsed) = url::Url::parse(&page_url) {
                        if let Some(host) = parsed.host_str() {
                            if is_allowlisted(&allowlist.borrow(), host) {
                                return Ok(());
                            }
                        }
                    }
                }
                let headers = request.Headers()?;
                let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_OTHER;
                args.ResourceContext(&mut context)?;
                let kind = match context {
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => {
                        let dest = pwstr_get(|out| headers.GetHeader(w!("Sec-Fetch-Dest"), out));
                        if !matches!(dest.as_str(), "iframe" | "frame") {
                            return Ok(());
                        }
                        "subdocument"
                    }
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH
                    | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST
                    | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_EVENT_SOURCE => "xmlhttprequest",
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
                    _ => "other",
                };
                let referer = pwstr_get(|out| headers.GetHeader(w!("Referer"), out));
                let source = if !referer.is_empty() {
                    referer
                } else if !page_url.is_empty() {
                    page_url
                } else {
                    pwstr_get(|out| sender.Source(out))
                };
                let method = pwstr_get(|out| request.Method(out));
                if blocked(&uri, &source, kind, &method) {
                    let origin_hdr = pwstr_get(|out| headers.GetHeader(w!("Origin"), out));
                    let cors_origin = if origin_hdr.starts_with("http://") || origin_hdr.starts_with("https://") {
                        origin_hdr
                    } else {
                        "https://www.youtube.com".to_string()
                    };
                    let response = if is_ad_status_surrogate(&uri) {
                        let stream = SHCreateMemStream(Some(b"window.google_ad_status = 1;"));
                        environment.CreateWebResourceResponse(
                            stream.as_ref(),
                            200,
                            w!("OK"),
                            w!("Content-Type: application/javascript\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store"),
                        )?
                    } else if is_yt_pagead_id(&uri) {
                        // Return clean CORS-valid JSON so YouTube doesn't retry 3x or trigger anti-adblock delay.
                        let stream = SHCreateMemStream(Some(b")]}'\n{\"id\":\"\"}"));
                        let hdrs = HSTRING::from(format!(
                            "Content-Type: application/json\r\nAccess-Control-Allow-Origin: {cors_origin}\r\nAccess-Control-Allow-Credentials: true\r\nCache-Control: no-store"
                        ));
                        environment.CreateWebResourceResponse(stream.as_ref(), 200, w!("OK"), &hdrs)?
                    } else if is_google_pagead_pixel(&uri) {
                        const GIF_1X1: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
                        let stream = SHCreateMemStream(Some(GIF_1X1));
                        let hdrs = HSTRING::from(format!(
                            "Content-Type: image/gif\r\nAccess-Control-Allow-Origin: {cors_origin}\r\nAccess-Control-Allow-Credentials: true\r\nCache-Control: no-store"
                        ));
                        environment.CreateWebResourceResponse(stream.as_ref(), 200, w!("OK"), &hdrs)?
                    } else if is_yt_empty_json_ad(&uri) {
                        let stream = SHCreateMemStream(Some(b"{}"));
                        let hdrs = HSTRING::from(format!(
                            "Content-Type: application/json\r\nAccess-Control-Allow-Origin: {cors_origin}\r\nAccess-Control-Allow-Credentials: true\r\nCache-Control: no-store"
                        ));
                        environment.CreateWebResourceResponse(stream.as_ref(), 200, w!("OK"), &hdrs)?
                    } else if is_vast_ad_request(&uri, kind) {
                        let stream = SHCreateMemStream(Some(b"<VAST version=\"3.0\"/>"));
                        environment.CreateWebResourceResponse(
                            stream.as_ref(),
                            200,
                            w!("OK"),
                            w!("Content-Type: application/xml\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store"),
                        )?
                    } else {
                        environment.CreateWebResourceResponse(
                            None::<&IStream>,
                            403,
                            w!("Blocked by RUB"),
                            w!("Content-Type: text/plain\r\nCache-Control: no-store"),
                        )?
                    };
                    args.SetResponse(&response)?;
                    run(&proxy, move |app| app.on_tab_ad_blocked(tab));
                }
                Ok(())
            })),
            &mut 0,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use super::{blocked, is_allowlisted, normalize_host};

    #[test]
    fn filters_compiled_in_the_background_block_like_the_direct_ones() {
        super::compile_in_background();
        assert!(blocked("https://securepubads.g.doubleclick.net/tag/js/gpt.js", "https://example.org/", "script", "GET"));
        assert!(!super::COMPILING.with(|slot| slot.borrow().is_some()));
    }

    #[test]
    fn bundled_easylist_blocks_ad_requests() {
        let site = "https://example.org/";
        assert!(blocked("https://securepubads.g.doubleclick.net/tag/js/gpt.js", site, "script", "GET"));
        assert!(blocked("http://127.0.0.1:12345/pagead/conversion.js", site, "script", "GET"));
        assert!(!blocked("https://cdn.example.org/images/cover.png", site, "image", "GET"));
    }

    #[test]
    fn video_ad_rules_block_ads_without_breaking_playback() {
        let yt = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
        assert!(blocked("https://www.youtube.com/api/stats/ads?adformat=15_2_1", yt, "xmlhttprequest", "GET"));
        assert!(blocked("https://www.youtube.com/youtubei/v1/ad_break?prettyPrint=false", yt, "xmlhttprequest", "POST"));
        assert!(blocked("https://rr1---sn.googlevideo.com/videoplayback?expire=1&oad=1", yt, "media", "GET"));
        assert!(!blocked("https://rr1---sn.googlevideo.com/videoplayback?expire=1&itag=251", yt, "media", "GET"));
        assert!(!blocked("https://www.youtube.com/youtubei/v1/player?prettyPrint=false", yt, "xmlhttprequest", "POST"));
        assert!(!blocked("https://www.youtube.com/youtubei/v1/reel/reel_item_watch?prettyPrint=false", yt, "xmlhttprequest", "POST"));
        assert!(!blocked("https://www.youtube.com/youtubei/v1/next?prettyPrint=false", yt, "xmlhttprequest", "POST"));
        assert!(!blocked("https://yt3.ggpht.com/ytc/avatar=s88", yt, "image", "GET"));
        assert!(!blocked("https://jnn-pa.googleapis.com/$rpc/google.internal.waa.v1.Waa/Create", yt, "xmlhttprequest", "POST"));
        assert!(super::is_yt_pagead_id("https://googleads.g.doubleclick.net/pagead/id"));
        assert!(super::is_yt_pagead_id("https://googleads.g.doubleclick.net/measurement/follow_on/123"));
        assert!(super::is_google_pagead_pixel("https://www.google.com/pagead/lvz?evtid=1"));
        assert!(super::is_google_pagead_pixel("https://www.google.co.kr/pagead/1p-user-list/123/"));

        let chzzk = "https://chzzk.naver.com/live/123";
        assert!(blocked("https://gfp.veta.naver.com/adcall?unit=test", chzzk, "xmlhttprequest", "GET"));
        assert!(blocked("https://imasdk.googleapis.com/js/sdkloader/ima3.js", chzzk, "script", "GET"));
        assert!(!blocked("https://api.chzzk.naver.com/service/v2/channels/123/live-detail", chzzk, "xmlhttprequest", "GET"));
    }

    #[test]
    fn adblock_allowlist_matches_exact_and_subdomains() {
        let set: HashSet<String> = [normalize_host("Example.ORG.")].into_iter().collect();
        assert!(is_allowlisted(&set, "example.org"));
        assert!(is_allowlisted(&set, "shop.example.org"));
        assert!(!is_allowlisted(&set, "notexample.org"));
    }

    #[test]
    fn korean_and_cosmetic_rules_work() {
        assert!(blocked("https://api.dable.io/widgets/123", "https://news.example.co.kr/", "script", "GET"));
        assert!(blocked("https://t1.daumcdn.net/kas/static/ba.min.js", "https://www.daum.net/", "script", "GET"));
        let naver_sels = super::cosmetic_selectors_for("https://www.naver.com/");
        assert!(naver_sels.iter().any(|s| s.contains("veta_top")));
        let gallery = "https://gall.dcinside.com/board/lists/?id=dcbest";
        assert!(super::cosmetic_selectors_for(gallery).iter().any(|s| s == "#hdline_ban"));
        assert!(blocked("https://cdn.jsdelivr.net/npm/@adrop/ads-web-sdk@1.4.0/dist/adrop-ads.min.js", gallery, "script", "GET"));
        assert!(!blocked("https://cdn.jsdelivr.net/npm/vue@3/dist/vue.global.js", gallery, "script", "GET"));
        let yt_sels = super::cosmetic_selectors_for("https://www.youtube.com/watch?v=dQw4w9WgXcQ");
        assert!(yt_sels.is_empty());
    }

    #[test]
    fn dcinside_gallery_promotions_are_scoped_to_each_layout() {
        let desktop = super::cosmetic_selectors_for("https://gall.dcinside.com/mgallery/board/lists/?id=aoegame");
        let mobile = super::cosmetic_selectors_for("https://m.dcinside.com/board/dcbest");
        let other = super::cosmetic_selectors_for("https://example.org/");
        for (rules, elsewhere, selector) in [
            (&desktop, &mobile, ".gall_list tr.ub-content:has(> .gall_tit > a > .icon_n_survey)"),
            (&desktop, &mobile, ".gall_list tr.ub-content:has(> .gall_tit > a > .icon_ad)"),
            (&desktop, &mobile, ".gall_list tr.dcads_list_boost"),
            (&mobile, &desktop, ".detail-top-lst > li.survey"),
            (&mobile, &desktop, ".detail-top-lst li:has(.detail-top-lnk > a > .ntc-line-ad)"),
            (&mobile, &desktop, ".gall-detail-lst > li.dcads_list_boost"),
            (&mobile, &desktop, ".gall-detail-lst > li.adv-inner:has(.adv-group.pwlink)"),
        ] {
            assert!(rules.iter().any(|s| s == selector), "missing {selector}");
            assert!(!elsewhere.iter().chain(other.iter()).any(|s| s == selector), "misplaced {selector}");
        }
    }

    #[test]
    fn dcinside_search_ads_are_scoped_to_their_result_layout() {
        for (url, unified, gallery, mobile) in [
            ("https://search.dcinside.com/combine/q/kart", true, false, false),
            ("https://gall.dcinside.com/mgallery/board/lists/?id=singlekartrider&s_keyword=kart", false, true, false),
            ("https://m.dcinside.com/search/search_main?keyword=kart", false, false, true),
            ("https://app.dcinside.com/board/singlekartrider?serval=kart", false, false, true),
            ("https://www.example.org/search?q=kart", false, false, false),
        ] {
            let rules = super::cosmetic_selectors_for(url);
            for (selector, expected) in [
                (".integrate_sch .power_link.ad_premium", unified),
                (".search_left_sticky > div:has(> ins.kakao_ad_area)", unified),
                (".gall_list tr.power_lk:has(> td > .power_link)", gallery),
                ("section.grid.clkhigh:has(> ul#topNaverAD)", mobile),
                ("section.grid.clkhigh:has(> .adv-group.pwlink)", mobile),
            ] {
                assert_eq!(rules.iter().any(|r| r == selector), expected, "{url} {selector}");
            }
        }
    }

    #[test]
    fn dcinside_powerlink_slots_on_post_pages_are_scoped_to_their_hosts() {
        let pc = ".view_ad_wrap:has(> .power_link)";
        let mobile = ".adv-group.pwlink";
        for (url, desktop_post, mobile_post) in [
            ("https://gall.dcinside.com/mgallery/board/view/?id=singlekartrider&no=969", true, false),
            ("https://m.dcinside.com/board/singlekartrider/969", false, true),
            ("https://app.dcinside.com/board/singlekartrider/969", false, true),
            ("https://search.dcinside.com/", false, false),
            ("https://example.org/", false, false),
        ] {
            let rules = super::cosmetic_selectors_for(url);
            assert_eq!(rules.iter().any(|s| s == pc), desktop_post, "{url}");
            assert_eq!(rules.iter().any(|s| s == mobile), mobile_post, "{url}");
        }
        let post = "https://m.dcinside.com/board/singlekartrider/969";
        assert!(blocked("https://ssl.pstatic.net/adimg3.search/adpost/js/adpost_show_ads_v2.min.js", post, "script", "GET"));
    }

    #[test]
    fn dcinside_comment_cards_use_the_rules_for_their_layout() {
        let pc = ".comment_wrap li.ub-content.dory";
        let mobile = r#"li.comment:has(> .dori-box[id^="reple_dori_txt_"])"#;
        for (host, has_pc, has_mobile) in [
            ("gall.dcinside.com", true, false),
            ("m.dcinside.com", false, true),
            ("app.dcinside.com", false, true),
            ("example.org", false, false),
        ] {
            let selectors = super::cosmetic_selectors_for(&format!("https://{host}/"));
            assert_eq!(selectors.iter().any(|s| s == pc), has_pc, "{host}");
            assert_eq!(selectors.iter().any(|s| s == mobile), has_mobile, "{host}");
        }
    }

    #[test]
    fn custom_rules_match_exact_and_parent_domains() {
        let mut rules = std::collections::HashMap::new();
        rules.insert("gall.dcinside.com".into(), vec![".ad_box".into(), "#side_ad".into()]);
        rules.insert("dcinside.com".into(), vec![".global_ad".into(), ".ad_box".into()]);
        let got = super::custom_selectors_for("https://gall.dcinside.com/board/lists/?id=test", &rules);
        assert_eq!(got, vec![".ad_box", "#side_ad", ".global_ad"]);
        assert!(super::custom_selectors_for("https://example.com/", &rules).is_empty());
    }

    #[test]
    fn filter_mode_switches_to_narrow_youtube_and_off() {
        let empty = HashSet::new();
        assert!(super::desired_filter_mode("https://www.youtube.com/shorts/abc", true, &empty) == super::FilterMode::YouTube);
        assert!(super::desired_filter_mode("https://youtu.be/dQw4w9WgXcQ", true, &empty) == super::FilterMode::YouTube);
        assert!(super::desired_filter_mode("https://www.naver.com/", true, &empty) == super::FilterMode::All);
        assert!(super::desired_filter_mode("https://mail.google.com/mail/u/0/#inbox", true, &empty) == super::FilterMode::Gmail);
        for other in ["https://mail.google.com.example.org/", "https://www.google.com/", "https://accounts.google.com/"] {
            assert!(super::desired_filter_mode(other, true, &empty) == super::FilterMode::All, "{other}");
        }
        assert!(super::desired_filter_mode("https://www.youtube.com/", false, &empty) == super::FilterMode::Off);
        let allow: HashSet<String> = ["youtube.com".into()].into_iter().collect();
        assert!(super::desired_filter_mode("https://www.youtube.com/watch?v=1", true, &allow) == super::FilterMode::Off);
    }
}
