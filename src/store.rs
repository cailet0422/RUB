//! Persistent state: settings, bookmarks, downloads, history, session, extensions.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::util::{self, now_ms};

fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save<T: Serialize>(path: &Path, v: &T) {
    if let Ok(s) = serde_json::to_vec_pretty(v) {
        let _ = util::write_atomic(path, &s);
    }
}

/// Compact JSON for large files nobody edits by hand (history, session, downloads).
fn save_compact<T: Serialize>(path: &Path, v: &T) {
    if let Ok(s) = serde_json::to_vec(v) {
        let _ = util::write_atomic(path, &s);
    }
}

// ---------------------------------------------------------------- settings

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub language: String,
    pub theme: String,
    pub force_dark_web: bool,
    #[serde(alias = "adblock_enabled")]
    pub ad_blocking: bool,
    #[serde(alias = "adblock_exceptions")]
    pub adblock_allowlist: Vec<String>,
    pub adblock_custom_rules: HashMap<String, Vec<String>>,
    pub translate_engine: String,
    pub translate_target: String,
    pub deepl_api_key: String,
    pub papago_client_id: String,
    pub papago_client_secret: String,
    pub translate_always: Vec<String>,
    pub mouse_gestures: bool,
    pub search_engine: String,
    pub custom_search: String,
    pub search_suggest: bool,
    pub startup: String,
    pub home_url: String,
    pub show_bookmark_bar: bool,
    pub download_dir: String,
    pub ask_download: bool,
    pub auto_sort_downloads: bool,
    pub tab_sleep_minutes: u32,
    pub tab_discard_minutes: u32,
    pub tab_sleep_on_pressure: bool,
    pub tab_keep_awake_sites: Vec<String>,
    pub capture_dir: String,
    pub capture_copy: bool,
    pub ytdlp_path: String,
    /// Empty = find ffmpeg automatically.
    pub ffmpeg_path: String,
    /// GPU rendering (needs a restart to change).
    pub hw_accel: bool,
    pub webrtc_data_channels: bool,
    /// Network proxy mode: system | direct | manual | pac (needs a restart to change).
    pub proxy_mode: String,
    /// Manual proxy protocol: http | https | socks5 | socks4.
    pub proxy_scheme: String,
    pub proxy_host: String,
    pub proxy_port: String,
    pub proxy_pac_url: String,
    pub proxy_bypass: String,
    /// Stable WebView2 toolbar order. Servo keeps its own order in ExtRegistry.
    pub pinned_extensions: Vec<String>,
    pub newtab: Value,
    pub pw_offer_save: bool,
    pub pw_autofill: bool,
    pub auto_update: bool,
    pub update_channel: String,
    /// Asked once whether RUB should become the default browser.
    pub default_asked: bool,
    /// Browser theme customization (colors, tab shape, density, font...).
    pub ui: Value,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            language: "ko".into(),
            theme: "system".into(),
            force_dark_web: false,
            ad_blocking: true,
            adblock_allowlist: vec![],
            adblock_custom_rules: HashMap::new(),
            translate_engine: "google".into(),
            translate_target: String::new(),
            deepl_api_key: String::new(),
            papago_client_id: String::new(),
            papago_client_secret: String::new(),
            translate_always: vec![],
            mouse_gestures: true,
            search_engine: "google".into(),
            custom_search: String::new(),
            search_suggest: true,
            startup: "newtab".into(),
            home_url: "rub://newtab".into(),
            show_bookmark_bar: true,
            download_dir: String::new(),
            ask_download: false,
            auto_sort_downloads: false,
            tab_sleep_minutes: 10,
            tab_discard_minutes: 60,
            tab_sleep_on_pressure: true,
            tab_keep_awake_sites: vec![],
            capture_dir: String::new(),
            capture_copy: true,
            ytdlp_path: String::new(),
            ffmpeg_path: String::new(),
            hw_accel: true,
            webrtc_data_channels: false,
            proxy_mode: "system".into(),
            proxy_scheme: "http".into(),
            proxy_host: String::new(),
            proxy_port: String::new(),
            proxy_pac_url: String::new(),
            proxy_bypass: "localhost;127.0.0.1;<local>".into(),
            pinned_extensions: vec![],
            newtab: Value::Null,
            pw_offer_save: true,
            pw_autofill: true,
            auto_update: true,
            update_channel: crate::updater::default_channel(),
            default_asked: false,
            ui: Value::Null,
        }
    }
}

impl Settings {
    /// Construct a proxy authority without accepting paths or credentials
    /// from a previously imported profile.
    pub fn proxy_url(&self) -> Option<String> {
        if self.proxy_mode != "manual" { return None; }
        let scheme = match self.proxy_scheme.as_str() {
            "http" | "https" | "socks5" | "socks4" => self.proxy_scheme.as_str(),
            _ => return None,
        };
        let host = self.proxy_host.trim();
        let host = host.strip_prefix(&format!("{scheme}://")).unwrap_or(host);
        let host = host.trim_end_matches('/');
        let port: u16 = self.proxy_port.trim().parse().ok()?;
        if port == 0 || host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()
            || matches!(c, '/' | '\\' | ';' | '@' | '#' | '?' | '"' | '\'')) { return None; }
        let host = if host.contains(':') {
            let ip: std::net::Ipv6Addr = host.trim_start_matches('[').trim_end_matches(']').parse().ok()?;
            format!("[{ip}]")
        } else {
            url::Host::parse(host).ok()?.to_string()
        };
        Some(format!("{scheme}://{host}:{port}"))
    }

    pub fn proxy_exceptions(&self) -> String {
        let mut items = vec!["rub.invalid", "localhost", "127.0.0.1", "::1"];
        for item in self.proxy_bypass.split([';', ',', '\n']).map(str::trim) {
            if !item.is_empty() && !item.chars().any(|c| c.is_control() || c.is_whitespace())
                && !items.iter().any(|s| s.eq_ignore_ascii_case(item)) {
                items.push(item);
            }
        }
        items.join(",")
    }

    /// (tab strip, toolbar, bookmark bar) heights for the chosen density.
    pub fn heights(&self) -> (f64, f64, f64) {
        match self.ui.get("density").and_then(Value::as_str) {
            Some("compact") => (34.0, 38.0, 26.0),
            Some("comfortable") => (44.0, 50.0, 32.0),
            _ => (40.0, 44.0, 30.0),
        }
    }
    pub fn ui_str(&self, key: &str) -> Option<String> {
        self.ui.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from)
    }
    pub fn download_dir(&self) -> PathBuf {
        if !self.download_dir.trim().is_empty() {
            return PathBuf::from(self.download_dir.trim());
        }
        dirs::download_dir().unwrap_or_else(|| util::data_dir().join("Downloads"))
    }
    pub fn capture_dir(&self) -> PathBuf {
        if !self.capture_dir.trim().is_empty() {
            return PathBuf::from(self.capture_dir.trim());
        }
        dirs::picture_dir()
            .unwrap_or_else(|| util::data_dir())
            .join("RUB Captures")
    }
    pub fn search_url(&self, q: &str) -> String {
        let e = util::url_encode(q);
        let tpl = match self.search_engine.as_str() {
            "naver" => "https://search.naver.com/search.naver?query=%s",
            "duckduckgo" => "https://duckduckgo.com/?q=%s",
            "bing" => "https://www.bing.com/search?q=%s",
            "daum" => "https://search.daum.net/search?q=%s",
            "brave" => "https://search.brave.com/search?q=%s",
            "ecosia" => "https://www.ecosia.org/search?q=%s",
            "yahoojp" => "https://search.yahoo.co.jp/search?p=%s",
            "custom" if self.custom_search.contains("%s") => self.custom_search.as_str(),
            _ => "https://www.google.com/search?q=%s",
        };
        tpl.replace("%s", &e)
    }
}

// ---------------------------------------------------------------- bookmarks

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct BmNode {
    pub id: u64,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub children: Vec<BmNode>,
    #[serde(default)]
    pub added: u64,
}

impl BmNode {
    pub fn folder(id: u64, title: &str) -> Self {
        BmNode { id, kind: "folder".into(), title: title.into(), added: now_ms(), ..Default::default() }
    }
    fn find(&self, id: u64) -> Option<&BmNode> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(id))
    }
    fn find_mut(&mut self, id: u64) -> Option<&mut BmNode> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter_mut().find_map(|c| c.find_mut(id))
    }
    fn remove(&mut self, id: u64) -> Option<BmNode> {
        if let Some(i) = self.children.iter().position(|c| c.id == id) {
            return Some(self.children.remove(i));
        }
        self.children.iter_mut().find_map(|c| c.remove(id))
    }
    fn find_url(&self, url: &str) -> Option<&BmNode> {
        if self.kind == "url" && self.url == url {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find_url(url))
    }
    fn parent_of(&self, id: u64) -> Option<u64> {
        if self.children.iter().any(|c| c.id == id) {
            return Some(self.id);
        }
        self.children.iter().find_map(|c| c.parent_of(id))
    }
    fn contains(&self, id: u64) -> bool {
        self.find(id).is_some()
    }
    fn collect_urls<'a>(&'a self, out: &mut Vec<&'a BmNode>) {
        if self.kind == "url" {
            out.push(self);
        }
        for c in &self.children {
            c.collect_urls(out);
        }
    }
    fn max_id(&self) -> u64 {
        self.children.iter().map(|c| c.max_id()).max().unwrap_or(0).max(self.id)
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Bookmarks {
    pub next_id: u64,
    pub bar: BmNode,
    pub other: BmNode,
}

impl Default for Bookmarks {
    fn default() -> Self {
        Bookmarks { next_id: 10, bar: BmNode::folder(1, "북마크바"), other: BmNode::folder(2, "기타 북마크") }
    }
}

impl Bookmarks {
    fn alloc(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
    pub fn get(&self, id: u64) -> Option<&BmNode> {
        self.bar.find(id).or_else(|| self.other.find(id))
    }
    fn get_mut(&mut self, id: u64) -> Option<&mut BmNode> {
        if self.bar.contains(id) { self.bar.find_mut(id) } else { self.other.find_mut(id) }
    }
    pub fn find_url(&self, url: &str) -> Option<&BmNode> {
        self.bar.find_url(url).or_else(|| self.other.find_url(url))
    }
    pub fn parent_of(&self, id: u64) -> Option<u64> {
        self.bar.parent_of(id).or_else(|| self.other.parent_of(id))
    }
    pub fn add(&mut self, parent: u64, index: Option<usize>, kind: &str, title: &str, url: &str) -> Option<u64> {
        let id = self.alloc();
        let node = BmNode {
            id,
            kind: kind.into(),
            title: title.into(),
            url: if kind == "url" { url.into() } else { String::new() },
            children: vec![],
            added: now_ms(),
        };
        let p = self.get_mut(parent)?;
        if p.kind != "folder" {
            return None;
        }
        let i = index.unwrap_or(p.children.len()).min(p.children.len());
        p.children.insert(i, node);
        Some(id)
    }
    pub fn update(&mut self, id: u64, title: Option<&str>, url: Option<&str>) -> bool {
        if let Some(n) = self.get_mut(id) {
            if let Some(t) = title {
                n.title = t.into();
            }
            if let Some(u) = url {
                if n.kind == "url" {
                    n.url = u.into();
                }
            }
            return true;
        }
        false
    }
    pub fn remove(&mut self, id: u64) -> bool {
        if id <= 2 {
            return false;
        }
        self.bar.remove(id).is_some() || self.other.remove(id).is_some()
    }
    pub fn move_to(&mut self, id: u64, parent: u64, index: usize) -> bool {
        if id <= 2 || id == parent {
            return false;
        }
        // Refuse to move a folder into itself.
        if let Some(n) = self.get(id) {
            if n.find(parent).is_some() {
                return false;
            }
        } else {
            return false;
        }
        let Some(p) = self.get(parent) else { return false };
        if p.kind != "folder" {
            return false;
        }
        let old_parent = self.parent_of(id);
        let old_index = old_parent
            .and_then(|op| self.get(op))
            .and_then(|op| op.children.iter().position(|c| c.id == id));
        let Some(node) = (if self.bar.contains(id) { self.bar.remove(id) } else { self.other.remove(id) }) else {
            return false;
        };
        let mut index = index;
        if old_parent == Some(parent) {
            if let Some(oi) = old_index {
                if oi < index {
                    index -= 1;
                }
            }
        }
        let p = self.get_mut(parent).unwrap();
        let i = index.min(p.children.len());
        p.children.insert(i, node);
        true
    }
}

#[derive(Clone, Default)]
pub struct ImportedBookmarks {
    pub bar: Vec<BmNode>,
    pub other: Vec<BmNode>,
    pub count: usize,
}

impl Bookmarks {
    pub fn has_any(&self) -> bool {
        !self.bar.children.is_empty() || !self.other.children.is_empty()
    }

    pub fn apply_import(&mut self, mut imported: ImportedBookmarks, replace: bool) {
        fn assign_ids(bookmarks: &mut Bookmarks, nodes: &mut [BmNode]) {
            for node in nodes {
                node.id = bookmarks.alloc();
                assign_ids(bookmarks, &mut node.children);
            }
        }
        assign_ids(self, &mut imported.bar);
        assign_ids(self, &mut imported.other);
        if replace {
            self.bar.children = imported.bar;
            self.other.children = imported.other;
        } else {
            self.bar.children.extend(imported.bar);
            self.other.children.extend(imported.other);
        }
    }

    pub fn parse_chromium(json: &Value) -> ImportedBookmarks {
        fn conv(v: &Value, count: &mut usize) -> Option<BmNode> {
            let kind = v.get("type")?.as_str()?;
            let title = v.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            if kind == "url" {
                *count += 1;
                Some(BmNode {
                    id: 0,
                    kind: "url".into(),
                    title,
                    url: v.get("url").and_then(Value::as_str).unwrap_or("").to_string(),
                    children: vec![],
                    added: now_ms(),
                })
            } else {
                let mut f = BmNode::folder(0, &title);
                if let Some(ch) = v.get("children").and_then(Value::as_array) {
                    for c in ch {
                        if let Some(n) = conv(c, count) {
                            f.children.push(n);
                        }
                    }
                }
                Some(f)
            }
        }
        let mut count = 0;
        let mut bar = Vec::new();
        let mut other = Vec::new();
        if let Some(roots) = json.get("roots").and_then(Value::as_object) {
            if let Some(r) = roots.get("bookmark_bar") {
                if let Some(n) = conv(r, &mut count) {
                    bar.extend(n.children);
                }
            }
            for key in ["other", "synced"] {
                if let Some(r) = roots.get(key) {
                    if let Some(n) = conv(r, &mut count) {
                        other.extend(n.children);
                    }
                }
            }
        }
        if bar.is_empty() && !other.is_empty() {
            bar = std::mem::take(&mut other);
        }
        ImportedBookmarks { bar, other, count }
    }
}

impl Bookmarks {
    pub fn all_urls(&self) -> Vec<&BmNode> {
        let mut v = vec![];
        self.bar.collect_urls(&mut v);
        self.other.collect_urls(&mut v);
        v
    }
    pub fn fix_ids(&mut self) {
        let m = self.bar.max_id().max(self.other.max_id());
        if self.next_id <= m {
            self.next_id = m + 1;
        }
    }
}

// ---------------------------------------------------------------- downloads

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct DlItem {
    pub id: u64,
    pub url: String,
    pub path: String,
    pub filename: String,
    pub mime: String,
    pub total: i64,
    pub received: i64,
    /// progress | done | failed | canceled | paused
    pub state: String,
    pub started: u64,
    pub finished: u64,
    pub category: String,
    pub labels: Vec<String>,
    /// web | video | hls | ytdlp | capture
    pub source: String,
    pub page: String,
    pub error: String,
    pub starred: bool,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Label {
    pub name: String,
    pub color: String,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Downloads {
    pub next_id: u64,
    pub items: Vec<DlItem>,
    pub labels: Vec<Label>,
}

impl Default for Downloads {
    fn default() -> Self {
        Downloads {
            next_id: 1,
            items: vec![],
            labels: vec![
                Label { name: "중요".into(), color: "#e5484d".into() },
                Label { name: "업무".into(), color: "#3e63dd".into() },
                Label { name: "공부".into(), color: "#30a46c".into() },
                Label { name: "캡처".into(), color: "#8e4ec6".into() },
            ],
        }
    }
}

impl Downloads {
    pub fn add(&mut self, mut it: DlItem) -> u64 {
        self.next_id += 1;
        it.id = self.next_id;
        if it.started == 0 {
            it.started = now_ms();
        }
        let id = it.id;
        self.items.push(it);
        if self.items.len() > 3000 {
            let n = self.items.len() - 3000;
            self.items.drain(0..n);
        }
        id
    }
    pub fn get_mut(&mut self, id: u64) -> Option<&mut DlItem> {
        self.items.iter_mut().find(|i| i.id == id)
    }
    pub fn get(&self, id: u64) -> Option<&DlItem> {
        self.items.iter().find(|i| i.id == id)
    }
    pub fn ensure_label(&mut self, name: &str, color: &str) {
        if !self.labels.iter().any(|l| l.name == name) {
            self.labels.push(Label { name: name.into(), color: color.into() });
        }
    }
}

// ---------------------------------------------------------------- history

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct HistEntry {
    pub url: String,
    pub title: String,
    pub visits: u32,
    pub last: u64,
}

#[derive(Serialize, Deserialize, Default)]
pub struct History {
    pub entries: Vec<HistEntry>,
}

impl History {
    pub fn visit(&mut self, url: &str, title: &str) {
        if let Some(e) = self.entries.iter_mut().rev().find(|e| e.url == url) {
            e.visits += 1;
            e.last = now_ms();
            if !title.is_empty() {
                e.title = title.into();
            }
            return;
        }
        self.entries.push(HistEntry { url: url.into(), title: title.into(), visits: 1, last: now_ms() });
        if self.entries.len() > 6000 {
            self.entries.sort_by_key(|e| e.last);
            let n = self.entries.len() - 5000;
            self.entries.drain(0..n);
        }
    }
    pub fn set_title(&mut self, url: &str, title: &str) {
        if let Some(e) = self.entries.iter_mut().rev().find(|e| e.url == url) {
            e.title = title.into();
        }
    }
}

// ---------------------------------------------------------------- session & extensions

#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
#[serde(default)]
pub struct SessionTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
}

impl SessionTab {
    /// Object URLs expire with their owner. A data URL can contain an entire
    /// private document. Neither belongs in a session or recently closed list.
    pub(crate) fn restorable(url: &str) -> bool {
        let url = url.trim_start_matches(|ch: char| ch <= ' ');
        !url.is_empty() && url.len() <= 16 * 1024 &&
            !url.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("blob:") || p.eq_ignore_ascii_case("data:"))
    }

    fn filter_restorable(tabs: &mut Vec<Self>, active: &mut usize) {
        let before = tabs.iter().take(*active).filter(|t| Self::restorable(&t.url)).count();
        tabs.retain(|t| Self::restorable(&t.url));
        *active = before.min(tabs.len().saturating_sub(1));
    }
}

#[cfg(test)]
#[test]
fn restored_sessions_skip_generated_content_and_keep_the_active_tab() {
    let mut tabs: Vec<_> = ["https://one.example/", "BLOB:https://one.example/123",
        " data:text/plain,secret", "https://two.example/", "rub://newtab"]
        .into_iter().map(|url| SessionTab { url: url.into(), ..Default::default() }).collect();
    let mut active = 3;
    SessionTab::filter_restorable(&mut tabs, &mut active);
    assert_eq!(tabs.len(), 3);
    assert_eq!(tabs[active].url, "https://two.example/");
    assert!(!SessionTab::restorable(&"a".repeat(16 * 1024 + 1)));
    assert!(SessionTab::restorable("https://one.example/?source=blob:test"));
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
#[serde(default)]
pub struct SessionWin {
    pub tabs: Vec<SessionTab>,
    pub active: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
    pub has_pos: bool,
}

#[derive(Serialize, Deserialize, Clone)]
pub enum ClosedItem {
    Tab {
        tab: SessionTab,
        kind: crate::hooks::WinKind,
        #[serde(default)]
        index: Option<usize>,
    },
    Window {
        window: SessionWin,
        kind: crate::hooks::WinKind,
        last: bool,
    },
}

impl ClosedItem {
    pub fn tabs(&self) -> &[SessionTab] {
        match self {
            Self::Tab { tab, .. } => std::slice::from_ref(tab),
            Self::Window { window, .. } => &window.tabs,
        }
    }
}

#[cfg(test)]
#[test]
fn closed_windows_and_tabs_keep_their_restore_order_after_serialization() {
    use crate::hooks::WinKind;
    let tab = |url: &str| SessionTab { url: url.to_string(), title: String::new(), pinned: false };
    let window = SessionWin {
        tabs: vec![tab("https://example.org/first"), tab("https://example.org/second")],
        active: 1,
        ..Default::default()
    };
    let items = [
        ClosedItem::Window { window: window.clone(), kind: WinKind::Normal, last: true },
        ClosedItem::Tab { tab: tab("https://example.org/recent"), kind: WinKind::Mobile, index: Some(2) },
    ];
    let bytes = serde_json::to_vec(&items).unwrap();
    let mut reopened: Vec<ClosedItem> = serde_json::from_slice(&bytes).unwrap();
    assert!(matches!(reopened.pop(), Some(ClosedItem::Tab { kind: WinKind::Mobile, index: Some(2), .. })));
    assert!(matches!(reopened.pop(), Some(ClosedItem::Window { window: restored, kind: WinKind::Normal, last: true })
        if restored == window));
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Session {
    // legacy single-window fields
    pub tabs: Vec<SessionTab>,
    pub active: usize,
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
    pub windows: Vec<SessionWin>,
}

impl Session {
    pub fn windows(&self) -> Vec<SessionWin> {
        if !self.windows.is_empty() {
            return self.windows.clone();
        }
        vec![SessionWin {
            tabs: self.tabs.clone(),
            active: self.active,
            width: self.width,
            height: self.height,
            maximized: self.maximized,
            ..Default::default()
        }]
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct ExtInfo {
    /// Packages from older profiles require approval before running in Servo.
    pub servo_approved: bool,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    /// chrome | firefox | local
    pub source: String,
    pub store_id: String,
    /// Folder name under the owning engine's package root.
    pub dir: String,
    pub popup: String,
    pub options: String,
    /// None for registrations written before RUB recorded new-tab overrides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub newtab: Option<String>,
    pub icon: String,
    pub enabled: bool,
    pub installed: u64,
    pub converted: bool,
}

#[derive(Serialize, Deserialize, Default)]
pub struct ExtRegistry {
    pub items: Vec<ExtInfo>,
    #[serde(default)]
    pub pinned: Vec<String>,
}

// ---------------------------------------------------------------- store

pub struct Store {
    pub dir: PathBuf,
    pub settings: Settings,
    pub bookmarks: Bookmarks,
    pub downloads: Downloads,
    pub history: History,
    pub site_zoom: HashMap<String, f64>,
    pub exts: ExtRegistry,
    pub vault: crate::passwords::Vault,
    pub history_dirty: bool,
    pub downloads_dirty: bool,
}

impl Store {
    pub fn open() -> Store {
        let dir = util::data_dir();
        let mut bookmarks: Bookmarks = load(&dir.join("bookmarks.json"));
        bookmarks.fix_ids();
        let mut downloads: Downloads = load(&dir.join("downloads.json"));
        let mut downloads_dirty = false;
        for it in downloads.items.iter_mut() {
            if (it.state == "progress" || (it.state == "failed" && it.error == "interrupted" && it.finished == 0)) &&
                it.source == "web" && it.total > 0 && it.started > 0 && Path::new(&it.path).is_absolute() {
                if let Ok(file) = std::fs::metadata(&it.path) {
                    let modified = file.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok());
                    if let Some(modified) = modified.filter(|time| time.as_millis() >= u128::from(it.started)) {
                        if file.is_file() && file.len() == it.total as u64 {
                            it.state = "done".into();
                            it.received = it.total;
                            it.finished = modified.as_millis() as u64;
                            it.error.clear();
                            downloads_dirty = true;
                            continue;
                        }
                    }
                }
            }
            if it.state == "progress" || it.state == "paused" {
                it.state = "failed".into();
                it.error = "interrupted".into();
                downloads_dirty = true;
            }
        }
        let settings: Settings = load(&dir.join("settings.json"));
        let exts = crate::extensions::profile::open(&dir, &settings.pinned_extensions);
        Store {
            settings,
            bookmarks,
            downloads,
            history: load(&dir.join("history.json")),
            site_zoom: load(&dir.join("zoom.json")),
            exts,
            vault: load(&dir.join("passwords.json")),
            dir,
            history_dirty: false,
            downloads_dirty,
        }
    }
    pub fn save_settings(&self) {
        save(&self.dir.join("settings.json"), &self.settings);
    }
    pub fn save_site_zoom(&self) {
        save_compact(&self.dir.join("zoom.json"), &self.site_zoom);
    }
    pub fn save_bookmarks(&self) {
        save(&self.dir.join("bookmarks.json"), &self.bookmarks);
    }
    pub fn commit_bookmark_import(&mut self, bookmarks: Bookmarks) -> std::io::Result<()> {
        let json = serde_json::to_vec_pretty(&bookmarks)?;
        util::write_atomic(&self.dir.join("bookmarks.json"), &json)?;
        self.bookmarks = bookmarks;
        Ok(())
    }
    pub fn save_downloads(&mut self) {
        save_compact(&self.dir.join("downloads.json"), &self.downloads);
        self.downloads_dirty = false;
    }
    pub fn save_history(&mut self) {
        save_compact(&self.dir.join("history.json"), &self.history);
        self.history_dirty = false;
    }
    pub fn save_vault(&self) {
        save(&self.dir.join("passwords.json"), &self.vault);
    }
    pub fn save_exts(&self) {
        let _ = crate::extensions::profile::save(&self.dir, &self.exts);
    }
    pub fn load_session(&self) -> Session {
        let mut session: Session = load(&self.dir.join("session.json"));
        SessionTab::filter_restorable(&mut session.tabs, &mut session.active);
        for window in &mut session.windows {
            SessionTab::filter_restorable(&mut window.tabs, &mut window.active);
        }
        session
    }
    pub fn save_session(&self, s: &Session) {
        save_compact(&self.dir.join("session.json"), s);
    }
    pub fn load_closed(&self) -> Vec<ClosedItem> {
        let mut items: Vec<ClosedItem> = load(&self.dir.join("recently-closed.json"));
        items.retain_mut(|item| match item {
            ClosedItem::Tab { tab, .. } => SessionTab::restorable(&tab.url),
            ClosedItem::Window { window, .. } => {
                SessionTab::filter_restorable(&mut window.tabs, &mut window.active);
                !window.tabs.is_empty()
            }
        });
        items
    }
    pub fn save_closed(&self, items: &[ClosedItem]) {
        save_compact(&self.dir.join("recently-closed.json"), &items);
    }
    pub fn flush(&mut self) {
        if self.history_dirty {
            self.save_history();
        }
        if self.downloads_dirty {
            self.save_downloads();
        }
    }
}

#[cfg(test)]
mod bookmark_import_tests {
    use super::{BmNode, Bookmarks, ImportedBookmarks};

    #[test]
    fn bookmark_import_replace_and_append_behave_correctly() {
        let mut bm = Bookmarks::default();
        assert!(!bm.has_any());
        bm.add(1, None, "url", "Existing", "https://existing.example/");
        assert!(bm.has_any());

        let incoming = ImportedBookmarks {
            bar: vec![BmNode { kind: "url".into(), title: "Imported".into(), url: "https://imported.example/".into(), ..Default::default() }],
            other: vec![],
            count: 1,
        };
        bm.apply_import(incoming.clone(), false);
        assert_eq!(bm.bar.children.len(), 2);
        assert_eq!(bm.bar.children[0].title, "Existing");
        assert_eq!(bm.bar.children[1].title, "Imported");

        bm.apply_import(incoming, true);
        assert_eq!(bm.bar.children.len(), 1);
        assert_eq!(bm.bar.children[0].title, "Imported");
    }

    #[test]
    fn validates_proxy_authority_and_bypass_list() {
        let mut s = super::Settings::default();
        assert!(s.proxy_url().is_none());
        s.proxy_mode = "manual".into();
        s.proxy_scheme = "socks5".into();
        s.proxy_host = "127.0.0.1".into();
        s.proxy_port = "1080".into();
        s.proxy_bypass = "example.local, *.corp".into();
        assert_eq!(s.proxy_url().as_deref(), Some("socks5://127.0.0.1:1080"));
        assert!(s.proxy_exceptions().contains("rub.invalid"));
        assert!(s.proxy_exceptions().contains("example.local,*.corp"));
        s.proxy_host = "::1".into();
        assert_eq!(s.proxy_url().as_deref(), Some("socks5://[::1]:1080"));
        for invalid in ["", "bad/path", "user@host", "example.org:80", "host;unsafe"] {
            s.proxy_host = invalid.into();
            assert!(s.proxy_url().is_none());
        }
        s.proxy_host = "localhost".into();
        for invalid in ["0", "x", "99999"] {
            s.proxy_port = invalid.into();
            assert!(s.proxy_url().is_none());
        }
    }
}
