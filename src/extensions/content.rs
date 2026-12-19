//! Manifest scripts run as ordinary page JavaScript. The package's API and
//! storage are never installed in a website. Only explicit sites can opt in.
use std::path::Path;

use serde_json::{Value, json};
use url::Url;

use super::runtime::local_file;
use super::seal::Inventory;
use crate::protocol;

#[derive(Clone, Copy, PartialEq)]
enum When {
    Start,
    End,
    Idle,
}

struct Pattern {
    scheme: String,
    host: String,
    path: String,
}

impl Pattern {
    fn parse(pattern: &str, exclude: bool) -> Option<Self> {
        if pattern.len() > 2048 || pattern.chars().any(char::is_control) {
            return None;
        }
        let pattern = if exclude && pattern == "<all_urls>" { "*://*/*" } else { pattern };
        let (scheme, rest) = pattern.split_once("://")?;
        if !matches!(scheme, "*" | "http" | "https") {
            return None;
        }
        let (name, path) = rest.split_once('/')?;
        let host = name.to_ascii_lowercase();
        if host != "*" || !exclude {
            let base = host.strip_prefix("*.").unwrap_or(&host);
            if base.is_empty() || base.contains('*') || base.ends_with('.') {
                return None;
            }
            let origin = Url::parse(&format!("https://{base}/")).ok()?;
            if origin.host_str() != Some(base) || protocol::is_reserved(&origin) {
                return None;
            }
            // A wildcard may not cover a registry, a shared public suffix
            // (e.g. github.io), an IP range or an unknown suffix.
            if base != host
                && !exclude
                && (origin.domain().is_none()
                    || psl::domain_str(base).is_none()
                    || psl::suffix(base.as_bytes())?.typ().is_none())
            {
                return None;
            }
        }
        Some(Self { scheme: scheme.into(), host, path: path.into() })
    }

    fn matches(&self, url: &Url) -> bool {
        if !matches!(url.scheme(), "http" | "https") || protocol::is_reserved(url) {
            return false;
        }
        if self.scheme != "*" && self.scheme != url.scheme() {
            return false;
        }
        let Some(host) = url.host_str() else { return false };
        if self.host != "*"
            && self.host != host
            && !self
                .host
                .strip_prefix("*.")
                .is_some_and(|base| base == host || host.strip_suffix(base).is_some_and(|prefix| prefix.ends_with('.')))
        {
            return false;
        }
        let path = &url[url::Position::BeforePath..url::Position::AfterQuery];
        glob(&self.path, path.strip_prefix('/').unwrap_or(path))
    }
}

fn glob(pattern: &str, value: &str) -> bool {
    let Some((prefix, rest)) = pattern.split_once('*') else { return pattern == value };
    let Some(mut value) = value.strip_prefix(prefix) else { return false };
    let mut parts = rest.split('*').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return value.ends_with(part);
        }
        let Some((_, next)) = value.split_once(part) else { return false };
        value = next;
    }
    false
}

pub(super) struct Rule {
    include: Vec<Pattern>,
    exclude: Vec<Pattern>,
    js: Vec<String>,
    css: Vec<String>,
    when: When,
}

impl Rule {
    pub(super) fn parse(root: &Path, rule: &Value) -> Option<Self> {
        // Never ignore an unsupported restriction. In particular an
        // unrecognized exclusion must not silently widen a match.
        if ["include_globs", "exclude_globs"].iter().any(|key| rule.get(*key).is_some())
            || rule.get("world").is_some_and(|world| world != "MAIN")
        {
            return None;
        }
        let patterns = |key: &str, exclude: bool| {
            let Some(values) = rule.get(key) else { return Some(vec![]) };
            let values = values.as_array()?;
            if values.len() > 64 {
                return None;
            }
            values.iter().map(|v| Pattern::parse(v.as_str()?, exclude)).collect::<Option<Vec<_>>>()
        };
        let include = patterns("matches", false)?;
        let exclude = patterns("exclude_matches", true)?;
        let files = |key: &str| {
            let Some(files) = rule.get(key) else { return Some(vec![]) };
            let files = files.as_array()?;
            if files.len() > 32 {
                return None;
            }
            files
                .iter()
                .map(|file| {
                    let name = file.as_str()?;
                    local_file(root, name)?;
                    Some(name.to_string())
                })
                .collect::<Option<Vec<_>>>()
        };
        let js = files("js")?;
        let css = files("css")?;
        if include.is_empty() || (js.is_empty() && css.is_empty()) {
            return None;
        }
        let when = match rule.get("run_at").map(Value::as_str) {
            Some(Some("document_start")) => When::Start,
            Some(Some("document_end")) => When::End,
            Some(Some("document_idle")) | None => When::Idle,
            _ => return None,
        };
        Some(Self { include, exclude, js, css, when })
    }

    pub(super) fn sites(&self) -> impl Iterator<Item = String> + '_ {
        self.include.iter().map(|p| format!("{}://{}", p.scheme, p.host))
    }

    pub(super) fn execute(
        &self,
        root: &Path,
        inventory: &Inventory,
        view: &servo::WebView,
        url: &Url,
        head: bool,
        limit: &mut u64,
    ) {
        if !self.include.iter().any(|p| p.matches(url)) || self.exclude.iter().any(|p| p.matches(url)) {
            return;
        }
        if head
            && !self.css.is_empty()
            && let Some(css) = source(root, inventory, &self.css, "\n", limit)
        {
            view.evaluate_javascript(
                &format!(
                    "if (window === top && location.href === {}) {{
                    const style = document.createElement('style');
                    style.textContent = {};
                    document.head?.appendChild(style);
                }}",
                    json!(url.as_str()),
                    json!(css)
                ),
                |_| {},
            );
        }
        if self.js.is_empty() || (self.when == When::Idle) == head {
            return;
        }
        let Some(script) = source(root, inventory, &self.js, "\n;\n", limit) else { return };
        // Treat package bytes as a string until after the location check.
        // This also respects CSP restrictions on dynamic code in the page.
        view.evaluate_javascript(
            &format!(
                "(() => {{
                const run = () => {{
                    if (window === top && location.href === {}) Function({})();
                }};
                if ({} && document.readyState === 'loading') {{
                    document.addEventListener('DOMContentLoaded', run, {{ once: true }});
                }} else run();
            }})()",
                json!(url.as_str()),
                json!(script),
                self.when == When::End
            ),
            |_| {},
        );
    }
}

fn source(root: &Path, inventory: &Inventory, files: &[String], separator: &str, limit: &mut u64) -> Option<String> {
    let mut code = String::new();
    for name in files {
        let bytes = inventory.read(root, name, *limit)?;
        *limit -= bytes.len() as u64;
        code.push_str(std::str::from_utf8(&bytes).ok()?);
        code.push_str(separator);
    }
    Some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_need_explicit_registrable_sites_and_paths() {
        for bad in [
            "<all_urls>",
            "*://*/*",
            "https://*.org/*",
            "https://*.co.uk/*",
            "http://*.github.io/*",
            "http://*.0.0.1/*",
            "https://exa*mple.org/*",
            "https://rub.invalid/*",
            "https://foo.rub-extension.invalid/*",
            "file:///x",
            "https://example.org:80/*",
        ] {
            assert!(Pattern::parse(bad, false).is_none(), "{bad}");
        }
        let rule = Pattern::parse("https://*.example.org/p*ge/*", false).unwrap();
        for url in ["https://example.org/page/a", "https://a.example.org/page/?x=1"] {
            assert!(rule.matches(&Url::parse(url).unwrap()));
        }
        for url in [
            "http://example.org/page/x",
            "https://otherexample.org/page/x",
            "https://example.org/api/",
            "https://example.org//page/foo",
            "https://example.org/#page/foo",
        ] {
            assert!(!rule.matches(&Url::parse(url).unwrap()));
        }
        let exclusion = Pattern::parse("<all_urls>", true).unwrap();
        for url in ["https://rub.invalid/settings", "https://untrusted.rub-extension.invalid/", "file:///x"] {
            assert!(!exclusion.matches(&Url::parse(url).unwrap()));
        }
    }

    #[test]
    fn invalid_exclusions_never_widen_a_rule() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("a.js"), "1").unwrap();
        let mut rule = json!({"matches":["https://example.org/*"],"js":["a.js"],"run_at":"document_end"});
        assert!(Rule::parse(root.path(), &rule).is_some());
        rule["exclude_matches"] = json!(["https://*.example.org/deny/*", false]);
        assert!(Rule::parse(root.path(), &rule).is_none());
        rule["exclude_matches"] = json!([]);
        rule["exclude_globs"] = json!(["*secret*"]);
        assert!(Rule::parse(root.path(), &rule).is_none());
    }
}
