//! Linux: RUB as the default browser through a desktop entry and `xdg-settings`.

use std::path::PathBuf;
use std::process::Command;

const DESKTOP_ID: &str = "rub.desktop";

fn applications_dir() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("applications"))
}

/// A desktop entry installed by the .deb package, or one RUB wrote for itself.
fn system_entry() -> bool {
    ["/usr/share/applications", "/usr/local/share/applications"].iter().any(|d| std::path::Path::new(d).join(DESKTOP_ID).is_file())
}

pub fn is_registered() -> bool {
    system_entry() || applications_dir().map(|d| d.join(DESKTOP_ID).is_file()).unwrap_or(false)
}

/// Is RUB the browser for http/https links?
pub fn is_default() -> bool {
    Command::new("xdg-settings")
        .args(["get", "default-web-browser"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == DESKTOP_ID)
        .unwrap_or(false)
}

fn write_icon() -> Option<String> {
    let dir = dirs::data_dir()?.join("icons/hicolor/256x256/apps");
    std::fs::create_dir_all(&dir).ok()?;
    let p = dir.join("rub.png");
    std::fs::write(&p, crate::icon::logo_png(256)).ok()?;
    Some("rub".into())
}

/// Write (or refresh) `~/.local/share/applications/rub.desktop` for this executable.
pub fn register() -> Result<(), String> {
    if system_entry() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = applications_dir().ok_or("no applications folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let icon = write_icon().unwrap_or_else(|| "web-browser".into());
    let exe = exe.to_string_lossy().replace('"', "");
    let entry = format!(
        "[Desktop Entry]\nVersion=1.0\nType=Application\nName=RUB\nGenericName=Web Browser\nGenericName[ko]=웹 브라우저\nComment=Lightweight web browser written in Rust\nExec=\"{exe}\" %U\nIcon={icon}\nTerminal=false\nStartupWMClass=rub\nCategories=Network;WebBrowser;\nMimeType=text/html;application/xhtml+xml;x-scheme-handler/http;x-scheme-handler/https;application/pdf;image/svg+xml;\nActions=new-window;incognito;\n\n[Desktop Action new-window]\nName=New Window\nName[ko]=새 창\nExec=\"{exe}\" --new-window\n\n[Desktop Action incognito]\nName=New Incognito Window\nName[ko]=새 시크릿 창\nExec=\"{exe}\" --incognito\n"
    );
    std::fs::write(dir.join(DESKTOP_ID), entry).map_err(|e| e.to_string())?;
    let _ = Command::new("update-desktop-database").arg(&dir).status();
    Ok(())
}

pub fn unregister() {
    if let Some(d) = applications_dir() {
        let _ = std::fs::remove_file(d.join(DESKTOP_ID));
    }
}

/// Make RUB the default right away (Linux desktops allow it without a confirmation page).
pub fn open_settings() {
    let _ = Command::new("xdg-settings").args(["set", "default-web-browser", DESKTOP_ID]).status();
    for scheme in ["x-scheme-handler/http", "x-scheme-handler/https", "text/html"] {
        let _ = Command::new("xdg-mime").args(["default", DESKTOP_ID, scheme]).status();
    }
}
