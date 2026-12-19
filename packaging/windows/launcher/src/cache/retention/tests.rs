use super::*;
use crate::{MAGIC, SCANNER};
use std::time::UNIX_EPOCH;

// A portable lock simulator exercises the same retention policy in Linux
// tests. It is never used for deletion in a shipped launcher.
#[cfg(not(windows))]
pub(super) struct Held {
    pub(super) file: File,
    path: PathBuf,
    directory: bool,
}

#[cfg(not(windows))]
impl Held {
    pub(super) fn open(path: &Path, directory: bool) -> io::Result<Self> {
        use std::os::unix::fs::MetadataExt;
        let meta = private_metadata(path)?;
        if meta.is_dir() != directory || !directory && meta.nlink() != 1 {
            return Err(invalid("Unsafe fixture path"));
        }
        let file = File::options().read(true).write(!directory).open(path)?;
        file.try_lock().map_err(io::Error::from)?;
        Ok(Self {
            file,
            path: path.to_owned(),
            directory,
        })
    }
    pub(super) fn delete(self) -> io::Result<()> {
        if self.directory {
            fs::remove_dir(self.path)
        } else {
            fs::remove_file(self.path)
        }
    }
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tree() -> Scratch {
    let path = super::super::unique(&std::env::temp_dir(), "rub-retention");
    fs::create_dir(&path).unwrap();
    Scratch(path)
}

fn days(n: u64) -> Duration {
    Duration::from_secs(n * 86400)
}

fn write_at(path: &Path, data: &[u8], time: SystemTime) {
    fs::write(path, data).unwrap();
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

fn version(root: &Path, n: u8, when: SystemTime) -> String {
    with_engine(root, n, when, &[n; 24])
}

fn with_engine(root: &Path, n: u8, when: SystemTime, engine: &[u8]) -> String {
    let mut index = format!("{MAGIC} {} 1\n", "1".repeat(64));
    let files = [
        ENGINE,
        SCANNER,
        "libEGL.dll",
        "libGLESv2.dll",
        "NOTICE.txt",
        "plugins/gstapp.dll",
        "licenses/notice.txt",
    ];
    let payload = [n; 24];
    let data = |name: &str| if name == ENGINE { engine } else { &payload[..] };
    for name in files {
        let hash = Record::read(data(name)).unwrap().hash;
        index.push_str(&format!("{name} {hash} {}\n", data(name).len()));
    }
    let manifest = Manifest::parse(&index).unwrap();
    let dir = root.join(&manifest.digest);
    fs::create_dir(&dir).unwrap();
    fs::create_dir(dir.join("plugins")).unwrap();
    fs::create_dir(dir.join("licenses")).unwrap();
    for name in files {
        fs::write(dir.join(name), data(name)).unwrap();
    }
    write_at(&dir.join(MARKER), index.as_bytes(), when);
    write_at(
        &dir.with_extension("last-use"),
        receipt(&manifest.digest).as_bytes(),
        when,
    );
    index
}

fn path(root: &Path, index: &str) -> PathBuf {
    root.join(Manifest::parse(index).unwrap().digest)
}

#[test]
fn only_one_verified_old_tree_is_removed_per_publication() {
    let tmp = tree();
    let root = &tmp.0;
    let now = SystemTime::now();
    let first = version(root, 1, now - days(100));
    let second = version(root, 2, now - days(90));
    let previous = version(root, 3, now - days(60));
    let current = version(root, 4, now);
    let current = Manifest::parse(&current).unwrap();
    let first = path(root, &first);
    let registry = first.with_extension("registry.bin");
    fs::write(&registry, b"opaque").unwrap();
    after_start(root, &current, false, now).unwrap();
    assert!(first.exists());
    after_start(root, &current, true, now).unwrap();
    assert!(!first.exists());
    assert!(!first.with_extension("last-use").exists());
    assert_eq!(fs::read(&registry).unwrap(), b"opaque");
    assert!(path(root, &second).exists());
    assert!(path(root, &previous).exists());
    assert!(root.join(&current.digest).exists());
}

#[test]
fn recently_used_or_active_releases_are_preserved() {
    let tmp = tree();
    let root = &tmp.0;
    let now = SystemTime::now();
    let first = version(root, 1, now - days(120));
    let previous = version(root, 2, now - days(65));
    let current = version(root, 3, now);
    let current = Manifest::parse(&current).unwrap();
    let dir = path(root, &first);
    after_start(root, &Manifest::parse(&first).unwrap(), false, now).unwrap();
    prune(root, &current, now + days(29)).unwrap();
    assert!(dir.exists());
    for name in [ENGINE, SCANNER, "plugins/gstapp.dll"] {
        let active = File::open(dir.join(name)).unwrap();
        active.lock().unwrap();
        if name == ENGINE || name == SCANNER {
            assert!(check_idle(&dir).is_err());
        }
        assert!(prune(root, &current, now + days(31)).is_err());
        assert!(dir.join(ENGINE).is_file());
        assert!(dir.join(SCANNER).is_file());
        assert!(dir.join("plugins/gstapp.dll").is_file());
    }
    prune(root, &current, now + days(31)).unwrap();
    assert!(!dir.exists());
    assert!(path(root, &previous).exists());
}

#[test]
fn incomplete_unmarked_altered_or_linked_releases_are_never_pruned() {
    for case in 0..8 {
        let tmp = tree();
        let root = &tmp.0;
        let now = SystemTime::now();
        let old = version(root, 1, now - days(90));
        let dir = path(root, &old);
        let other = root.join("user.dll");
        fs::write(&other, [1; 24]).unwrap();
        let file = dir.join("libEGL.dll");
        match case {
            0 => fs::write(dir.join("plugins/gstextra.dll"), b"user file").unwrap(),
            1 => fs::write(&file, [2; 24]).unwrap(),
            2 => fs::remove_file(dir.with_extension("last-use")).unwrap(),
            3 => write_at(&dir.with_extension("last-use"), b"unowned", UNIX_EPOCH),
            4 => write_at(&dir.join(MARKER), b"not a manifest", UNIX_EPOCH),
            5 => fs::remove_file(&file).unwrap(),
            6 => {
                fs::remove_file(&file).unwrap();
                fs::hard_link(&other, &file).unwrap();
            }
            7 => {
                #[cfg(windows)]
                fs::write(dir.join("NOTICE.txt:user"), b"other stream").unwrap();
                #[cfg(unix)]
                {
                    fs::remove_file(&file).unwrap();
                    std::os::unix::fs::symlink(&other, &file).unwrap();
                }
            }
            _ => unreachable!(),
        }
        version(root, 2, now - days(50));
        let current = version(root, 3, now);
        let _ = prune(root, &Manifest::parse(&current).unwrap(), now);
        assert!(dir.join(ENGINE).is_file(), "case {case}");
        assert_eq!(fs::read(&other).unwrap(), [1; 24]);
        assert!(dir.join("plugins/gstapp.dll").is_file());
    }
}

#[test]
fn a_running_image_survives_retirement_until_exit() {
    use std::process::{Command, Stdio};
    let test_exe = std::env::current_exe().unwrap();
    if test_exe.file_name().unwrap() == ENGINE {
        let mut signal = [0u8];
        std::io::stdin().read_exact(&mut signal).unwrap();
        return;
    }
    let tmp = tree();
    let root = &tmp.0;
    let now = SystemTime::now();
    let old = with_engine(root, 1, now - days(90), &fs::read(&test_exe).unwrap());
    let dir = path(root, &old);
    let exe = dir.join(ENGINE);
    #[cfg(unix)]
    fs::set_permissions(&exe, test_exe.metadata().unwrap().permissions()).unwrap();
    version(root, 2, now - days(65));
    let current = version(root, 3, now);
    let current = Manifest::parse(&current).unwrap();
    let mut process = Command::new(&exe)
        .args(["--exact", std::thread::current().name().unwrap()])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let active = check_idle(&dir);
    let result = prune(root, &current, now);
    process.stdin.take().unwrap().write_all(b"1").unwrap();
    assert!(process.wait().unwrap().success());
    assert!(active.is_err());
    check_idle(&dir).unwrap();
    assert!(result.is_err());
    assert!(exe.is_file());
    assert!(dir.join("plugins/gstapp.dll").is_file());
    prune(root, &current, now).unwrap();
    assert!(!dir.exists());
}
