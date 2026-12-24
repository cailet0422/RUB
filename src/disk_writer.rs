//! Writes profile files on their own thread. A slow disk or a virus scan can hold a
//! write for seconds, and on the UI thread that would delay every click.

use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};

use crate::util;

struct Queue {
    files: Vec<(PathBuf, Vec<u8>)>,
    writing: bool,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue { files: Vec::new(), writing: false });
static CHANGED: Condvar = Condvar::new();

fn queue() -> MutexGuard<'static, Queue> {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Queue a file. Only the newest contents of a file still waiting are written.
pub fn write(path: &Path, bytes: Vec<u8>) {
    static STARTED: OnceLock<bool> = OnceLock::new();
    if !STARTED.get_or_init(|| std::thread::Builder::new().name("disk-writer".into()).spawn(work).is_ok()) {
        let _ = util::write_atomic(path, &bytes);
        return;
    }
    let mut q = queue();
    match q.files.iter_mut().find(|(p, _)| p == path) {
        Some(waiting) => waiting.1 = bytes,
        None => q.files.push((path.to_path_buf(), bytes)),
    }
    CHANGED.notify_all();
}

/// Wait until everything queued is on disk (before exiting or reading the files back).
pub fn flush() {
    let mut q = queue();
    while q.writing || !q.files.is_empty() {
        q = CHANGED.wait(q).unwrap_or_else(|e| e.into_inner());
    }
}

fn work() {
    let mut q = queue();
    loop {
        if q.files.is_empty() {
            q = CHANGED.wait(q).unwrap_or_else(|e| e.into_inner());
            continue;
        }
        let (path, bytes) = q.files.remove(0);
        q.writing = true;
        drop(q);
        let _ = util::write_atomic(&path, &bytes);
        q = queue();
        q.writing = false;
        CHANGED.notify_all();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn flush_leaves_the_newest_contents_of_every_file_on_disk() {
        let dir = std::env::temp_dir().join(format!("rub-disk-writer-{}", std::process::id()));
        let (a, b) = (dir.join("a.json"), dir.join("b.json"));
        for i in 0..200 {
            super::write(&a, format!("a{i}").into_bytes());
            super::write(&b, format!("b{i}").into_bytes());
        }
        super::flush();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a199");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "b199");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
