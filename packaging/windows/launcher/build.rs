use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=RUB_LAUNCHER_MANIFEST");
    println!("cargo:rerun-if-env-changed=RUB_LAUNCHER_VERSION");
    println!("cargo:rerun-if-changed=../../../assets/icon/rub.ico");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("manifest.txt");
    if let Some(path) = env::var_os("RUB_LAUNCHER_MANIFEST") {
        let path = PathBuf::from(path);
        println!("cargo:rerun-if-changed={}", path.display());
        fs::copy(path, output).expect("read RUB bundle manifest");
    } else {
        // An unbundled test build and the archive generator have no payload.
        fs::write(output, "").unwrap();
    }
    if cfg!(windows) && env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let version = env::var("RUB_LAUNCHER_VERSION")
            .unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_owned());
        let mut parts = version
            .split(['.', '-', '+'])
            .filter_map(|s| s.parse::<u16>().ok());
        let number = (0..4).fold(0u64, |v, _| {
            (v << 16) | u64::from(parts.next().unwrap_or(0))
        });
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../../assets/icon/rub.ico");
        res.set("ProductName", "RUB");
        res.set("FileDescription", "RUB Web Browser");
        res.set("CompanyName", "RUB");
        res.set("LegalCopyright", "RUB contributors");
        res.set("OriginalFilename", "rub.exe");
        res.set("FileVersion", &version);
        res.set("ProductVersion", &version);
        res.set_version_info(winresource::VersionInfo::FILEVERSION, number);
        res.set_version_info(winresource::VersionInfo::PRODUCTVERSION, number);
        res.compile().expect("embed RUB icon and version resources");
    }
}
