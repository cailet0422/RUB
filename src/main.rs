#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! RUB — a Rust browser with its own Servo webview host.

mod adblock;
mod app;
mod engine;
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
#[cfg(any(windows, test))]
mod distribution;
mod docview;
mod downloads;
mod extensions;
mod filter_updates;
mod hooks;
mod http_policy;
mod network_policy;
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
mod taskman;
mod tab_sleep;
mod translate;
mod updater;
mod util;
#[cfg(windows)]
mod webapp;
mod xml;

use winit::application::ApplicationHandler;
use winit::event::{Event, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};

use crate::hooks::UserEvent;

fn main() {
    engine::memory::initialize();
    // These parser preferences aren't mapped through Servo's Preferences.
    // Apply the same settings in the parent and in optional content processes.
    stylo_static_prefs::set_pref!("layout.css.has-selector.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.nth-child-of.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.zoom.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.masking.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.math-properties.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.motion-path-url.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.basic-shape-shape.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.font-size-adjust.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.corner-shape.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.style-queries.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.custom-media.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.writing-mode.text-orientation.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.tree-counting-functions.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.scroll-state.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.contain.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.counters.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.content.alt-text.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.columns.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.grid-template-subgrid-value.enabled", true);
    stylo_static_prefs::set_pref!("layout.css.anchor-positioning.enabled", true);
    // One taskbar group (and jump list) for every RUB window.
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(&windows::core::HSTRING::from(jumplist::aumid()));
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if updater::handle_helper(&args, || engine::media::init(false).is_ok()) { return; }
    if let [flag, token, ..] = args.as_slice() && flag == "--content-process" {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        // Defer until Servo receives the parent's frozen preferences. RUB's
        // master hardware switch controls both WebGPU and media acceleration.
        servo_media_gstreamer::set_content_policy(|| {
            let enabled = servo::prefs::get().dom_webgpu_enabled;
            if let Err(error) = engine::media::init(enabled) {
                eprintln!("Content process media initialization failed. {error}");
            }
        });
        servo::run_content_process(token.clone());
        return;
    }
    if args.first().is_some_and(|arg| arg == "--media-info") {
        let acceleration = !args.iter().any(|arg| arg == "--no-hw-accel");
        if let Err(error) = engine::media::init(acceleration) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        let report = serde_json::to_string_pretty(&engine::media::diagnostics()).unwrap();
        if let Some(pos) = args.iter().position(|arg| arg == "--output") {
            use std::io::Write;
            let Some(path) = args.get(pos + 1) else {
                eprintln!("--media-info --output requires a new file path");
                std::process::exit(2);
            };
            if let Err(e) = std::fs::File::create_new(path)
                .and_then(|mut file| writeln!(file, "{report}")) {
                eprintln!("Could not write media report: {e}");
                std::process::exit(1);
            }
        } else {
            println!("{report}");
        }
        return;
    }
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
    let launch = app::parse_launch(&args);
    // Servo's site data, cookie jar and user agent are engine-wide. Incognito
    // windows run in an independent process using a fresh temporary profile.
    let _private = match util::select_profile(launch.kind.unwrap_or(hooks::WinKind::Normal)) {
        Ok(profile) => profile,
        Err(e) => {
            eprintln!("Unable to create isolated browser profile: {e}");
            return;
        }
    };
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
    let event_loop = EventLoop::<UserEvent>::with_user_event().build().unwrap_or_else(|error| {
        util::log(|| format!("Could not start the window event loop. {error}"));
        eprintln!("Could not open a RUB window. {error}");
        std::process::exit(1);
    });
    let proxy = event_loop.create_proxy();
    #[cfg(windows)]
    instance::serve(listener, proxy.clone());
    #[cfg(not(windows))]
    instance::serve(proxy.clone());
    let mut runner = Runner { launch: Some(launch), proxy, app: None };
    if let Err(error) = event_loop.run_app(&mut runner) {
        eprintln!("RUB event loop: {error}");
    }
    hooks::ADOPT.with_borrow_mut(|views| views.clear());
    hooks::CTX.with_borrow_mut(|ctx| *ctx = None);
    drop(runner);
}

struct Runner {
    launch: Option<app::Launch>,
    proxy: hooks::Proxy,
    app: Option<app::App>,
}

impl ApplicationHandler<UserEvent> for Runner {
    fn resumed(&mut self, target: &ActiveEventLoop) {
        if let Some(launch) = self.launch.take() {
            self.app = Some(app::App::new(target, self.proxy.clone(), launch));
        }
    }

    fn user_event(&mut self, target: &ActiveEventLoop, event: UserEvent) {
        if let Some(app) = &mut self.app { app.on_event(Event::UserEvent(event), target); }
    }

    fn window_event(&mut self, target: &ActiveEventLoop, window_id: winit::window::WindowId, event: WindowEvent) {
        if let Some(app) = &mut self.app { app.on_event(Event::WindowEvent { window_id, event }, target); }
    }

    fn about_to_wait(&mut self, target: &ActiveEventLoop) {
        if let Some(app) = &mut self.app && !app.exiting {
            app.env.pump();
            if app.wins.iter().any(|win| win.compositor.animating()) {
                target.set_control_flow(winit::event_loop::ControlFlow::wait_duration(std::time::Duration::from_millis(16)));
            } else {
                target.set_control_flow(winit::event_loop::ControlFlow::Wait);
            }
        }
    }
}
