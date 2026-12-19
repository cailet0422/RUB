#![cfg_attr(windows, windows_subsystem = "windows")]

use rub_launcher::{Manifest, cache, launch};
use std::{env, io, path::Path, process};

const MANIFEST: &str = include_str!(concat!(env!("OUT_DIR"), "/manifest.txt"));

fn start(exe: &Path, args: &[std::ffi::OsString], wait: bool) -> io::Result<i32> {
    let manifest = Manifest::parse(MANIFEST)?;
    let root = cache::root()?;
    let mut child = cache::with_runtime(exe, &root, &manifest, |runtime| {
        launch::child(exe, runtime, args)?.spawn()
    })?;
    if wait {
        Ok(child.wait()?.code().unwrap_or(1))
    } else {
        Ok(0)
    }
}

fn failure(error: io::Error, cli: bool) -> ! {
    eprintln!("RUB launcher: {error}");
    #[cfg(windows)]
    if !cli {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let message: Vec<u16> = format!("RUB could not start.\n\n{error}\0")
            .encode_utf16()
            .collect();
        // Both UTF-16 buffers are NUL terminated and live for the full call.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                windows_sys::w!("RUB"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(not(windows))]
    let _ = cli;
    process::exit(1)
}

fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let cli = args.iter().any(|a| a.to_string_lossy().starts_with("--"));
    let exe = env::current_exe().unwrap_or_else(|e| failure(e, cli));
    let wait = launch::wait_for_child(&exe, &args);
    process::exit(start(&exe, &args, wait).unwrap_or_else(|e| failure(e, cli)));
}
