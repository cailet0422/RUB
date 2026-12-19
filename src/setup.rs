//! Installer and uninstaller (Windows).
//!
//! A copy of rub.exe whose file name contains "setup"
//! (the release asset `RUB-Setup-....exe`) or one started with `--install`
//! opens the setup window and copies itself to `<folder>\rub.exe`.
//! `rub.exe --uninstall` (Apps & features) removes it again.

use std::path::{Path, PathBuf};

use serde_json::Value;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile, STGM_READ};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, IDNO, MB_YESNOCANCEL, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_YESNO, MESSAGEBOX_STYLE, MessageBoxW,
};
use windows::core::{HSTRING, Interface};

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

/// Run setup with native dialogs. The browser, site storage and graphics
/// backend should never start just to select an installation directory.
fn installer() {
    let text = |ko: &str, en: &str, ja: &str| match lang() {
        "en" => en.to_owned(),
        "ja" => ja.to_owned(),
        _ => ko.to_owned(),
    };
    let mut dir = installed_dir().unwrap_or_else(default_dir);
    let prompt = text("다음 폴더에 RUB를 설치할까요? 다른 폴더를 지정하려면 아니요를 선택하세요.",
        "Install RUB in this folder? Choose No to select another location.",
        "このフォルダーにRUBをインストールしますか？別の場所を選ぶ場合は「いいえ」を選択してください。");
    match message(&format!("{prompt}\n\n{}", dir.display()), MB_YESNOCANCEL | MB_ICONQUESTION) {
        answer if answer == IDYES.0 => {}
        answer if answer == IDNO.0 => {
            let Some(path) = rfd::FileDialog::new().pick_folder() else { return };
            dir = with_app_folder(path);
        }
        _ => return,
    }
    let desktop = message(&text("바탕 화면에 바로 가기를 만들까요?", "Add a desktop shortcut?",
        "デスクトップにショートカットを作りますか？"), MB_YESNO | MB_ICONQUESTION) == IDYES.0;
    match install(&dir, desktop) {
        Ok(exe) => {
            if message(&text("설치가 완료됐습니다. RUB를 시작할까요?", "RUB is installed. Start it now?",
                "インストールが完了しました。RUBを起動しますか？"), MB_YESNO | MB_ICONINFORMATION) == IDYES.0 {
                let _ = std::process::Command::new(exe).spawn();
            }
        }
        Err(error) => { message(&error, MB_OK | MB_ICONWARNING); }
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
