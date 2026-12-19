#[cfg(feature = "pack")]
use rub_launcher::cache;
use rub_launcher::{Manifest, launch};
use std::ffi::OsString;
#[cfg(feature = "pack")]
use std::fs;
use std::path::Path;
#[cfg(feature = "pack")]
use std::path::PathBuf;
#[cfg(feature = "pack")]
use std::process::Command;

#[test]
fn waits_for_helper_modes_but_detaches_browser() {
    for mode in [
        "--install",
        "--uninstall",
        "--rub-update-probe",
        "--rub-update-cleanup",
        "--media-info",
        "--backup-profile",
        "--profile-backup-job",
        "--content-process",
    ] {
        assert!(launch::wait_for_child(Path::new("rub.exe"), &[mode.into()]));
    }
    assert!(launch::wait_for_child(Path::new("RUB-SeTUp.exe"), &[]));
    assert!(!launch::wait_for_child(
        Path::new("rub.exe"),
        &["--restore".into()]
    ));
    assert!(!launch::wait_for_child(
        Path::new("rub.exe"),
        &["--single-argument".into(), "--install".into()]
    ));
}

#[test]
fn rejects_untrusted_paths_and_aliases() {
    let hash = "a".repeat(64);
    let mut text = format!("RUB-runtime-v1 {hash} 1\n");
    for name in [
        "rub-engine.exe",
        "gst-plugin-scanner.exe",
        "NOTICE.txt",
        "libEGL.dll",
        "libGLESv2.dll",
        "plugins/gstapp.dll",
    ] {
        text += &format!("{name} {hash} 1\n");
    }
    assert!(Manifest::parse(&text).is_ok());
    for name in [
        "C:/windows.dll",
        "../escape.dll",
        "/absolute.dll",
        "plugins/../x.dll",
        "plugins/gst.dll:ADS",
        "plugins/gst/extra.dll",
        "plugins\\gst.dll",
        "LPT3.dll",
        "con.dll",
        "libegl.dll",
        "plugins/gstApp.dll",
        "license.exe",
    ] {
        assert!(
            Manifest::parse(&format!("{text}{name} {hash} 1\n")).is_err(),
            "{name}"
        );
    }
}

#[test]
fn forwards_arguments_and_isolates_plugin_search() {
    let dir = std::env::current_dir().unwrap();
    let outer = dir.join("RUB 이름.exe");
    let runtime = dir.join("sha256");
    let args = [OsString::from("a b"), "".into(), "é\\\"z".into()];
    let cmd = launch::child(&outer, &runtime, &args).unwrap();
    assert_eq!(cmd.get_program(), runtime.join("rub-engine.exe"));
    assert!(cmd.get_args().eq(args.iter()));
    let env: std::collections::BTreeMap<_, _> = cmd.get_envs().collect();
    let value = |name: &str| env[std::ffi::OsStr::new(name)];
    assert_eq!(value("RUB_BUNDLE_EXE"), Some(outer.as_os_str()));
    assert_eq!(value("GST_PLUGIN_PATH_1_0"), None);
    assert_eq!(
        value("GST_PLUGIN_SYSTEM_PATH_1_0"),
        Some(runtime.join("plugins").as_os_str())
    );
    assert_eq!(
        value("GST_PLUGIN_SCANNER"),
        Some(runtime.join("gst-plugin-scanner.exe").as_os_str())
    );
}

#[cfg(feature = "pack")]
struct Fixture(PathBuf);
#[cfg(feature = "pack")]
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(feature = "pack")]
#[test]
fn verifies_published_files_and_racing_first_launch() {
    let dir = std::env::temp_dir().join(format!(
        "rub-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let _scratch = Fixture(dir.clone());
    let stage = dir.join("stage");
    let root = dir.join("cache");
    let binary = dir.join("rub.exe");
    fs::create_dir_all(stage.join("plugins")).unwrap();
    for name in [
        "rub-engine.exe",
        "gst-plugin-scanner.exe",
        "NOTICE.txt",
        "libEGL.dll",
        "libGLESv2.dll",
        "plugins/gstapp.dll",
    ] {
        fs::write(stage.join(name), name).unwrap();
    }
    let archive = dir.join("payload");
    let index = dir.join("manifest");
    assert!(
        Command::new(env!("CARGO_BIN_EXE_rub-pack"))
            .args([stage, archive.clone(), index.clone()])
            .status()
            .unwrap()
            .success()
    );
    let text = fs::read_to_string(index).unwrap();
    let manifest = Manifest::parse(&text).unwrap();
    let mut bytes = b"stub".to_vec();
    bytes.extend(fs::read(archive).unwrap());
    fs::write(&binary, &bytes[..bytes.len() - 1]).unwrap();
    let install = || {
        cache::with_runtime(&binary, &root, &manifest, |dir| {
            let competing = fs::File::open(root.join("launch.lock"))?;
            assert!(
                competing.try_lock().is_err(),
                "released cache lock before engine spawn"
            );
            Ok(dir.to_owned())
        })
    };
    assert!(install().is_err());
    assert!(!root.join(&manifest.digest).exists());
    fs::write(&binary, &bytes).unwrap();
    std::thread::scope(|s| {
        for _ in 0..5 {
            s.spawn(|| {
                install().unwrap();
            });
        }
    });
    let runtime = install().unwrap();
    let engine = runtime.join("rub-engine.exe");
    fs::write(&engine, b"tampered!!exe!").unwrap();
    install().unwrap();
    assert_eq!(fs::read(&engine).unwrap(), b"rub-engine.exe");
    let unexpected = runtime.join("plugins/gstinjected.dll");
    fs::write(&unexpected, b"unknown").unwrap();
    assert!(install().is_err());
    assert_eq!(fs::read(&unexpected).unwrap(), b"unknown");
    #[cfg(unix)]
    {
        fs::remove_file(unexpected).unwrap();
        fs::remove_file(&engine).unwrap();
        std::os::unix::fs::symlink(&binary, &engine).unwrap();
        assert!(install().is_err());
    }
}
