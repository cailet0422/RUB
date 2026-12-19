//! Child setup is scoped to the launched process, including plugin discovery.
use crate::{ENGINE, SCANNER, invalid};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::Path;
use std::process::Command;

pub fn wait_for_child(exe: &Path, args: &[OsString]) -> bool {
    if exe
        .file_name()
        .is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().contains("setup"))
    {
        return true;
    }
    args.iter()
        .take_while(|s| s != &OsStr::new("--single-argument"))
        .any(|arg| {
            let arg = arg.to_string_lossy();
            matches!(
                arg.as_ref(),
                "--media-info"
                    | "--rub-update-probe"
                    | "--rub-update-cleanup"
                    | "--install"
                    | "--uninstall"
                    | "--profile-backup-job"
                    | "--backup"
                    | "--content-process"
            ) || arg.starts_with("--backup-")
        })
}

pub fn child(exe: &Path, runtime: &Path, args: &[OsString]) -> io::Result<Command> {
    if !exe.is_absolute() || !runtime.is_absolute() {
        return Err(invalid(
            "Expected absolute RUB executable and runtime paths",
        ));
    }
    let plugins = runtime.join("plugins");
    let scanner = runtime.join(SCANNER);
    let registry = runtime.with_extension("registry.bin");
    let mut paths = vec![runtime.to_owned()];
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .filter(|s| s.is_absolute())
            .ok_or_else(|| invalid("SystemRoot is missing"))?;
        paths.push(root.join("System32"));
        paths.push(root);
    }
    #[cfg(not(windows))]
    paths.extend(["/usr/bin".into(), "/bin".into()]);
    let search = std::env::join_paths(paths).map_err(|_| invalid("Invalid RUB runtime path"))?;
    let mut cmd = Command::new(runtime.join(ENGINE));
    // A restart, updater or backup job can launch a second bundle from
    // inside the first one. Preserve the original tool search path through
    // those hops without adding its directories to DLL lookup.
    let user_path = std::env::var_os("RUB_USER_PATH")
        .or_else(|| std::env::var_os("PATH"))
        .unwrap_or_default();
    cmd.args(args)
        .env("RUB_BUNDLE_EXE", exe)
        .env("RUB_USER_PATH", user_path)
        .env("PATH", search)
        .env_remove("GSTREAMER_1_0_ROOT_MSVC_X86_64")
        .env_remove("GSTREAMER_ROOT")
        .env_remove("GST_PLUGIN_LOADING_WHITELIST")
        .env_remove("GST_REGISTRY_UPDATE")
        .env_remove("GST_TRACERS");
    for suffix in ["", "_1_0"] {
        cmd.env_remove(format!("GST_PLUGIN_PATH{suffix}"))
            .env(format!("GST_PLUGIN_SYSTEM_PATH{suffix}"), &plugins)
            .env(format!("GST_PLUGIN_SCANNER{suffix}"), &scanner)
            .env(format!("GST_REGISTRY{suffix}"), &registry);
    }
    // A future update must remain relocatable if invoked by a bundled child.
    // The launcher itself is statically linked and needs no inherited GST path.
    Ok(cmd)
}
