//! Offline profile transactions. This process never starts a WebView.
use std::fs;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Shell::{CLSID_ProgressDialog, IProgressDialog, PROGDLG_MARQUEEPROGRESS, PROGDLG_NOCANCEL, PROGDLG_NOTIME};
use windows::core::HSTRING;
use wry::WebViewExtWindows;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_YESNO, MB_ICONWARNING, MB_DEFBUTTON2, IDYES};

use crate::{app::App, backup, hooks::Src, instance, util};

const STATUS: &str = "backup-status.json";
static BUSY: AtomicBool = AtomicBool::new(false);

struct Progress(Option<IProgressDialog>, bool);
impl Progress {
    fn start(mode: &str) -> Self {
        if std::env::var_os("RUB_DATA_DIR").is_some() { return Self(None, false); }
        let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let dialog: Option<IProgressDialog> = unsafe { CoCreateInstance(&CLSID_ProgressDialog, None, CLSCTX_INPROC_SERVER).ok() };
        if let Some(d) = &dialog {
            unsafe {
                let _ = d.SetTitle(&HSTRING::from("RUB 백업 및 복원"));
                let text = if mode == "export" { "브라우저 프로필을 백업하고 있습니다." } else { "백업을 검증하고 프로필을 복원하고 있습니다." };
                let _ = d.SetLine(1, &HSTRING::from(text), false, None);
                let _ = d.SetLine(2, &HSTRING::from("완료되면 열린 탭과 웹 앱을 다시 엽니다."), false, None);
                let _ = d.StartProgressDialog(None, None, PROGDLG_MARQUEEPROGRESS | PROGDLG_NOCANCEL | PROGDLG_NOTIME, None);
            }
        }
        Self(dialog, initialized)
    }
}
impl Drop for Progress {
    fn drop(&mut self) {
        if let Some(dialog) = self.0.take() { unsafe { let _ = dialog.StopProgressDialog(); } }
        if self.1 { unsafe { CoUninitialize(); } }
    }
}

#[derive(Serialize, Deserialize)]
struct Job {
    mode: String,
    profile: PathBuf,
    archive: PathBuf,
    parent: u32,
    engines: Vec<u32>,
    web_apps: Vec<String>,
}

pub fn status(profile: &Path) -> Value {
    fs::read(profile.join(STATUS)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(json!({}))
}

fn allowed_settings(app: &App, src: Src) -> bool {
    let Src::Tab(id) = src else { return false };
    app.tab(id).and_then(|t| url::Url::parse(&t.url).ok()).is_some_and(|u|
        u.scheme() == "http" && u.host_str() == Some("rub.app") && u.path() == "/settings")
}

impl App {
    pub fn profile_backup(&mut self, src: Src, mode: &str, reply: Option<(Src,u64)>) -> Option<Value> {
        if !allowed_settings(self, src) || self.exiting || !matches!(mode, "export" | "restore") {
            return Some(json!({"ok":false,"error":"설정의 백업 및 복원 화면에서 실행해 주세요."}));
        }
        if BUSY.swap(true, Ordering::SeqCst) {
            return Some(json!({"ok":false,"error":"백업 또는 복원을 준비하고 있습니다."}));
        }
        let mode = mode.to_owned();
        let profile = self.store.dir.clone();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let selected = select_archive(&profile, &mode);
            crate::hooks::run(&proxy, move |app| {
                let result = match selected {
                    Ok(Some(archive)) => app.prepare_profile_backup(&mode, archive).map(|_| json!({"ok":true})),
                    Ok(None) => Ok(json!({"ok":false,"error":"cancel"})),
                    Err(error) => Err(error),
                }.unwrap_or_else(|error| json!({"ok":false,"error":error}));
                BUSY.store(false, Ordering::SeqCst);
                if let Some((src, rid)) = reply { app.respond(src, rid, result); }
            });
        });
        None
    }

    fn prepare_profile_backup(&mut self, mode: &str, archive: PathBuf) -> Result<(), String> {
        if self.exiting { return Err("RUB가 종료 중입니다.".into()); }
        // Keep the same spelling used by the named-pipe single-instance owner.
        let profile = self.store.dir.clone();
        let canonical_profile = profile.canonicalize().map_err(|e| e.to_string())?;
        let parent = archive.parent().ok_or("백업 파일의 폴더를 찾을 수 없습니다.")?.canonicalize().map_err(|e| e.to_string())?;
        if parent.starts_with(&canonical_profile) {
            return Err("백업 파일은 RUB 프로필 폴더 밖에 저장해 주세요.".into());
        }
        self.save_session();
        self.store.save_settings();
        self.store.flush();
        crate::disk_writer::flush();
        let mut engines = vec![];
        for win in &self.wins {
            for view in std::iter::once(&win.ui).chain(win.tabs.iter().filter_map(|t| t.wv.as_ref())) {
                let mut pid = 0;
                unsafe { view.webview().BrowserProcessId(&mut pid).map_err(|e| e.to_string())?; }
                if pid != 0 && !engines.contains(&pid) { engines.push(pid); }
            }
        }
        let web_apps = self.wins.iter().filter_map(|w| w.web_app.as_ref().map(|a| a.id.clone())).collect();
        let job = Job { mode:mode.into(), profile, archive, parent:std::process::id(), engines, web_apps };
        let dir = std::env::temp_dir().join(format!("rub-profile-job-{}-{}", job.parent, util::now_ms()));
        fs::create_dir(&dir).map_err(|e| e.to_string())?;
        let job_path = dir.join("job.json");
        fs::write(&job_path, serde_json::to_vec(&job).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let mut child = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
            .arg("--profile-backup-job").arg(&job_path).spawn().map_err(|e| e.to_string())?;
        let deadline = Instant::now() + Duration::from_secs(8);
        while !dir.join("ready").is_file() {
            if child.try_wait().map_err(|e| e.to_string())?.is_some() || Instant::now() > deadline {
                return Err("백업 작업을 시작하지 못했습니다. 다시 시도해 주세요.".into());
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        self.exiting = true;
        Ok(())
    }
}

fn select_archive(profile: &Path, mode: &str) -> Result<Option<PathBuf>, String> {
    let dialog = rfd::FileDialog::new().add_filter("RUB profile ZIP", &["zip"]);
    let picked = if mode == "export" {
        dialog.set_file_name(format!("RUB-backup-{}.zip", util::now_ms())).save_file()
    } else { dialog.pick_file() };
    let Some(archive) = picked else { return Ok(None) };
    let profile = profile.canonicalize().map_err(|e| e.to_string())?;
    if archive.parent().ok_or("백업 파일의 폴더가 없습니다.")?.canonicalize().map_err(|e| e.to_string())?.starts_with(&profile) {
        return Err("백업 파일은 RUB 프로필 폴더 밖에 저장해 주세요.".into());
    }
    if mode == "restore" {
        let manifest = backup::inspect(&archive)?;
        if manifest.original_profile.to_lowercase() != profile.to_string_lossy().to_lowercase() {
            return Err(format!("이 백업은 원래 프로필 폴더에서 복원해야 합니다. {}", manifest.original_profile));
        }
        let text = "이 백업으로 현재 RUB 프로필을 복원할까요?\n\n설정, 북마크, 열린 탭, 확장 프로그램과 사이트 데이터가 백업 시점으로 돌아갑니다.\n현재 프로필은 복구용 폴더에 보관합니다.\nRUB와 웹 앱이 종료된 뒤 다시 열립니다.";
        let answer = unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("RUB 백업 복원"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) };
        if answer != IDYES { return Ok(None); }
    }
    Ok(Some(archive))
}

fn process(pid: u32) -> Result<OwnedHandle, String> {
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid).map_err(|e| e.to_string())? };
    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

fn wait(handle: &OwnedHandle, seconds: u32) -> Result<(), String> {
    if unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), seconds * 1000) } != WAIT_OBJECT_0 {
        return Err("RUB 또는 WebView2가 아직 종료되지 않았습니다. 열린 창을 확인한 뒤 다시 시도해 주세요.".into());
    }
    Ok(())
}

pub fn run_helper(args: &[String]) -> bool {
    if args.first().map(String::as_str) != Some("--profile-backup-job") { return false; }
    if args.len() != 2 { return true; }
    let path = PathBuf::from(&args[1]);
    let result = fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Job>(&b).ok());
    let Some(job) = result else { return true };
    let Some(dir) = path.parent() else { return true };
    let handles = std::iter::once(job.parent).chain(job.engines.iter().copied()).map(process).collect::<Result<Vec<_>,_>>();
    let Ok(handles) = handles else { return true };
    if fs::write(dir.join("ready"), b"ready").is_err() { return true; }
    // Acquire handles while the caller is alive, so PID reuse cannot change what we wait for.
    if wait(&handles[0], 90).is_err() { return true; }
    let progress = Progress::start(&job.mode);
    let operation = (|| -> Result<Value,String> {
        for handle in handles.iter().skip(1) { wait(handle, 90)?; }
        let _reservation = instance::reserve_for(&job.profile).map_err(|_| "RUB가 다시 열렸습니다. 브라우저에서 백업을 다시 실행해 주세요.")?;
        let report = if job.mode == "export" {
            backup::create(&job.profile, &job.archive)?;
            json!({"state":"exported","path":job.archive})
        } else if job.mode == "restore" {
            let report = backup::restore(&job.profile, &job.archive)?;
            json!({"state":"restored","path":job.archive,"previous_profile":report.previous_profile})
        } else {
            return Err("알 수 없는 백업 작업입니다.".into());
        };
        let bytes = serde_json::to_vec(&report).map_err(|e| e.to_string())?;
        util::write_atomic(&job.profile.join(STATUS), &bytes).map_err(|e| e.to_string())?;
        Ok(report)
    })();
    if let Err(error) = operation {
        // A pending transaction may intentionally have no directory at the
        // original location. Never create one and mask startup recovery.
        if job.profile.is_dir() && !backup::recovery_pending(&job.profile) {
            if let Ok(bytes) = serde_json::to_vec(&json!({"state":"error","error":error,"path":job.archive})) {
                let _ = util::write_atomic(&job.profile.join(STATUS), &bytes);
            }
        } else if std::env::var_os("RUB_DATA_DIR").is_none() {
            unsafe { MessageBoxW(None, &HSTRING::from(error), &HSTRING::from("RUB 프로필 복구"), windows::Win32::UI::WindowsAndMessaging::MB_OK | MB_ICONWARNING); }
        }
    }
    drop(progress);
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(dir.join("ready"));
    let _ = fs::remove_dir(dir);
    if let Ok(exe) = std::env::current_exe() {
        if let Ok(mut browser) = Command::new(&exe).arg("--restore").spawn() {
            let deadline = Instant::now() + Duration::from_secs(30);
            while instance::owner_for(&job.profile) != Some(browser.id()) {
                if browser.try_wait().ok().flatten().is_some() || Instant::now() > deadline { return true; }
                std::thread::sleep(Duration::from_millis(50));
            }
            for id in &job.web_apps {
                if id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit()) && crate::webapp::launch(id).is_some() {
                    let _ = Command::new(&exe).arg(format!("--web-app={id}")).spawn();
                }
            }
        }
    }
    true
}
