//! Registering RUB as a web browser and helping the user make it the default.
//!
//! Windows 10/11 don't let apps switch the default browser by themselves: an app
//! registers its capabilities (HKCU, no admin) and then opens the Settings page
//! where the user confirms.

use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

use crate::reg::{get_str as get, set_str as set};

pub const PROGID: &str = "RUBHTML";
const APP_KEY: &str = r"Software\Clients\StartMenuInternet\RUB";
const FILE_TYPES: [&str; 8] = [".htm", ".html", ".shtml", ".xht", ".xhtml", ".pdf", ".svg", ".webp"];

/// Is RUB the user's choice for web links?
pub fn is_default() -> bool {
    ["http", "https"].into_iter().all(|scheme| {
        let key = format!(r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\{scheme}\UserChoice");
        get(&key, "ProgId").is_some_and(|value| value.eq_ignore_ascii_case(PROGID))
    })
}

pub fn is_registered() -> bool {
    get(APP_KEY, "").is_some()
}

/// Write (or refresh) the browser registration for the current exe path.
pub fn register() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy().to_string();
    // rub.exe carries the ruby icon as its first icon resource.
    let icon = format!("{exe},0");
    let open = format!("\"{exe}\" --single-argument \"%1\"");
    let classes = format!(r"Software\Classes\{PROGID}");
    set(&classes, None, "RUB HTML Document")?;
    set(&classes, Some("URL Protocol"), "")?;
    set(&format!(r"{classes}\Application"), Some("ApplicationName"), "RUB")?;
    set(&format!(r"{classes}\Application"), Some("ApplicationIcon"), &icon)?;
    set(&format!(r"{classes}\Application"), Some("AppUserModelId"), &crate::jumplist::aumid())?;
    set(&format!(r"{classes}\DefaultIcon"), None, &icon)?;
    set(&format!(r"{classes}\shell\open\command"), None, &open)?;

    set(APP_KEY, None, "RUB")?;
    set(&format!(r"{APP_KEY}\DefaultIcon"), None, &icon)?;
    set(&format!(r"{APP_KEY}\shell\open\command"), None, &format!("\"{exe}\""))?;
    let caps = format!(r"{APP_KEY}\Capabilities");
    set(&caps, Some("ApplicationName"), "RUB")?;
    set(&caps, Some("ApplicationDescription"), "RUB — Rust로 만든 가벼운 웹 브라우저")?;
    set(&caps, Some("ApplicationIcon"), &icon)?;
    set(&format!(r"{caps}\StartMenu"), Some("StartMenuInternet"), "RUB")?;
    for proto in ["http", "https"] {
        set(&format!(r"{caps}\URLAssociations"), Some(proto), PROGID)?;
    }
    for ext in FILE_TYPES {
        set(&format!(r"{caps}\FileAssociations"), Some(ext), PROGID)?;
    }
    set(r"Software\RegisteredApplications", Some("RUB"), &caps)?;
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    Ok(())
}

/// Remove everything `register` wrote (used by the uninstaller).
pub fn unregister() {
    crate::reg::delete_tree(&format!(r"Software\Classes\{PROGID}"));
    crate::reg::delete_tree(APP_KEY);
    crate::reg::delete_value(r"Software\RegisteredApplications", "RUB");
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

/// Open Windows Settings on RUB's default-app page.
pub fn open_settings() {
    crate::util::open_uri("ms-settings:defaultapps?registeredAppUser=RUB");
}
