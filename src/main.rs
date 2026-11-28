#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! RUB — a lightweight browser shell written in Rust on top of the system WebView2 runtime.

mod app;
mod capture;
mod defaultbrowser;
mod docview;
mod downloads;
mod extensions;
mod hooks;
mod icon;
mod instance;
mod ipc;
mod jumplist;
mod media;
mod passwords;
mod popup;
mod protocol;
mod store;
mod updater;
mod util;
mod xml;

use tao::event_loop::EventLoopBuilder;

use crate::hooks::UserEvent;

fn main() {
    // One taskbar group (and jump list) for every RUB window.
    unsafe {
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(&windows::core::HSTRING::from(jumplist::aumid()));
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let after_update = args.iter().any(|a| a == "--after-update");
    if after_update {
        // Started by the updater: let the old version exit first.
        updater::after_update(&args);
    } else if instance::forward(&args) {
        return;
    }
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    instance::serve(event_loop.create_proxy());
    let launch = app::parse_launch(&args);
    let mut app = app::App::new(&event_loop, launch);
    event_loop.run(move |event, target, cf| app.on_event(event, target, cf));
}
