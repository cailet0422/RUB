//! Registering RUB as a web browser and helping the user make it the default.
//!
//! Windows 10/11 don't let apps switch the default browser by themselves: an app
//! registers its capabilities (HKCU, no admin) and then opens the Settings page
//! where the user confirms.

use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW,
};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::core::HSTRING;

pub const PROGID: &str = "RUBHTML";
const APP_KEY: &str = r"Software\Clients\StartMenuInternet\RUB";
const FILE_TYPES: [&str; 8] = [".htm", ".html", ".shtml", ".xht", ".xhtml", ".pdf", ".svg", ".webp"];

fn set(path: &str, name: Option<&str>, value: &str) -> Result<(), String> {
    unsafe {
        let mut key = HKEY::default();
        let r = RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, None, REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut key, None);
        if r.is_err() {
            return Err(format!("registry {path}: {}", r.0));
        }
        let data: Vec<u8> = value.encode_utf16().chain(Some(0)).flat_map(|c| c.to_le_bytes()).collect();
        let n = match name {
            Some(n) => HSTRING::from(n),
            None => HSTRING::new(),
        };
        let r2 = RegSetValueExW(key, &n, None, REG_SZ, Some(&data));
        let _ = RegCloseKey(key);
        if r2.is_err() {
            return Err(format!("registry value {path}: {}", r2.0));
        }
    }
    Ok(())
}

fn get(path: &str, name: &str) -> Option<String> {
    let mut buf = vec![0u16; 512];
    let mut size = (buf.len() * 2) as u32;
    unsafe {
        let r = RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size));
        if r.is_err() {
            return None;
        }
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Is RUB the user's choice for https links?
pub fn is_default() -> bool {
    get(r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice", "ProgId").map(|p| p == PROGID).unwrap_or(false)
}

pub fn is_registered() -> bool {
    get(APP_KEY, "").is_some()
}

/// Write (or refresh) the browser registration for the current exe path.
pub fn register() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy().to_string();
    let icons = crate::util::data_dir().join("icons");
    crate::icon::ensure_icon_files(&icons);
    let icon = format!("{},0", icons.join("rub.ico").to_string_lossy());
    let open = format!("\"{exe}\" --single-argument %1");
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

/// Open Windows Settings on RUB's default-app page.
pub fn open_settings() {
    crate::util::open_uri("ms-settings:defaultapps?registeredAppUser=RUB");
}
