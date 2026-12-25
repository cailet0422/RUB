#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! RUB — a lightweight browser shell written in Rust on top of the system web engine
//! (WebView2 on Windows, WebKitGTK on Linux).

#[cfg(windows)]
mod adblock_win;
mod app;
#[cfg(windows)]
mod backup;
#[cfg(windows)]
mod backup_win;
mod bookmark_html;
mod capture;
#[cfg(windows)]
mod defaultbrowser;
#[cfg(not(windows))]
#[path = "defaultbrowser_linux.rs"]
mod defaultbrowser;
mod disk_writer;
mod docview;
mod downloads;
mod extensions;
#[cfg(windows)]
mod filter_updates;
mod hooks;
mod icon;
#[cfg(windows)]
mod instance;
#[cfg(not(windows))]
#[path = "instance_unix.rs"]
mod instance;
mod ipc;
#[cfg(windows)]
mod jumplist;
#[cfg(not(windows))]
#[path = "jumplist_stub.rs"]
mod jumplist;
mod media;
mod passwords;
mod popup;
#[cfg(windows)]
mod tab_preview_win;
mod protocol;
#[cfg(windows)]
mod reg;
#[cfg(windows)]
mod setup;
mod store;
mod suggestions;
mod taskman;
#[cfg(windows)]
mod spare_tab;
#[cfg(windows)]
mod tab_sleep;
mod translate;
mod updater;
mod util;
#[cfg(windows)]
mod webapp;
mod xml;

use tao::event_loop::EventLoopBuilder;

use crate::hooks::UserEvent;

fn main() {
    // One taskbar group (and jump list) for every RUB window.
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(&windows::core::HSTRING::from(jumplist::aumid()));
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if updater::handle_helper(&args, || true) { return; }
    #[cfg(windows)]
    if backup_win::run_helper(&args) {
        return;
    }
    #[cfg(windows)]
    if let Some(m) = setup::mode(&args) {
        setup::run(m, &args);
        return;
    }
    let after_update = args.iter().take_while(|a| a.as_str() != "--single-argument")
        .any(|a| a == "--after-update");
    if after_update {
        // Started by the updater: let the old version exit first.
        updater::after_update(&args);
    }
    #[cfg(windows)]
    let listener = match instance::listen_or_forward(&args) {
        Ok(Some(listener)) => listener,
        Ok(None) => return,
        Err(error) => {
            util::log(|| format!("Could not deliver launch to RUB: {error}"));
            return;
        }
    };
    #[cfg(windows)]
    if let Err(error) = backup::recover(&util::data_dir()) {
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        use windows::core::HSTRING;
        unsafe { MessageBoxW(None, &HSTRING::from(error), &HSTRING::from("RUB 프로필 복구"), MB_OK | MB_ICONERROR); }
        return;
    }
    #[cfg(not(windows))]
    if !after_update && instance::forward(&args) {
        return;
    }
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    #[cfg(windows)]
    instance::serve(listener, event_loop.create_proxy());
    #[cfg(not(windows))]
    instance::serve(event_loop.create_proxy());
    let launch = app::parse_launch(&args);
    let mut app = app::App::new(&event_loop, launch);
    event_loop.run(move |event, target, cf| app.on_event(event, target, cf));
}
