//! Installed Windows web apps. The webview keeps using the browser's site storage.

use std::time::Duration;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::{
    app::App,
    hooks::{WinKind, run},
    icon, protocol, setup, util,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WebApp {
    pub id: String,
    pub name: String,
    pub start: String,
    scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    desktop_shortcut: Option<String>,
    #[serde(default)]
    standalone_shortcuts: bool,
}

impl WebApp {
    fn app_id(&self) -> String {
        format!("RUB.WebApp.{}", self.id)
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }

    fn icon_png(&self, size: u8) -> Option<Vec<u8>> {
        if !valid_id(&self.id) {
            return None;
        }
        let path = util::data_dir()
            .join("web-app-icons")
            .join(format!("{}.ico", self.id));
        if fs::metadata(&path).ok()?.len() > 2 * 1024 * 1024 {
            return None;
        }
        let bytes = fs::read(path).ok()?;
        if !bytes.starts_with(&[0, 0, 1, 0]) {
            return None;
        }
        let count = u16::from_le_bytes(bytes.get(4..6)?.try_into().ok()?);
        let entry = bytes
            .get(6..)?
            .chunks_exact(16)
            .take(count as usize)
            .find(|entry| entry[0] == size && entry[1] == size)?;
        let length = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
        let png = bytes.get(offset..offset.checked_add(length)?)?;
        let width = u32::from_be_bytes(png.get(16..20)?.try_into().ok()?);
        let height = u32::from_be_bytes(png.get(20..24)?.try_into().ok()?);
        (png.starts_with(b"\x89PNG\r\n\x1a\n") && width == u32::from(size) && height == width)
            .then(|| png.to_vec())
    }

    pub fn window_icon(&self) -> Option<winit::window::Icon> {
        let bytes = self.icon_png(64)?;
        let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
            .ok()?
            .into_rgba8();
        let (width, height) = img.dimensions();
        winit::window::Icon::from_rgba(img.into_raw(), width, height).ok()
    }

    pub fn title_icon(&self) -> Option<String> {
        Some(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(self.icon_png(24)?)
        ))
    }

    pub fn apply_window_identity(&self, hwnd: isize) {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        use windows::Win32::UI::Shell::PropertiesSystem::{
            IPropertyStore, SHGetPropertyStoreForWindow,
        };
        let initialized_here = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
        let store: windows::core::Result<IPropertyStore> =
            unsafe { SHGetPropertyStoreForWindow(HWND(hwnd as *mut _)) };
        let result = store.and_then(|store| setup::set_app_identity(&store, &self.app_id()));
        if initialized_here {
            unsafe { CoUninitialize() };
        }
        if let Err(error) = result {
            util::log(|| format!("web app taskbar identity failed: {error}"));
        }
    }
}

#[derive(Deserialize)]
struct Page {
    address: String,
    title: String,
    manifest: String,
}

fn eligible(address: &str) -> Option<Url> {
    let url = Url::parse(address).ok()?;
    let secure = url.scheme() == "https"
        || (url.scheme() == "http"
            && match url.host()? {
                url::Host::Ipv4(ip) => ip.is_loopback(),
                url::Host::Ipv6(ip) => ip.is_loopback(),
                url::Host::Domain(host) => host == "localhost",
            });
    (secure
        && url.username().is_empty()
        && url.password().is_none()
        && !protocol::is_internal(address))
    .then_some(url)
}

fn same_origin(base: &Url, address: &str) -> Option<Url> {
    let joined = base.join(address).ok()?;
    (joined.origin() == base.origin())
        .then(|| eligible(joined.as_str()))
        .flatten()
}

fn lookup(dir: &Path) -> Vec<WebApp> {
    load(dir).unwrap_or_default()
}

fn read_if_present(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn load(dir: &Path) -> io::Result<Vec<WebApp>> {
    match read_if_present(&dir.join("web-apps.json"))? {
        Some(bytes) => Ok(serde_json::from_slice(&bytes)?),
        None => Ok(Vec::new()),
    }
}

fn save(dir: &Path, apps: &[WebApp]) -> std::io::Result<()> {
    util::write_atomic(
        &dir.join("web-apps.json"),
        &serde_json::to_vec_pretty(apps)?,
    )
}

pub fn for_page(dir: &Path, address: &str) -> Option<WebApp> {
    lookup(dir)
        .into_iter()
        .filter(|app| valid_id(&app.id) && in_scope(&app.scope, address))
        .max_by_key(|app| app.scope.len())
}

pub fn in_scope(scope: &str, address: &str) -> bool {
    let (Some(scope), Some(page)) = (eligible(scope), eligible(address)) else {
        return false;
    };
    page.origin() == scope.origin() && page.path().starts_with(scope.path())
}

fn valid_id(id: &str) -> bool {
    id.len() == 24 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn launch(id: &str) -> Option<WebApp> {
    if !valid_id(id) {
        return None;
    }
    let dir = util::data_dir();
    lookup(&dir)
        .into_iter()
        .find(|app| app.id == id && eligible(&app.start).is_some())
        .map(|app| ensure_shell_shortcuts(&dir, app))
}

pub fn ensure_shell_shortcuts(dir: &Path, app: WebApp) -> WebApp {
    if app.standalone_shortcuts {
        return app;
    }
    install(dir, app.clone(), None).unwrap_or_else(|error| {
        util::log(|| format!("could not refresh existing web app shortcuts: {error}"));
        app
    })
}

const ICON_LIMIT: usize = 1024 * 1024;

fn fetch(agent: &ureq::Agent, url: &Url, limit: u64) -> Option<Vec<u8>> {
    let mut response = agent.get(url.as_str()).call().ok()?;
    if !response.status().is_success() {
        return None;
    }
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .ok()
}

fn manifest_icon(agent: &ureq::Agent, manifest_url: &Url, manifest: &Value) -> Option<Vec<u8>> {
    let icons = manifest.get("icons")?.as_array()?;
    let (address, _) = icons
        .iter()
        .filter_map(|entry| {
            let address = same_origin(manifest_url, entry.get("src")?.as_str()?)?;
            if entry
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|mime| !matches!(mime, "" | "image/png" | "image/jpeg"))
            {
                return None;
            }
            let size = entry
                .get("sizes")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .split_ascii_whitespace()
                .filter_map(|size| size.split_once('x'))
                .filter_map(|(w, h)| Some(w.parse::<u32>().ok()?.min(h.parse().ok()?)))
                .filter(|&size| size <= 2048)
                .max()
                .unwrap_or(0);
            Some((address, size.min(512)))
        })
        .max_by_key(|(_, size)| *size)?;
    icon::web_app_ico(&fetch(agent, &address, ICON_LIMIT as u64)?)
}

fn metadata(page: Page, address: Url, favicon: Option<&str>) -> (WebApp, Option<Vec<u8>>) {
    let manifest_url = (!page.manifest.is_empty())
        .then(|| same_origin(&address, &page.manifest))
        .flatten();
    // Same-origin fetches use bounded bodies and no browser credentials or redirects.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .middleware(crate::http_policy::route)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(7)))
        .build()
        .into();
    let manifest = manifest_url
        .as_ref()
        .and_then(|url| fetch(&agent, url, 256 * 1024))
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .unwrap_or_default();
    let artwork = manifest_url
        .as_ref()
        .and_then(|url| manifest_icon(&agent, url, &manifest))
        .or_else(|| {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(favicon?)
                .ok()?;
            icon::web_app_ico(&bytes)
        });
    let base = manifest_url.as_ref().unwrap_or(&address);
    let relative = |key: &str| {
        manifest
            .get(key)
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .and_then(|value| same_origin(base, value))
    };
    let mut start = relative("start_url").unwrap_or_else(|| address.clone());
    start.set_fragment(None);
    let scope = relative("scope")
        .filter(|scope| start.path().starts_with(scope.path()))
        .or_else(|| start.join(".").ok())
        .unwrap_or_else(|| start.clone());
    let id_candidate = manifest
        .get("id")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty());
    let mut id = id_candidate
        .and_then(|value| {
            start
                .join("/")
                .ok()
                .and_then(|root| same_origin(&root, value))
        })
        .unwrap_or_else(|| start.clone());
    id.set_fragment(None);
    let hash = format!("{:x}", Sha256::digest(id.as_str()));
    let name = [
        manifest.get("name").and_then(Value::as_str),
        manifest.get("short_name").and_then(Value::as_str),
        Some(page.title.as_str()),
        start.host_str(),
    ]
    .into_iter()
    .flatten()
    .map(str::trim)
    .find(|value| !value.is_empty())
    .unwrap_or("RUB Web App")
    .chars()
    .filter(|ch| !ch.is_control())
    .take(80)
    .collect();
    let app = WebApp {
        id: hash[..24].to_owned(),
        name,
        start: start.into(),
        scope: scope.into(),
        desktop_shortcut: None,
        standalone_shortcuts: false,
    };
    (app, artwork)
}

fn private_shortcuts() -> bool {
    std::env::var_os("RUB_DATA_DIR").is_some() || util::is_portable()
}

fn start_menu_link(dir: &Path, app: &WebApp) -> io::Result<PathBuf> {
    let folder = if private_shortcuts() {
        dir.join("web-app-shortcuts")
    } else {
        dirs::data_dir()
            .ok_or_else(|| std::io::Error::other("Windows Start Menu location is unavailable"))?
            .join("Microsoft/Windows/Start Menu/Programs/RUB Web Apps")
    };
    if !valid_id(&app.id) {
        return Err(std::io::Error::other("Invalid app registry ID"));
    }
    // The ID is part of the filename so different sites with the same title remain separate.
    let safe_name = util::sanitize_filename(&app.name);
    Ok(folder.join(format!("{safe_name} ({}).lnk", &app.id[..8])))
}

fn desktop_dir(dir: &Path) -> io::Result<PathBuf> {
    if private_shortcuts() {
        return Ok(dir.join("web-app-desktop"));
    }
    dirs::desktop_dir().ok_or_else(|| io::Error::other("Windows Desktop location is unavailable"))
}

fn desktop_names(app: &WebApp) -> [String; 3] {
    let mut name = util::sanitize_filename(&app.name);
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || (stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem[3..].chars().count() == 1
        && stem[3..]
            .chars()
            .all(|ch| ch.is_ascii_digit() || matches!(ch, '¹' | '²' | '³'))
    {
        name = format!("RUB {name}");
    }
    [
        format!("{name}.lnk"),
        format!("{name} (RUB).lnk"),
        format!("{name} (RUB {}).lnk", &app.id[..8]),
    ]
}

fn desktop_link(dir: &Path, app: &WebApp, arguments: &str) -> io::Result<(String, PathBuf)> {
    let desktop = desktop_dir(dir)?;
    let names = desktop_names(app);
    let previously_used = app
        .desktop_shortcut
        .as_ref()
        .filter(|name| names.contains(name));
    for name in previously_used.into_iter().chain(names.iter()) {
        let path = desktop.join(name);
        if !path.try_exists()? || setup::shortcut_has_arguments(&path, arguments) {
            return Ok((name.clone(), path));
        }
    }
    Err(io::Error::other(
        "The desktop shortcut names are already in use",
    ))
}

fn delete_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn update_files(paths: &[&Path], update: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    let previous = paths
        .iter()
        .map(|path| read_if_present(path))
        .collect::<io::Result<Vec<_>>>()?;
    if let Err(error) = update() {
        for (path, old) in paths.iter().zip(previous) {
            let result = match old {
                Some(bytes) => util::write_atomic(path, &bytes),
                None => delete_file(path),
            };
            if let Err(error) = result {
                util::log(|| format!("web app shortcut rollback failed: {error}"));
            }
        }
        return Err(error);
    }
    Ok(())
}

fn install(dir: &Path, mut app: WebApp, artwork: Option<Vec<u8>>) -> io::Result<WebApp> {
    let mut apps = load(dir)?;
    let existing = apps.iter().position(|entry| entry.id == app.id);
    if let Some(index) = existing {
        app.name.clone_from(&apps[index].name);
        app.desktop_shortcut
            .clone_from(&apps[index].desktop_shortcut);
    }
    let start_link = start_menu_link(dir, &app)?;
    let arguments = format!("--web-app={}", app.id);
    let (desktop_name, desktop_link) = desktop_link(dir, &app, &arguments)?;
    app.desktop_shortcut = Some(desktop_name);
    app.standalone_shortcuts = true;
    if let Some(index) = existing {
        apps[index] = app.clone();
    } else {
        apps.push(app.clone());
    }
    let exe = crate::util::app_exe()?;
    let icon_path = dir.join("web-app-icons").join(format!("{}.ico", app.id));
    update_files(&[&start_link, &desktop_link, &icon_path], || {
        if let Some(icon) = artwork {
            util::write_atomic(&icon_path, &icon)?;
        }
        let icon_path = if icon_path.is_file() {
            &icon_path
        } else {
            &exe
        };
        for link in [&start_link, &desktop_link] {
            setup::make_shortcut(link, &exe, &arguments, &app.name, icon_path, &app.app_id())
                .map_err(|error| io::Error::other(error.to_string()))?;
        }
        save(dir, &apps)
    })?;
    Ok(app)
}

fn remove(dir: &Path, app: &WebApp) -> io::Result<()> {
    let start_link = start_menu_link(dir, app)?;
    let icon_path = dir.join("web-app-icons").join(format!("{}.ico", app.id));
    let mut paths: Vec<&Path> = vec![&start_link, &icon_path];
    let desktop_path;
    if let Some(name) = app
        .desktop_shortcut
        .as_ref()
        .filter(|name| desktop_names(app).contains(name))
    {
        desktop_path = desktop_dir(dir)?.join(name);
        if setup::shortcut_has_arguments(&desktop_path, &format!("--web-app={}", app.id)) {
            paths.push(&desktop_path);
        }
    }
    let mut remaining = load(dir)?;
    remaining.retain(|entry| entry.id != app.id);
    update_files(&paths, || {
        for path in &paths {
            delete_file(path)?;
        }
        save(dir, &remaining)
    })
}

impl App {
    pub fn web_app_menu(&self) -> Value {
        let Some(tab) = self.tab(self.active()) else {
            return Value::Null;
        };
        if eligible(&tab.url).is_none() || self.kind_of_tab(tab.id) == WinKind::Incognito {
            return Value::Null;
        }
        json!({"installed": for_page(&self.store.dir, &tab.url).is_some()})
    }

    pub fn install_active_web_app(&mut self) {
        let id = self.active();
        if self.kind_of_tab(id) == WinKind::Incognito {
            return;
        }
        let Some(tab) = self.tab(id) else { return };
        let (Some(address), Some(view)) = (eligible(&tab.url), &tab.wv) else {
            return;
        };
        let favicon = tab
            .favicon
            .strip_prefix("data:image/png;base64,")
            .filter(|value| value.len() <= ICON_LIMIT.div_ceil(3) * 4)
            .map(str::to_owned);
        let repair_id = for_page(&self.store.dir, &tab.url).map(|app| app.id);
        let proxy = self.proxy.clone();
        let _ = view.evaluate_script_with_callback(
            "({address:location.href,title:document.title,manifest:document.querySelector('link[rel~=manifest]')?.href || ''})",
            move |result| {
                let Some(page) = (result.len() <= 32_768).then(|| serde_json::from_str::<Page>(&result).ok()).flatten() else { return };
                if eligible(&page.address).is_none_or(|url| url != address) { return; }
                let address = address.clone();
                let proxy = proxy.clone();
                let favicon = favicon.clone();
                let repair_id = repair_id.clone();
                std::thread::spawn(move || {
                    let (mut web_app, icon) = metadata(page, address, favicon.as_deref());
                    run(&proxy, move |app| {
                        if let Some(id) = &repair_id {
                            let Some(registered) = lookup(&app.store.dir).into_iter().find(|entry| &entry.id == id) else { return; };
                            web_app = registered;
                        }
                        match install(&app.store.dir, web_app, icon) {
                            Ok(_) if repair_id.is_some() => app.toast("info", json!({"text":"m_webapp_shortcuts_done"})),
                            Ok(installed) => app.request_web_app(installed),
                            Err(error) => {
                                eprintln!("[web app] {error}");
                                app.toast("info", json!({"text":"m_webapp_failed"}));
                            }
                        }
                    });
                });
            },
        );
    }

    pub fn existing_web_app_action(&mut self, delete: bool) {
        if self.kind_of_tab(self.active()) == WinKind::Incognito {
            return;
        }
        let app = self
            .tab(self.active())
            .and_then(|tab| for_page(&self.store.dir, &tab.url));
        if let Some(app) = app {
            if delete {
                let key = if remove(&self.store.dir, &app).is_ok() {
                    "m_webapp_removed"
                } else {
                    "m_webapp_failed"
                };
                self.toast("info", json!({"text":key}));
            } else if eligible(&app.start).is_some() {
                self.request_web_app(app);
            }
        }
    }
}
