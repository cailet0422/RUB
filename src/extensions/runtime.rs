//! Limited extension host for static package pages and manifest content scripts.
//! Matching happens in Rust and every injection checks the exact document again.
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};
use url::Url;
use crate::engine::WebView;
use crate::{protocol, util};
use super::{ExtInfo, ExtState, ext_root, id_from_key, newtab_page, read_manifest};

struct Package {
    root: PathBuf,
    manifest: Value,
}
thread_local! {
    static ENABLED: RefCell<HashMap<String, Package>> = RefCell::new(HashMap::new());
}

pub(crate) fn extension_id(url: &Url) -> Option<&str> {
    if url.scheme() != "https" || url.port().is_some() || url.password().is_some() || !url.username().is_empty() {
        return None;
    }
    let id = url.host_str()?.strip_suffix(".rub-extension.invalid")?;
    (id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))).then_some(id)
}

pub(super) fn asset_path(root: &Path, rel: &Path) -> Option<PathBuf> {
    if rel.as_os_str().is_empty() || rel.to_str()?.contains(['\\', ':']) ||
        !rel.components().all(|part| matches!(part, Component::Normal(_))) { return None }
    Some(root.join(rel))
}

fn local_file(root: &Path, rel: &str) -> Option<PathBuf> {
    let path = asset_path(root, Path::new(rel))?.canonicalize().ok()?;
    (path.starts_with(root) && path.is_file()).then_some(path)
}

pub(crate) fn asset(url: &Url) -> Option<http::Response<Cow<'static, [u8]>>> {
    let id = extension_id(url)?;
    ENABLED.with_borrow(|items| {
        let package = items.get(id)?;
        let name = percent_encoding::percent_decode_str(url.path().strip_prefix('/')?).decode_utf8().ok()?;
        let path = local_file(&package.root, &name)?;
        if path.metadata().ok()?.len() > 16 * 1024 * 1024 { return None }
        let mime = util::mime_for(&util::ext_of(&name));
        let data = std::fs::read(path).ok()?;
        http::Response::builder()
            .header("Content-Type", mime)
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .header("Cross-Origin-Resource-Policy", "same-origin")
            .header("Content-Security-Policy",
               "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; object-src 'none'; frame-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'")
            .body(Cow::Owned(data)).ok()
    })
}

pub(super) fn page(e: &ExtInfo, path: &str) -> Option<String> {
    ENABLED.with_borrow(|all| newtab_page(&all.get(&e.id)?.root, &e.id, path))
}

pub(crate) fn refresh(items: &[ExtInfo], private: bool) -> Vec<ExtState> {
    ENABLED.with_borrow_mut(|all| {
        all.clear();
        if private || items.is_empty() { return vec![] }
        let Ok(root) = ext_root().canonicalize() else { return vec![] };
        items.iter().filter_map(|e| {
            let dir = asset_path(&root, Path::new(&e.dir))?.canonicalize().ok()?;
            if dir.parent() != Some(&root) || !dir.is_dir() { return None }
            local_file(&dir, "manifest.json")?;
            let manifest = read_manifest(&dir).ok()?;
            let enabled = e.enabled && e.servo_approved;
            if enabled {
                all.insert(e.id.clone(), Package {root: dir, manifest});
            }
            Some(ExtState {id:e.id.clone(), name:e.name.clone(), enabled})
        }).collect()
    })
}

pub(super) fn approve(item: &ExtInfo, lang: &str, private: bool) -> bool {
    if private { return false }
    let text = match lang {
        "ko" => "이 확장은 일치하는 웹페이지의 내용을 읽고 수정할 수 있습니다. 서명을 확인하지 않았습니다. 신뢰하는 파일만 허용하세요. 백그라운드 작업과 브라우저 전용 API는 지원하지 않습니다.",
        "ja" => "この拡張機能は対象ページを読み書きできます。署名は未確認です。信頼する場合のみ許可してください。バックグラウンドとブラウザ固有 API は非対応です。",
        _ => "This extension can read and change matching pages. Its signature has not been verified. Allow only packages you trust. Background tasks and browser-specific APIs are unavailable.",
    };
    let name: String = item.name.chars().filter(|c| !c.is_control()).take(96).collect();
    rfd::MessageDialog::new().set_title("RUB · Extensions").set_description(format!("{name}\n\n{text}"))
        .set_buttons(rfd::MessageButtons::YesNo).set_level(rfd::MessageLevel::Warning)
        .show() == rfd::MessageDialogResult::Yes
}

pub(super) fn validate_install(dir: &Path, info: &ExtInfo, lang: &str, private: bool) -> Result<String, String> {
    let manifest = read_manifest(dir)?;
    if info.popup.is_empty() && info.options.is_empty() && info.newtab.as_deref().unwrap_or_default().is_empty() &&
        manifest.get("content_scripts").and_then(Value::as_array).is_none_or(Vec::is_empty) {
        return Err("No supported extension pages or content scripts".into());
    }
    if !approve(info, lang, private) { return Err("cancel".into()); }
    Ok(super::chrome_id_from(&info.store_id).unwrap_or_else(|| id_from_key(info.dir.as_bytes())))
}

// Restricted WebExtension match patterns. Unknown schemes, wildcards in the
// middle of a hostname, unsupported include globs, and private origins fail closed.
fn matches_url(url: &Url, pattern: &str) -> bool {
    if !matches!(url.scheme(), "https" | "http") || protocol::is_reserved(url) { return false }
    if pattern == "<all_urls>" { return true; }
    let Some((scheme, rest)) = pattern.split_once("://") else { return false };
    if scheme != "*" && scheme != url.scheme() { return false; }
    let Some((name, path)) = rest.split_once('/') else { return false };
    let Some(host) = url.host_str() else { return false; };
    if name != "*" && name != host && !name.strip_prefix("*.").is_some_and(|base|
        base == host || host.strip_suffix(base).is_some_and(|p| p.ends_with('.'))) { return false }
    let value = &url[url::Position::BeforePath..url::Position::AfterQuery];
    glob(path, value.trim_start_matches('/'))
}

fn glob(pattern: &str, value: &str) -> bool {
    let Some((prefix, rest)) = pattern.split_once('*') else { return pattern == value; };
    let Some(mut value) = value.strip_prefix(prefix) else { return false; };
    let mut parts = rest.split('*').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() { return value.ends_with(part) }
        let Some((_, next)) = value.split_once(part) else { return false };
        value = next;
    }
    false
}

pub(crate) fn run_content_scripts(view: &WebView, url: &str) {
    let Ok(target) = Url::parse(url) else { return; };
    if view.privileged() || protocol::is_reserved(&target) { return; }
    ENABLED.with_borrow(|all| {
        let mut remaining = 4 * 1024 * 1024;
        for pkg in all.values() {
            let Some(rules) = pkg.manifest["content_scripts"].as_array() else { continue; };
            for rule in rules {
                let matches = |key: &str| rule[key].as_array().is_some_and(|values|
                    values.iter().filter_map(Value::as_str).any(|pattern| matches_url(&target, pattern)));
                if !matches("matches") || matches("exclude_matches") ||
                    rule.get("include_globs").is_some() || rule.get("exclude_globs").is_some() { continue; }
                for key in ["css", "js"] {
                    let Some(files) = rule[key].as_array() else { continue; };
                    let mut script = String::new();
                    for name in files.iter().filter_map(Value::as_str) {
                        let Some(path) = local_file(&pkg.root, name) else { continue };
                        if !path.metadata().is_ok_and(|m| m.len() <= remaining) { continue; }
                        let Ok(content) = std::fs::read_to_string(path) else { continue; };
                        remaining = remaining.saturating_sub(content.len() as u64);
                        if key == "css" {
                            script.push_str(&format!("{{const el=document.createElement('style');el.textContent={}; document.head?.appendChild(el);}}\n", json!(content)));
                        } else {
                            script.push_str(&content);
                            script.push_str("\n;\n");
                        }
                    }
                    if !script.is_empty() {
                        view.evaluate_script(&format!("if (location.href === {}) {{ (()=>{{\n{script}\n}})(); }}", json!(url)));
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_patterns_do_not_match_unrelated_hosts_or_internal_pages() {
        let rule = "https://*.example.org/p*ge/*";
        for s in ["https://example.org/page/a", "https://a.example.org/page/"] {
            assert!(matches_url(&Url::parse(s).unwrap(), rule));
        }
        for s in ["http://example.org/page/x", "https://otherexample.org/page/x", "https://example.org/api/"] {
            assert!(!matches_url(&Url::parse(s).unwrap(), rule));
        }
        for s in ["https://rub.invalid/settings", "https://test.rub-extension.invalid/", "file:///etc/passwd"] {
            assert!(!matches_url(&Url::parse(s).unwrap(), "<all_urls>"));
        }
    }

    #[test]
    fn package_paths_stay_in_the_package() {
        let root = Path::new("package");
        assert!(asset_path(root, Path::new("images/logo.png")).is_some());
        for bad in ["", "/root", "C:/Windows/file", "../secrets", "a/../../x", "foo\\bar"] {
            assert!(asset_path(root, Path::new(bad)).is_none());
        }
    }
}
