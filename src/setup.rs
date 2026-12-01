//! Installer and uninstaller (Windows).
//!
//! The installer is rub.exe itself: a copy whose file name contains "setup"
//! (the release asset `RUB-Setup-....exe`) or one started with `--install`
//! opens the setup window and copies itself to `<folder>\rub.exe`.
//! `rub.exe --uninstall` (Apps & features) removes it again.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile, STGM_READ};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_YESNO, MESSAGEBOX_STYLE, MessageBoxW,
};
use windows::core::{HSTRING, Interface};
use wry::{WebContext, WebViewBuilder, WebViewBuilderExtWindows};

use crate::{defaultbrowser, reg, updater, util};

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RUB";
const APP_NAME: &str = "RUB";

pub enum Mode {
    Install,
    Uninstall,
}

pub fn mode(args: &[String]) -> Option<Mode> {
    let flags = args.iter().take_while(|a| a.as_str() != "--single-argument");
    if flags.clone().any(|a| a == "--uninstall") {
        return Some(Mode::Uninstall);
    }
    if flags.clone().any(|a| a == "--install") {
        return Some(Mode::Install);
    }
    let name = std::env::current_exe().ok()?.file_name()?.to_string_lossy().to_ascii_lowercase();
    name.contains("setup").then_some(Mode::Install)
}

pub fn run(mode: Mode, args: &[String]) {
    match mode {
        Mode::Install => installer(),
        // --quiet: no questions (keeps user data unless --wipe-data is given too).
        Mode::Uninstall => {
            let flags = args.iter().take_while(|a| a.as_str() != "--single-argument");
            uninstall(flags.clone().any(|a| a == "--quiet"), flags.clone().any(|a| a == "--wipe-data"));
        }
    }
}

// ------------------------------------------------------------------ strings

fn lang() -> &'static str {
    // The installed profile's language, else the Windows display language.
    let saved = std::fs::read_to_string(profile_dir().join("settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("language").and_then(Value::as_str).map(String::from));
    let l = saved.unwrap_or_else(|| {
        let mut buf = [0u16; 85];
        let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut buf) };
        String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1)])
    });
    match l.get(..2).unwrap_or("") {
        "en" => "en",
        "ja" => "ja",
        _ => "ko",
    }
}

fn tr(key: &str) -> &'static str {
    let l = lang();
    let pick = |ko: &'static str, en: &'static str, ja: &'static str| match l {
        "en" => en,
        "ja" => ja,
        _ => ko,
    };
    match key {
        "u_confirm" => pick("RUB을 제거할까요?", "Uninstall RUB?", "RUBをアンインストールしますか?"),
        "u_running" => pick(
            "RUB이 실행 중이에요. 모든 RUB 창을 닫은 뒤 다시 시도하세요.",
            "RUB is running. Close every RUB window and try again.",
            "RUBが実行中です。すべてのRUBウィンドウを閉じてからもう一度お試しください。",
        ),
        "u_data" => pick(
            "설정, 북마크, 방문 기록, 저장한 비밀번호 같은 사용자 데이터도 삭제할까요?\n\n'아니요'를 누르면 데이터는 남겨 두고 프로그램만 제거해요.",
            "Also delete your data (settings, bookmarks, history, saved passwords)?\n\nChoose No to keep your data and remove only the program.",
            "設定・ブックマーク・履歴・保存したパスワードなどのデータも削除しますか?\n\n「いいえ」を選ぶとデータは残してプログラムだけを削除します。",
        ),
        "u_done" => pick("RUB을 제거했어요.", "RUB has been uninstalled.", "RUBをアンインストールしました。"),
        _ => "",
    }
}

fn message(text: &str, style: MESSAGEBOX_STYLE) -> i32 {
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(APP_NAME), style).0 }
}

// ------------------------------------------------------------------ install

pub fn default_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(r"C:\")).join("Programs").join(APP_NAME)
}

/// A folder picked in the dialog gets its own `RUB` subfolder (unless it already is one).
fn with_app_folder(p: PathBuf) -> PathBuf {
    let named = p.file_name().map(|n| n.to_string_lossy().eq_ignore_ascii_case(APP_NAME)).unwrap_or(false);
    if named { p } else { p.join(APP_NAME) }
}

fn start_menu_lnk() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join(r"Microsoft\Windows\Start Menu\Programs").join("RUB.lnk"))
}

fn desktop_lnk() -> Option<PathBuf> {
    Some(dirs::desktop_dir()?.join("RUB.lnk"))
}

pub(crate) fn set_app_identity(store: &IPropertyStore, app_id: &str) -> windows::core::Result<()> {
    unsafe {
        let mut value = crate::jumplist::pv_str(app_id);
        let result = store.SetValue(&PKEY_AppUserModel_ID, &value);
        let _ = windows::Win32::System::Com::StructuredStorage::PropVariantClear(&mut value);
        result
    }
}

pub(crate) fn make_shortcut(lnk: &Path, target: &Path, arguments: &str, description: &str, icon: &Path, app_id: &str) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(target.as_os_str()))?;
        if let Some(d) = target.parent() {
            l.SetWorkingDirectory(&HSTRING::from(d.as_os_str()))?;
        }
        l.SetDescription(&HSTRING::from(description))?;
        if !arguments.is_empty() {
            l.SetArguments(&HSTRING::from(arguments))?;
        }
        l.SetIconLocation(&HSTRING::from(icon.as_os_str()), 0)?;
        // A shortcut and its corresponding windows must use the same taskbar identity.
        let ps: IPropertyStore = l.cast()?;
        set_app_identity(&ps, app_id)?;
        ps.Commit()?;
        if let Some(d) = lnk.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let pf: IPersistFile = l.cast()?;
        pf.Save(&HSTRING::from(lnk.as_os_str()), true)?;
    }
    Ok(())
}

pub(crate) fn shortcut_has_arguments(lnk: &Path, arguments: &str) -> bool {
    let read = || -> windows::core::Result<String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let file: IPersistFile = link.cast()?;
            file.Load(&HSTRING::from(lnk.as_os_str()), STGM_READ)?;
            let mut value = [0u16; 512];
            link.GetArguments(&mut value)?;
            Ok(String::from_utf16_lossy(value.split(|&ch| ch == 0).next().unwrap_or(&value)))
        }
    };
    read().is_ok_and(|value| value == arguments)
}

/// The profile the installed copy uses (`RUB_DATA_DIR` lets tests use a throwaway one).
fn profile_dir() -> PathBuf {
    std::env::var_os("RUB_DATA_DIR").map(PathBuf::from).unwrap_or_else(util::default_data_dir)
}

fn is_running() -> bool {
    crate::instance::is_running_for(&profile_dir())
}

fn install(dir: &Path, desktop: bool) -> Result<PathBuf, String> {
    let l = lang();
    let msg = |ko: &str, en: &str, ja: &str| match l {
        "en" => en.to_string(),
        "ja" => ja.to_string(),
        _ => ko.to_string(),
    };
    if is_running() {
        return Err(msg(
            "RUB이 실행 중이에요. 모든 RUB 창을 닫은 뒤 다시 설치하세요.",
            "RUB is running. Close every RUB window, then install again.",
            "RUBが実行中です。すべてのウィンドウを閉じてからもう一度インストールしてください。",
        ));
    }
    let src = std::env::current_exe().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| {
        msg("이 폴더에 설치할 수 없어요 (권한이 없을 수 있어요): ", "Can't install to this folder (no permission?): ", "このフォルダーにはインストールできません(権限がない可能性があります): ") + &e.to_string()
    })?;
    let target = dir.join("rub.exe");
    let same = std::fs::canonicalize(&src).ok() == std::fs::canonicalize(&target).ok();
    if !same {
        let old = dir.join("rub.exe.old");
        let _ = std::fs::remove_file(&old);
        if target.exists() {
            std::fs::rename(&target, &old).map_err(|e| e.to_string())?;
        }
        if let Err(e) = std::fs::copy(&src, &target) {
            let _ = std::fs::rename(&old, &target);
            return Err(msg("파일을 복사하지 못했어요: ", "Couldn't copy the program: ", "ファイルをコピーできませんでした: ") + &e.to_string());
        }
        let _ = std::fs::remove_file(&old);
    }
    // A portable marker would send this copy's data into the install folder.
    let _ = std::fs::remove_file(dir.join(util::PORTABLE_MARKER));

    let exe = target.to_string_lossy().to_string();
    let size_kb = std::fs::metadata(&target).map(|m| (m.len() / 1024) as u32).unwrap_or(5000);
    let date = util::local_stamp().chars().take(8).collect::<String>();
    reg::set_str(UNINSTALL_KEY, Some("DisplayName"), APP_NAME)?;
    reg::set_str(UNINSTALL_KEY, Some("DisplayVersion"), updater::VERSION)?;
    reg::set_str(UNINSTALL_KEY, Some("Publisher"), APP_NAME)?;
    reg::set_str(UNINSTALL_KEY, Some("DisplayIcon"), &format!("{exe},0"))?;
    reg::set_str(UNINSTALL_KEY, Some("InstallLocation"), &dir.to_string_lossy())?;
    reg::set_str(UNINSTALL_KEY, Some("UninstallString"), &format!("\"{exe}\" --uninstall"))?;
    reg::set_str(UNINSTALL_KEY, Some("QuietUninstallString"), &format!("\"{exe}\" --uninstall --quiet"))?;
    reg::set_str(UNINSTALL_KEY, Some("URLInfoAbout"), &format!("https://github.com/{}", updater::REPO))?;
    reg::set_str(UNINSTALL_KEY, Some("InstallDate"), &date)?;
    reg::set_dword(UNINSTALL_KEY, "EstimatedSize", size_kb)?;
    reg::set_dword(UNINSTALL_KEY, "NoModify", 1)?;
    reg::set_dword(UNINSTALL_KEY, "NoRepair", 1)?;

    if let Some(l) = start_menu_lnk() {
        make_shortcut(&l, &target, "", "RUB", &target, "RUB.Browser").map_err(|e| e.message().to_string())?;
    }
    if desktop {
        if let Some(l) = desktop_lnk() {
            let _ = make_shortcut(&l, &target, "", "RUB", &target, "RUB.Browser");
        }
    }
    // An existing default-browser registration is re-pointed by the installed
    // copy itself the first time it starts (App::new).
    Ok(target)
}

/// Install folder recorded by the installer, if RUB is installed.
pub fn installed_dir() -> Option<PathBuf> {
    reg::get_str(UNINSTALL_KEY, "InstallLocation").filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// After an auto update, keep the version shown in Apps & features current.
pub fn refresh_installed_version() {
    let Some(dir) = installed_dir() else { return };
    let here = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
    let same = here.and_then(|h| std::fs::canonicalize(h).ok()) == std::fs::canonicalize(&dir).ok();
    if same && reg::get_str(UNINSTALL_KEY, "DisplayVersion").as_deref() != Some(updater::VERSION) {
        let _ = reg::set_str(UNINSTALL_KEY, Some("DisplayVersion"), updater::VERSION);
    }
}

fn installer_html() -> String {
    use base64::Engine;
    let logo = base64::engine::general_purpose::STANDARD.encode(crate::icon::logo_png(64));
    INSTALLER_HTML
        .replace("{LOGO}", &logo)
        .replace("{VERSION}", updater::VERSION)
        .replace("{DIR}", &serde_json::to_string(&default_dir().to_string_lossy()).unwrap_or_default())
        .replace("{LANG}", lang())
}

enum SetupEvent {
    Msg(String),
}

fn installer() {
    let event_loop = EventLoopBuilder::<SetupEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_title("RUB Setup")
        .with_inner_size(LogicalSize::new(560.0, 460.0))
        .with_resizable(false)
        .with_maximizable(false)
        .with_window_icon(Some(crate::icon::window_icon_for(crate::hooks::WinKind::Normal)))
        .build(&event_loop)
        .expect("setup window");
    // Keep WebView2's profile out of the Downloads folder.
    let tmp = std::env::temp_dir().join("RUB-Setup-WebView");
    let mut ctx = WebContext::new(Some(tmp.clone()));
    let mut b = WebViewBuilder::new_with_web_context(&mut ctx);
    if let Ok(port) = std::env::var("RUB_DEBUG_PORT") {
        b = b.with_additional_browser_args(format!("--remote-debugging-port={port}"));
    }
    let webview = b
        .with_html(installer_html())
        .with_devtools(false)
        .with_default_context_menus(false)
        .with_ipc_handler(move |req| {
            let _ = proxy.send_event(SetupEvent::Msg(req.into_body()));
        })
        .build(&window);
    let webview = match webview {
        Ok(w) => w,
        Err(_) => {
            message(
                "Microsoft Edge WebView2 Runtime is required.\nhttps://developer.microsoft.com/microsoft-edge/webview2/",
                MB_OK | MB_ICONWARNING,
            );
            return;
        }
    };
    let mut webview = Some(webview);
    let mut installed: Option<PathBuf> = None;
    event_loop.run(move |event, _, cf| {
        let Some(wv) = webview.as_ref() else {
            if let Event::LoopDestroyed = event {
                remove_profile(&tmp);
            }
            return;
        };
        *cf = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *cf = ControlFlow::Exit,
            Event::UserEvent(SetupEvent::Msg(body)) => {
                let m: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                match m.get("cmd").and_then(Value::as_str).unwrap_or("") {
                    "pick" => {
                        if let Some(p) = rfd::FileDialog::new().set_parent(&window).pick_folder() {
                            let d = with_app_folder(p);
                            let js = format!("onPicked({})", serde_json::to_string(&d.to_string_lossy()).unwrap_or_default());
                            let _ = wv.evaluate_script(&js);
                        }
                    }
                    "install" => {
                        let raw = m.get("dir").and_then(Value::as_str).unwrap_or("").trim().trim_matches('"').to_string();
                        let dir = if raw.is_empty() { default_dir() } else { PathBuf::from(raw) };
                        let desktop = m.get("desktop").and_then(Value::as_bool).unwrap_or(false);
                        let res = install(&dir, desktop);
                        let js = match &res {
                            Ok(p) => format!("onDone({})", json!({ "ok": true, "path": p.to_string_lossy() })),
                            Err(e) => format!("onDone({})", json!({ "ok": false, "error": e })),
                        };
                        installed = res.ok();
                        let _ = wv.evaluate_script(&js);
                    }
                    "finish" => {
                        if m.get("launch").and_then(Value::as_bool).unwrap_or(false) {
                            if let Some(p) = &installed {
                                let _ = std::process::Command::new(p).spawn();
                            }
                        }
                        *cf = ControlFlow::Exit;
                    }
                    "close" => *cf = ControlFlow::Exit,
                    _ => {}
                }
            }
            Event::LoopDestroyed => {
                webview = None;
                remove_profile(&tmp);
            }
            _ => {}
        }
        if *cf == ControlFlow::Exit {
            // Release WebView2 first so its files can be deleted.
            webview = None;
        }
    });
}

/// Delete the setup window's temporary WebView2 profile (its processes may need a moment to exit).
fn remove_profile(dir: &Path) {
    for _ in 0..30 {
        if !dir.exists() || std::fs::remove_dir_all(dir).is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

// ------------------------------------------------------------------ uninstall

fn uninstall(quiet: bool, wipe_data: bool) {
    if !quiet && message(tr("u_confirm"), MB_YESNO | MB_ICONQUESTION) != IDYES.0 {
        return;
    }
    if is_running() {
        if !quiet {
            message(tr("u_running"), MB_OK | MB_ICONWARNING);
        }
        std::process::exit(1);
    }
    let wipe = if quiet { wipe_data } else { message(tr("u_data"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES.0 };
    let exe = std::env::current_exe().unwrap_or_default();
    let dir = installed_dir().or_else(|| exe.parent().map(Path::to_path_buf)).unwrap_or_default();

    for l in [start_menu_lnk(), desktop_lnk()].into_iter().flatten() {
        let _ = std::fs::remove_file(l);
    }
    if crate::defaultbrowser::is_registered() {
        defaultbrowser::unregister();
    }
    reg::delete_tree(UNINSTALL_KEY);
    if wipe {
        let _ = std::fs::remove_dir_all(profile_dir());
    }
    if !quiet {
        message(tr("u_done"), MB_OK | MB_ICONINFORMATION);
    }

    // The running exe can't delete itself: a hidden cmd removes our files, then the folder if empty.
    let q = |p: PathBuf| format!("\"{}\"", p.to_string_lossy());
    let files = ["rub.exe", "rub.exe.old", "rub.exe.new", "rub.exe.part", util::PORTABLE_MARKER]
        .iter()
        .map(|f| q(dir.join(f)))
        .collect::<Vec<_>>()
        .join(" ");
    let script = format!("ping 127.0.0.1 -n 3 >nul & del /f /q {files} & rmdir {}", q(dir.clone()));
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("cmd.exe").raw_arg(format!("/d /c {script}")).creation_flags(0x0800_0000).spawn();
}

const INSTALLER_HTML: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><meta name="color-scheme" content="light dark">
<style>
:root { --bg:#ffffff; --fg:#1f2328; --muted:#656d76; --line:#d0d7de; --field:#f6f8fa; --accent:#d0102a; --accent2:#ff4b83; }
@media (prefers-color-scheme: dark) { :root { --bg:#1b1c1f; --fg:#e6e6e6; --muted:#9aa0a6; --line:#3a3d42; --field:#25272b; } }
* { box-sizing:border-box; }
html, body { margin:0; height:100%; background:var(--bg); color:var(--fg); font:14px "Segoe UI Variable Text","Segoe UI","Malgun Gothic",sans-serif; user-select:none; }
main { display:flex; flex-direction:column; height:100%; padding:28px 32px 24px; }
.hero { display:flex; align-items:center; gap:16px; }
.hero img { width:64px; height:64px; image-rendering:pixelated; }
h1 { margin:0; font-size:24px; font-weight:650; }
.ver { color:var(--muted); margin-top:2px; }
p.lead { color:var(--muted); line-height:1.55; margin:20px 0 18px; }
label.f { display:block; font-weight:600; margin-bottom:8px; }
.row { display:flex; gap:8px; }
input[type=text] { flex:1; min-width:0; padding:9px 11px; border:1px solid var(--line); border-radius:8px; background:var(--field); color:var(--fg); font:inherit; }
input[type=text]:focus { outline:2px solid var(--accent2); outline-offset:-1px; }
.hint { color:var(--muted); font-size:12.5px; margin:7px 0 16px; }
.chk { display:flex; align-items:center; gap:9px; margin:9px 0; cursor:pointer; }
.chk input { width:16px; height:16px; accent-color:var(--accent); }
.grow { flex:1; }
.btns { display:flex; justify-content:flex-end; gap:10px; }
button { font:inherit; padding:9px 18px; border-radius:8px; border:1px solid var(--line); background:var(--field); color:var(--fg); cursor:pointer; }
button:hover { filter:brightness(.97); }
button.primary { background:linear-gradient(135deg,var(--accent2),var(--accent)); border:0; color:#fff; font-weight:600; min-width:110px; }
button:disabled { opacity:.6; cursor:default; }
.err { color:#e5484d; margin-top:10px; min-height:20px; font-size:13px; }
.done { display:none; flex-direction:column; align-items:center; justify-content:center; text-align:center; flex:1; gap:10px; }
.done img { width:96px; height:96px; image-rendering:pixelated; }
.done h2 { margin:6px 0 0; font-size:21px; }
.done .muted { color:var(--muted); word-break:break-all; max-width:460px; }
</style></head>
<body><main>
<section id="form" style="display:flex;flex-direction:column;flex:1">
  <div class="hero"><img src="data:image/png;base64,{LOGO}" alt=""><div><h1 data-t="title"></h1><div class="ver">v{VERSION}</div></div></div>
  <p class="lead" data-t="lead"></p>
  <label class="f" data-t="folder"></label>
  <div class="row"><input type="text" id="dir" spellcheck="false"><button id="pick" data-t="change"></button></div>
  <div class="hint" data-t="hint"></div>
  <label class="chk"><input type="checkbox" id="desktop" checked><span data-t="desktop"></span></label>
  <div class="err" id="err"></div>
  <div class="grow"></div>
  <div class="btns"><button id="cancel" data-t="cancel"></button><button class="primary" id="go" data-t="install"></button></div>
</section>
<section class="done" id="done">
  <img src="data:image/png;base64,{LOGO}" alt="">
  <h2 data-t="done"></h2>
  <div class="muted" id="where"></div>
  <label class="chk" style="margin-top:14px"><input type="checkbox" id="launch" checked><span data-t="launch"></span></label>
  <div class="btns" style="margin-top:10px"><button class="primary" id="finish" data-t="finish"></button></div>
</section>
</main>
<script>
const L = {
  ko: { title:"RUB 설치", lead:"Rust로 만든 가벼운 웹 브라우저 RUB을 이 PC에 설치해요. 관리자 권한은 필요 없어요.", folder:"설치 폴더", change:"변경…",
        hint:"폴더를 고르면 그 안의 RUB 폴더에 설치돼요. 비워 두면 기본 위치에 설치돼요.", desktop:"바탕 화면에 바로 가기 만들기",
        cancel:"취소", install:"설치", installing:"설치 중…", done:"설치가 끝났어요", launch:"지금 RUB 실행하기", finish:"마침" },
  en: { title:"Install RUB", lead:"Installs RUB, a lightweight web browser written in Rust. No administrator rights needed.", folder:"Install folder", change:"Change…",
        hint:"A folder you pick gets a RUB folder inside it. Leave empty for the default location.", desktop:"Create a desktop shortcut",
        cancel:"Cancel", install:"Install", installing:"Installing…", done:"RUB is installed", launch:"Start RUB now", finish:"Finish" },
  ja: { title:"RUB のインストール", lead:"Rust製の軽量ブラウザー RUB をこのPCにインストールします。管理者権限は不要です。", folder:"インストール先", change:"変更…",
        hint:"選んだフォルダーの中の RUB フォルダーにインストールします。空欄なら既定の場所です。", desktop:"デスクトップにショートカットを作成",
        cancel:"キャンセル", install:"インストール", installing:"インストール中…", done:"インストールが完了しました", launch:"今すぐ RUB を起動", finish:"完了" },
};
const T = L["{LANG}"] || L.ko;
document.querySelectorAll("[data-t]").forEach(e => e.textContent = T[e.dataset.t]);
document.title = T.title;
const $ = id => document.getElementById(id);
const send = m => window.ipc.postMessage(JSON.stringify(m));
$("dir").value = {DIR};
$("pick").onclick = () => send({ cmd: "pick" });
$("cancel").onclick = () => send({ cmd: "close" });
$("go").onclick = () => { $("go").disabled = true; $("go").textContent = T.installing; $("err").textContent = "";
  setTimeout(() => send({ cmd: "install", dir: $("dir").value, desktop: $("desktop").checked }), 30); };
$("finish").onclick = () => send({ cmd: "finish", launch: $("launch").checked });
window.onPicked = p => { $("dir").value = p; };
window.onDone = r => {
  if (r.ok) { $("form").style.display = "none"; $("done").style.display = "flex"; $("where").textContent = r.path; $("finish").focus(); }
  else { $("err").textContent = r.error; $("go").disabled = false; $("go").textContent = T.install; }
};
$("go").focus();
</script></body></html>"#;
