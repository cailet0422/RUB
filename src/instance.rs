//! Single instance: a second `rub.exe` hands its arguments to the running one
//! (so every window shares one process and one taskbar button).

use std::io::{self, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GetLastError, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND, ReadFile};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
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

pub fn owner_for(dir: &Path) -> Option<u32> {
    let file = std::fs::OpenOptions::new().write(true).open(pipe_name_for(dir)).ok()?;
    let mut pid = 0;
    unsafe { GetNamedPipeServerProcessId(HANDLE(file.as_raw_handle()), &mut pid).ok()?; }
    Some(pid)
}

/// Hold the single-instance reservation during an offline profile transaction.
pub fn reserve_for(dir: &Path) -> io::Result<OwnedHandle> {
    let name = HSTRING::from(pipe_name_for(dir));
    let pipe = unsafe {
        CreateNamedPipeW(&name, PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, 1, 0, 64 * 1024, 0, None)
    };
    if pipe.is_invalid() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(pipe.0) })
}

/// Is a RUB using this profile folder running right now?
pub fn is_running_for(dir: &Path) -> bool {
    let name = pipe_name_for(dir);
    match std::fs::OpenOptions::new().write(true).open(&name) {
        Ok(_) => true,
        // ERROR_PIPE_BUSY: it exists, just busy with another client.
        Err(e) => e.raw_os_error() == Some(231),
    }
}

/// Atomically become this profile's listener, or deliver this launch to its owner.
pub fn listen_or_forward(args: &[String]) -> io::Result<Option<OwnedHandle>> {
    let name = pipe_name();
    let wide_name = HSTRING::from(name.as_str());
    let cwd = std::env::current_dir().unwrap_or_default();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let server = unsafe { CreateNamedPipeW(&wide_name, PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, 1, 0, 64 * 1024, 0, None) };
        if !server.is_invalid() {
            return Ok(Some(unsafe { OwnedHandle::from_raw_handle(server.0) }));
        }
        let error = io::Error::last_os_error();
        if !matches!(error.raw_os_error(), Some(n) if n == ERROR_ACCESS_DENIED.0 as i32 || n == ERROR_PIPE_BUSY.0 as i32) {
            return Err(error);
        }
        match std::fs::OpenOptions::new().write(true).open(&name) {
            Ok(mut f) => {
                let mut pid = 0;
                unsafe {
                    if GetNamedPipeServerProcessId(HANDLE(f.as_raw_handle()), &mut pid).is_ok() {
                        let _ = AllowSetForegroundWindow(pid);
                    }
                }
                let payload = serde_json::json!({ "args": args, "cwd": cwd.to_string_lossy() });
                f.write_all(payload.to_string().as_bytes())?;
                f.sync_all()?;
                return Ok(None);
            }
            // The listener may be serving another client or shutting down. Retry the election.
            Err(e) if Instant::now() < deadline && (e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32)) => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(e),
        }
    }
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
pub fn serve(server: OwnedHandle, proxy: Proxy) {
    std::thread::spawn(move || loop {
        let h = HANDLE(server.as_raw_handle());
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
