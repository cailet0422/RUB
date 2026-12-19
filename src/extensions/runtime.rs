//! Limited extension host for static package pages and manifest content scripts.
//! Matching happens in Rust and every injection checks the exact document again.
use super::content::Rule;
use super::seal::Inventory;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::rc::{Rc, Weak};

use super::{ExtInfo, ExtState, ext_root, newtab_page, read_manifest};
use crate::engine::WebView;
use crate::{protocol, util};
use serde_json::{Value, json};
use url::Url;

struct Package {
    root: PathBuf,
    manifest: Value,
    rules: Vec<Rule>,
    inventory: Inventory,
    scripts: Weak<servo::UserContentManager>,
}
thread_local! {
    static ENABLED: RefCell<BTreeMap<String, Package>> = RefCell::new(BTreeMap::new());
}

pub(crate) fn extension_id(url: &Url) -> Option<&str> {
    if url.scheme() != "https" || url.port().is_some() || url.password().is_some() || !url.username().is_empty() {
        return None;
    }
    let id = url.host_str()?.strip_suffix(".rub-extension.invalid")?;
    valid_id(id).then_some(id)
}

pub(super) fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// Only package documents receive this manager. A weak cache shares the
/// script between open pages without keeping a Servo instance alive.
pub(crate) fn package_scripts(servo: &servo::Servo, url: &Url) -> Result<Rc<servo::UserContentManager>, String> {
    let id = extension_id(url).ok_or("Invalid extension origin")?;
    ENABLED.with_borrow_mut(|all| {
        let pkg = all.get_mut(id).ok_or("Extension disabled or missing")?;
        if let Some(scripts) = pkg.scripts.upgrade() {
            return Ok(scripts);
        }
        let scripts = Rc::new(servo::UserContentManager::new(servo));
        let language = crate::hooks::ctx()
            .and_then(|ctx| ctx.proto.lang.lock().ok().map(|lang| lang.clone()))
            .unwrap_or_else(|| "en".to_owned());
        let messages = super::locale_messages(&pkg.root, &pkg.manifest, &language, Some(&pkg.inventory));
        let options = pkg
            .manifest
            .pointer("/options_ui/page")
            .or_else(|| pkg.manifest.get("options_page"))
            .and_then(Value::as_str)
            .and_then(|raw| newtab_page(&pkg.root, id, raw));
        let source = format!(
            "{}({}, {}, {}, {}, {})",
            include_str!("api.js"),
            json!(id),
            json!(pkg.manifest.to_string()),
            json!(language),
            json!(messages.to_string()),
            json!(options)
        );
        scripts.add_script(Rc::new(servo::UserScript::new(source, None)));
        pkg.scripts = Rc::downgrade(&scripts);
        Ok(scripts)
    })
}

pub(super) fn asset_path(root: &Path, rel: &Path) -> Option<PathBuf> {
    if rel.as_os_str().is_empty()
        || rel.to_str()?.contains(['\\', ':'])
        || !rel.components().all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    Some(root.join(rel))
}

pub(super) fn local_file(root: &Path, rel: &str) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let path = asset_path(&root, Path::new(rel))?.canonicalize().ok()?;
    (path.starts_with(root) && path.is_file()).then_some(path)
}

pub(crate) fn asset(url: &Url) -> Option<http::Response<Cow<'static, [u8]>>> {
    let id = extension_id(url)?;
    ENABLED.with_borrow(|items| {
        let package = items.get(id)?;
        let name = percent_encoding::percent_decode_str(url.path().strip_prefix('/')?).decode_utf8().ok()?;
        let data = package.inventory.read(&package.root, &name, 16 * 1024 * 1024)?;
        let mime = match util::ext_of(&name).as_str() {
            "xhtml" => "application/xhtml+xml",
            "woff" => "font/woff",
            "ttf" => "font/ttf",
            "otf" => "font/otf",
            ext => util::mime_for(ext),
        };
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

// read_manifest is bounded. Reject unsupported declarations instead of
// broadening a scope when importing or approving an older profile.
fn package(root: &Path, approved: Option<&Inventory>) -> Option<Package> {
    let root = root.canonicalize().ok()?;
    local_file(&root, "manifest.json")?;
    let manifest = if let Some(index) = approved {
        let bytes = index.read(&root, "manifest.json", 256 * 1024)?;
        serde_json::from_str(&util::strip_json_comments(std::str::from_utf8(&bytes).ok()?)).ok()?
    } else {
        read_manifest(&root).ok()?
    };
    if !matches!(manifest["manifest_version"].as_u64(), Some(2 | 3)) {
        return None;
    }
    let raw = manifest["content_scripts"].as_array().map_or(&[][..], Vec::as_slice);
    if raw.len() > 64 {
        return None;
    }
    let rules: Vec<_> = raw.iter().filter_map(|v| Rule::parse(&root, v)).collect();
    let sites: BTreeSet<_> = rules.iter().flat_map(Rule::sites).collect();
    if sites.len() > 16 || sites.iter().map(String::len).sum::<usize>() > 1024 {
        return None;
    }
    Some(Package { root, manifest, rules, inventory: Inventory::default(), scripts: Weak::new() })
}

struct Features {
    sites: BTreeSet<String>,
    ignored: usize,
    popup: bool,
    options: bool,
    newtab: bool,
    storage: bool,
    limited: bool,
}

impl Features {
    fn read(pkg: &Package, item: &ExtInfo, id: &str) -> Self {
        let page = |path: &str| newtab_page(&pkg.root, id, path).is_some();
        let m = &pkg.manifest;
        let sites = pkg.rules.iter().flat_map(Rule::sites).collect();
        let ignored = m["content_scripts"].as_array().map_or(0, Vec::len) - pkg.rules.len();
        let permissions = m["permissions"].as_array().map_or(&[][..], Vec::as_slice);
        let storage = permissions.iter().any(|v| v == "storage");
        let limited = ignored > 0
            || m.get("background").is_some()
            || m.get("host_permissions").is_some()
            || permissions.iter().any(|v| v != "storage");
        Self {
            sites,
            ignored,
            storage,
            limited,
            popup: page(&item.popup),
            options: page(&item.options),
            newtab: page(item.newtab.as_deref().unwrap_or_else(|| super::manifest_newtab(m))),
        }
    }

    fn supported(&self) -> bool {
        self.popup || self.options || self.newtab || !self.sites.is_empty()
    }

    fn summary(&self) -> Value {
        json!({ "sites": self.sites, "popup": self.popup, "options": self.options, "newtab": self.newtab,
                "storage": self.storage, "ignored": self.ignored, "limited": self.limited, "supported": self.supported() })
    }
}

pub(super) fn directory(item: &ExtInfo) -> Option<PathBuf> {
    let root = ext_root().canonicalize().ok()?;
    let path = asset_path(&root, Path::new(&item.dir))?;
    if path.parent()? != root || path.canonicalize().ok()? != path || !path.is_dir() {
        return None;
    }
    Some(path)
}

pub(crate) fn refresh(items: &[ExtInfo], private: bool) -> Vec<ExtState> {
    ENABLED.with_borrow_mut(|all| {
        let mut old = std::mem::take(all);
        if private {
            return vec![];
        }
        items
            .iter()
            .filter_map(|item| {
                if !valid_id(&item.id) || all.contains_key(&item.id) {
                    return None;
                }
                let inventory = if item.enabled && item.servo_approved { Inventory::load(&item.id) } else { None };
                let mut pkg = package(&directory(item)?, inventory.as_ref())?;
                let features = Features::read(&pkg, item, &item.id);
                let enabled = inventory.is_some() && features.supported();
                if let Some(approved) = inventory.filter(|_| enabled) {
                    pkg.inventory = approved;
                    if let Some(prev) =
                        old.remove(&item.id).filter(|p| p.root == pkg.root && p.manifest == pkg.manifest)
                    {
                        pkg.scripts = prev.scripts;
                    }
                    all.insert(item.id.clone(), pkg);
                }
                Some(ExtState { id: item.id.clone(), name: item.name.clone(), enabled, features: features.summary() })
            })
            .collect()
    })
}

pub(super) fn review(root: &Path, info: &mut ExtInfo, inventory: &Inventory, lang: &str) -> Option<Value> {
    if !valid_id(&info.id) {
        return None;
    }
    let pkg = package(root, Some(inventory))?;
    let metadata = super::meta_from(root, &pkg.manifest, lang, inventory);
    info.name = metadata.name;
    info.version = metadata.version;
    info.description = metadata.description;
    info.options = metadata.options;
    info.popup = metadata.popup;
    info.newtab = metadata.newtab;
    info.icon = metadata.icon;
    let features = Features::read(&pkg, info, &info.id);
    features.supported().then(|| features.summary())
}

fn apply(view: &servo::WebView, url: &Url, head: bool) {
    if !matches!(url.scheme(), "http" | "https")
        || protocol::is_reserved(url)
        || view.url().as_ref() != Some(url)
        || url.as_str().len() > 16 * 1024
    {
        return;
    }
    ENABLED.with_borrow(|all| {
        let mut remaining = 2 * 1024 * 1024;
        for pkg in all.values() {
            for rule in &pkg.rules {
                rule.execute(&pkg.root, &pkg.inventory, view, url, head, &mut remaining);
            }
        }
    });
}

pub(crate) fn head_parsed(view: &servo::WebView, url: &Url) {
    apply(view, url, true);
}

pub(crate) fn run_content_scripts(view: &WebView, url: &str) {
    if !view.privileged()
        && let Ok(target) = Url::parse(url)
    {
        apply(view.inner(), &target, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_identity_is_an_exact_reserved_origin() {
        let id = "a".repeat(32);
        let host = format!("{id}.rub-extension.invalid");
        assert_eq!(extension_id(&Url::parse(&format!("https://{host}/file")).unwrap()), Some(id.as_str()));
        for bad in [
            format!("http://{host}"),
            format!("https://{host}:8443"),
            format!("https://extra.{host}"),
            format!("https://{host}.example.org"),
            format!("https://user@{host}"),
            "https://short.rub-extension.invalid".into(),
            "https://rub.invalid".into(),
        ] {
            assert!(extension_id(&Url::parse(&bad).unwrap()).is_none(), "{bad}");
        }
    }

    #[test]
    fn approval_binds_manifest_and_localized_name_to_the_checked_files() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let manifest = root.join("manifest.json");
        let locale = root.join("_locales/en/messages.json");
        std::fs::create_dir_all(locale.parent().unwrap()).unwrap();
        std::fs::write(&locale, r#"{"name":{"message":"Test name"}}"#).unwrap();
        std::fs::write(&manifest, r#"{"manifest_version":3,"name":"__MSG_name__","options_page":"options.html","permissions":["storage","tabs"]}"#).unwrap();
        std::fs::write(root.join("options.html"), "").unwrap();
        let mut item = ExtInfo { id: "a".repeat(32), ..Default::default() };
        let inventory = Inventory::scan(&root).unwrap();
        let features = review(&root, &mut item, &inventory, "en").unwrap();
        assert_eq!(item.name, "Test name");
        assert!(features["options"] == true && features["storage"] == true && features["limited"] == true);
        std::fs::write(&locale, r#"{"name":{"message":"Different text"}}"#).unwrap();
        review(&root, &mut item, &inventory, "en").unwrap();
        assert_eq!(item.name, "__MSG_name__");
        std::fs::write(&manifest, r#"{"manifest_version":3,"options_page":"options.html"}"#).unwrap();
        assert!(review(&root, &mut item, &inventory, "en").is_none());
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
