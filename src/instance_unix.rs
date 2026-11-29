//! Single instance on Linux: a second `rub` hands its arguments to the running one
//! through a Unix socket next to the profile (one socket per data folder).

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use crate::hooks::{Proxy, run};
use crate::util;

fn socket_path_for(dir: &Path) -> PathBuf {
    // Prefer the per-user runtime dir (cleaned on logout); fall back to the profile.
    let d = dir.to_string_lossy().to_lowercase();
    let mut h: u64 = 0xcbf29ce484222325;
    for b in d.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(r) => PathBuf::from(r).join(format!("rub-{h:016x}.sock")),
        None => dir.join("instance.sock"),
    }
}

fn socket_path() -> PathBuf {
    socket_path_for(&util::data_dir())
}

/// Is a RUB using this profile folder running right now?
pub fn is_running_for(dir: &Path) -> bool {
    UnixStream::connect(socket_path_for(dir)).is_ok()
}

/// Returns true when another RUB took over these arguments.
pub fn forward(args: &[String]) -> bool {
    let Ok(mut s) = UnixStream::connect(socket_path()) else { return false };
    let cwd = std::env::current_dir().unwrap_or_default();
    let payload = serde_json::json!({ "args": args, "cwd": cwd.to_string_lossy() });
    s.write_all(payload.to_string().as_bytes()).is_ok()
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
    let path = socket_path();
    // A socket file left by a crash: nobody answers, so replace it.
    if path.exists() && UnixStream::connect(&path).is_err() {
        let _ = std::fs::remove_file(&path);
    }
    let Ok(listener) = UnixListener::bind(&path) else { return };
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut c) = conn else { continue };
            let mut data = Vec::new();
            let _ = Read::by_ref(&mut c).take(1 << 20).read_to_end(&mut data);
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
        }
    });
}

/// Remove the socket when RUB exits.
pub fn cleanup() {
    let _ = std::fs::remove_file(socket_path());
}
