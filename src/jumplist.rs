//! Taskbar jump list: frequent pages, recently closed tabs and window tasks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use windows::Win32::Storage::EnhancedStorage::PKEY_Title;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemAlloc};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink};
use windows::core::{HSTRING, Interface, PWSTR};

use crate::app::App;
use crate::protocol::ProtoCtx;
use crate::util;

pub fn aumid() -> String {
    if std::env::var_os("RUB_DATA_DIR").is_some() { "RUB.Browser.Test".into() } else { "RUB.Browser".into() }
}

#[derive(Clone)]
struct Item {
    title: String,
    args: String,
    desc: String,
    host: String,
    icon: Option<PathBuf>,
}

struct Plan {
    exe: PathBuf,
    icons: PathBuf,
    frequent: Vec<Item>,
    closed: Vec<Item>,
    tasks: Vec<Item>,
    labels: (String, String),
    proto: Arc<ProtoCtx>,
}

fn labels(lang: &str) -> [&'static str; 5] {
    match lang {
        "en" => ["Frequent", "Recently closed", "New window", "New incognito window", "New mobile window"],
        "ja" => ["よく見るページ", "最近閉じたタブ", "新しいウィンドウ", "新しいシークレットウィンドウ", "新しいモバイルウィンドウ"],
        _ => ["자주 방문한 페이지", "최근에 닫은 탭", "새 창", "새 시크릿 창", "새 모바일 창"],
    }
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "%22"))
}

fn plan(app: &App) -> Plan {
    let lang = app.store.settings.language.as_str();
    let l = labels(lang);
    // Frequent sites: visits summed per host, best page per host.
    let mut by_host: HashMap<String, (u32, &crate::store::HistEntry)> = HashMap::new();
    for e in &app.store.history.entries {
        if !e.url.starts_with("http") {
            continue;
        }
        let h = util::host_of(&e.url);
        if h.is_empty() {
            continue;
        }
        let ent = by_host.entry(h).or_insert((0, e));
        ent.0 += e.visits;
        if e.visits > ent.1.visits {
            ent.1 = e;
        }
    }
    let mut hosts: Vec<(String, (u32, &crate::store::HistEntry))> = by_host.into_iter().collect();
    hosts.sort_by(|a, b| b.1.0.cmp(&a.1.0));
    let frequent = hosts
        .iter()
        .take(5)
        .map(|(h, (_, e))| Item {
            title: if e.title.trim().is_empty() { h.clone() } else { e.title.clone() },
            args: quote(&e.url),
            desc: e.url.clone(),
            host: h.clone(),
            icon: None,
        })
        .collect();
    let mut seen = std::collections::HashSet::new();
    let closed = app
        .closed
        .iter()
        .rev()
        .filter(|t| t.url.starts_with("http") && seen.insert(t.url.clone()))
        .take(4)
        .map(|t| Item {
            title: if t.title.trim().is_empty() { t.url.clone() } else { t.title.clone() },
            args: quote(&t.url),
            desc: t.url.clone(),
            host: util::host_of(&t.url),
            icon: None,
        })
        .collect();
    let icons = app.store.dir.join("icons");
    let task = |title: &str, args: &str, icon: &str| Item {
        title: title.into(),
        args: args.into(),
        desc: title.into(),
        host: String::new(),
        icon: Some(icons.join(icon)),
    };
    let tasks = vec![
        task(l[2], "--new-window", "rub.ico"),
        task(l[3], "--incognito", "incognito.ico"),
        task(l[4], "--mobile", "mobile.ico"),
    ];
    Plan {
        exe: std::env::current_exe().unwrap_or_default(),
        icons,
        frequent,
        closed,
        tasks,
        labels: (l[0].into(), l[1].into()),
        proto: app.proto.clone(),
    }
}

/// Rebuild the jump list in the background.
pub fn update(app: &App) {
    let p = plan(app);
    std::thread::spawn(move || {
        if let Err(e) = commit(p) {
            eprintln!("[jumplist] {e}");
        } else if cfg!(debug_assertions) {
            eprintln!("[jumplist] updated");
        }
    });
}

/// Rebuild synchronously (used while shutting down).
pub fn update_now(app: &App) {
    let p = plan(app);
    let _ = std::thread::spawn(move || commit(p)).join();
}

fn pv_str(s: &str) -> PROPVARIANT {
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    let mut pv = PROPVARIANT::default();
    unsafe {
        let p = CoTaskMemAlloc(w.len() * 2) as *mut u16;
        if p.is_null() {
            return pv;
        }
        std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
        let inner = &mut *pv.Anonymous.Anonymous;
        inner.vt = VT_LPWSTR;
        inner.Anonymous.pwszVal = PWSTR(p);
    }
    pv
}

/// PNG data wrapped in an .ico container.
fn png_to_ico(png: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut o = Vec::with_capacity(png.len() + 22);
    o.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    o.push(if w >= 256 { 0 } else { w as u8 });
    o.push(if h >= 256 { 0 } else { h as u8 });
    o.extend_from_slice(&[0, 0, 1, 0, 32, 0]);
    o.extend_from_slice(&(png.len() as u32).to_le_bytes());
    o.extend_from_slice(&22u32.to_le_bytes());
    o.extend_from_slice(png);
    o
}

pub fn write_ico_rgba(path: &Path, rgba: Vec<u8>, size: u32) {
    let Some(img) = image::RgbaImage::from_raw(size, size, rgba) else { return };
    let mut png = std::io::Cursor::new(Vec::new());
    if img.write_to(&mut png, image::ImageFormat::Png).is_ok() {
        let _ = util::write_atomic(path, &png_to_ico(&png.into_inner(), size, size));
    }
}

fn site_icon(p: &Plan, host: &str) -> Option<PathBuf> {
    if host.is_empty() {
        return None;
    }
    let safe: String = host.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-').collect();
    let out = p.icons.join("sites").join(format!("{safe}.ico"));
    if out.is_file() {
        return Some(out);
    }
    let bytes = crate::protocol::favicon_bytes(&p.proto, &safe)?;
    let ico = if bytes.starts_with(&[0, 0, 1, 0]) {
        bytes
    } else {
        let img = image::load_from_memory(&bytes).ok()?;
        let img = img.resize_exact(32, 32, image::imageops::FilterType::Lanczos3).to_rgba8();
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).ok()?;
        png_to_ico(&png.into_inner(), 32, 32)
    };
    util::write_atomic(&out, &ico).ok()?;
    Some(out)
}

fn link(exe: &Path, it: &Item) -> windows::core::Result<IShellLinkW> {
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(exe.as_os_str()))?;
        l.SetArguments(&HSTRING::from(it.args.as_str()))?;
        l.SetDescription(&HSTRING::from(it.desc.chars().take(250).collect::<String>()))?;
        match &it.icon {
            Some(i) if i.is_file() => l.SetIconLocation(&HSTRING::from(i.as_os_str()), 0)?,
            _ => l.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0)?,
        }
        let ps: IPropertyStore = l.cast()?;
        let pv = pv_str(&it.title.chars().take(120).collect::<String>());
        ps.SetValue(&PKEY_Title, &pv)?;
        ps.Commit()?;
        Ok(l)
    }
}

fn commit(mut p: Plan) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let _ = std::fs::create_dir_all(p.icons.join("sites"));
    crate::icon::ensure_icon_files(&p.icons);
    let fallback = p.icons.join("rub.ico");
    for list in [&mut p.frequent, &mut p.closed] {
        for it in list.iter_mut() {
            it.icon = Some(site_icon_or(&p.icons, &p.proto, &it.host).unwrap_or(fallback.clone()));
        }
    }
    unsafe {
        let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        list.SetAppID(&HSTRING::from(aumid()))?;
        let mut slots = 0u32;
        let removed: IObjectArray = list.BeginList(&mut slots)?;
        // Items the user removed from the list must not come back.
        let mut removed_args = std::collections::HashSet::new();
        let n = removed.GetCount().unwrap_or(0);
        for i in 0..n {
            if let Ok(l) = removed.GetAt::<IShellLinkW>(i) {
                let mut buf = [0u16; 2048];
                if l.GetArguments(&mut buf).is_ok() {
                    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
                    removed_args.insert(String::from_utf16_lossy(&buf[..len]));
                }
            }
        }
        for (label, items) in [(&p.labels.0, &p.frequent), (&p.labels.1, &p.closed)] {
            let col: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
            let mut added = 0;
            for it in items.iter().filter(|it| !removed_args.contains(&it.args)) {
                if let Ok(l) = link(&p.exe, it) {
                    if col.AddObject(&l).is_ok() {
                        added += 1;
                    }
                }
            }
            if added > 0 {
                let arr: IObjectArray = col.cast()?;
                let _ = list.AppendCategory(&HSTRING::from(label.as_str()), &arr);
            }
        }
        let tasks: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        for it in &p.tasks {
            if let Ok(l) = link(&p.exe, it) {
                let _ = tasks.AddObject(&l);
            }
        }
        let arr: IObjectArray = tasks.cast()?;
        list.AddUserTasks(&arr)?;
        list.CommitList()?;
    }
    Ok(())
}

fn site_icon_or(icons: &Path, proto: &Arc<ProtoCtx>, host: &str) -> Option<PathBuf> {
    let p = Plan {
        exe: PathBuf::new(),
        icons: icons.to_path_buf(),
        frequent: vec![],
        closed: vec![],
        tasks: vec![],
        labels: (String::new(), String::new()),
        proto: proto.clone(),
    };
    site_icon(&p, host)
}
