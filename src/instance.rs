//! Single instance: a second `rub.exe` hands its arguments to the running one
//! (so every window shares one process and one taskbar button).

use std::io::Write;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, GetLastError};
use windows::Win32::Storage::FileSystem::{PIPE_ACCESS_INBOUND, ReadFile};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::HSTRING;

use crate::hooks::{Proxy, run};
use crate::util;

fn pipe_name() -> String {
    pipe_name_for(&util::data_dir())
}

fn pipe_name_for(dir: &Path) -> String {
    // One pipe per data folder, so test profiles don't talk to the real one.
    let d = dir.to_string_lossy().to_lowercase();
    let mut h: u64 = 0xcbf29ce484222325;
    for b in d.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!(r"\\.\pipe\rub-{h:016x}")
}

/// Nothing to clean up: the named pipe goes away with the process.
pub fn cleanup() {}

/// Is a RUB using this profile folder running right now?
pub fn is_running_for(dir: &Path) -> bool {
    let name = pipe_name_for(dir);
    match std::fs::OpenOptions::new().write(true).open(&name) {
        Ok(_) => true,
        // ERROR_PIPE_BUSY: it exists, just busy with another client.
        Err(e) => e.raw_os_error() == Some(231),
    }
}

/// Returns true when another RUB took over these arguments.
pub fn forward(args: &[String]) -> bool {
    let name = pipe_name();
    let cwd = std::env::current_dir().unwrap_or_default();
    for _ in 0..20 {
        match std::fs::OpenOptions::new().write(true).open(&name) {
            Ok(mut f) => {
                unsafe {
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                }
                let payload = serde_json::json!({ "args": args, "cwd": cwd.to_string_lossy() });
                let _ = f.write_all(payload.to_string().as_bytes());
                return true;
            }
            // ERROR_PIPE_BUSY: the server is between connections.
            Err(e) if e.raw_os_error() == Some(231) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(_) => return false,
        }
    }
    false
}

fn absolutize(args: Vec<String>, cwd: &str) -> Vec<String> {
    args.into_iter()
        .map(|a| {
            if a.starts_with("--") || a.contains("://") {
                return a;
            }
            let p = Path::new(&a);
            if p.is_relative() {
                let j = Path::new(cwd).join(p);
                if j.exists() {
                    return j.to_string_lossy().to_string();
                }
            }
            a
        })
        .collect()
}

/// Listen for arguments from later launches.
pub fn serve(proxy: Proxy) {
    let name = HSTRING::from(pipe_name());
    std::thread::spawn(move || loop {
        let h = unsafe {
            CreateNamedPipeW(&name, PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, PIPE_UNLIMITED_INSTANCES, 0, 64 * 1024, 0, None)
        };
        if h.is_invalid() {
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }
        let ok = unsafe { ConnectNamedPipe(h, None).is_ok() || GetLastError() == ERROR_PIPE_CONNECTED };
        let mut data = Vec::new();
        if ok {
            let mut buf = [0u8; 8192];
            loop {
                let mut read = 0u32;
                let r = unsafe { ReadFile(h, Some(&mut buf), Some(&mut read), None) };
                if r.is_err() || read == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..read as usize]);
                if data.len() > 1 << 20 {
                    break;
                }
            }
        }
        unsafe {
            let _ = DisconnectNamedPipe(h);
            let _ = CloseHandle(h);
        }
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&data) {
            let args: Vec<String> = v
                .get("args")
                .and_then(|a| a.as_array())
                .map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let cwd = v.get("cwd").and_then(|c| c.as_str()).unwrap_or("").to_string();
            let args = absolutize(args, &cwd);
            run(&proxy, move |app| app.on_remote_launch(args));
        }
    });
}
