#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! BRRR — a lightweight browser shell written in Rust on top of the system WebView2 runtime.

mod app;
mod capture;
mod docview;
mod downloads;
mod extensions;
mod hooks;
mod icon;
mod ipc;
mod media;
mod popup;
mod protocol;
mod store;
mod util;
mod xml;

use tao::event_loop::EventLoopBuilder;

use crate::hooks::UserEvent;

fn main() {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let mut app = app::App::new(&event_loop);
    event_loop.run(move |event, target, cf| app.on_event(event, target, cf));
}
