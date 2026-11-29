use std::cell::{Cell, LazyCell, RefCell};
use std::collections::HashSet;
use std::io::Read;
use std::rc::Rc;

use adblock::Engine;
use adblock::lists::{FilterSet, ParseOptions, RuleTypes};
use adblock::request::Request;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::WebResourceRequestedEventHandler;
use windows::Win32::System::Com::IStream;
use windows::core::{Interface, w};
use wry::{WebView, WebViewExtWindows};

use crate::hooks::{Proxy, pwstr_get, run};
use crate::protocol;

fn load_engine() -> Option<Engine> {
    let compressed = include_bytes!("../assets/adblock/easylist.txt.gz");
    let mut rules = String::new();
    flate2::read::GzDecoder::new(&compressed[..]).read_to_string(&mut rules).ok()?;
    let mut set = FilterSet::new(false);
    set.add_filter_list(rules, ParseOptions { rule_types: RuleTypes::NetworkOnly, ..ParseOptions::default() });
    Some(Engine::new_with_filter_set(set))
}

thread_local! {
    static ENGINE: LazyCell<Option<Engine>> = LazyCell::new(load_engine);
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

fn blocked(url: &str, source: &str, kind: &str, method: &str) -> bool {
    let Ok(request) = Request::new(url, source, kind, method) else { return false };
    ENGINE.with(|engine| engine.as_ref().is_some_and(|e| e.check_network_request(&request).should_block()))
}

pub fn attach(wv: &WebView, tab: u64, proxy: Proxy, enabled: Rc<Cell<bool>>, allowlist: Rc<RefCell<HashSet<String>>>) {
    let core = wv.webview();
    let environment = wv.environment();
    unsafe {
        let filter = w!("http*://*");
        let context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
        let result = if let Ok(core22) = core.cast::<ICoreWebView2_22>() {
            core22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                filter, context, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )
        } else {
            core.AddWebResourceRequestedFilter(filter, context)
        };
        if result.is_err() {
            return;
        }
        let _ = core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                if !enabled.get() {
                    return Ok(());
                }
                let (Some(sender), Some(args)) = (sender, args) else { return Ok(()) };
                let page_url = pwstr_get(|out| sender.Source(out));
                if let Ok(parsed) = url::Url::parse(&page_url) {
                    if let Some(host) = parsed.host_str() {
                        if is_allowlisted(&allowlist.borrow(), host) {
                            return Ok(());
                        }
                    }
                }
                let request = args.Request()?;
                let uri = pwstr_get(|out| request.Uri(out));
                if protocol::is_internal(&uri) || !(uri.starts_with("https://") || uri.starts_with("http://")) {
                    return Ok(());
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
                let source = if referer.is_empty() { page_url } else { referer };
                let method = pwstr_get(|out| request.Method(out));
                if blocked(&uri, &source, kind, &method) {
                    let response = environment.CreateWebResourceResponse(
                        None::<&IStream>, 403, w!("Blocked by RUB"),
                        w!("Content-Type: text/plain\r\nCache-Control: no-store"),
                    )?;
                    args.SetResponse(&response)?;
                    run(&proxy, move |app| app.on_tab_ad_blocked(tab));
                }
                Ok(())
            })),
            &mut 0,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use super::{blocked, is_allowlisted, normalize_host};

    #[test]
    fn bundled_easylist_blocks_ad_requests() {
        let site = "https://example.org/";
        assert!(blocked("https://securepubads.g.doubleclick.net/tag/js/gpt.js", site, "script", "GET"));
        assert!(blocked("http://127.0.0.1:12345/pagead/conversion.js", site, "script", "GET"));
        assert!(!blocked("https://cdn.example.org/images/cover.png", site, "image", "GET"));
    }

    #[test]
    fn adblock_allowlist_matches_exact_and_subdomains() {
        let set: HashSet<String> = [normalize_host("Example.ORG.")].into_iter().collect();
        assert!(is_allowlisted(&set, "example.org"));
        assert!(is_allowlisted(&set, "shop.example.org"));
        assert!(!is_allowlisted(&set, "notexample.org"));
    }
}
