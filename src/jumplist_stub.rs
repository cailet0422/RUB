//! Linux: no taskbar jump list (window actions live in the .desktop file instead).

use crate::app::App;

pub fn aumid() -> String {
    "RUB.Browser".into()
}

pub fn update(_app: &App) {}

pub fn update_now(_app: &App) {}
