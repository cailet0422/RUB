// Embeds the ruby icon and version info into rub.exe on Windows.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon/rub.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon/rub.ico");
    res.set("ProductName", "RUB");
    res.set("FileDescription", "RUB Web Browser");
    res.set("CompanyName", "RUB");
    res.set("LegalCopyright", "RUB contributors");
    res.set("OriginalFilename", "rub.exe");
    if let Err(e) = res.compile() {
        // A missing resource compiler only costs the exe icon; the window icons still work.
        println!("cargo:warning=icon resource not embedded: {e}");
    }
}
