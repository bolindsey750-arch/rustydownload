fn main() {
    println!("cargo:rerun-if-changed=../../packaging/icon.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("../../packaging/icon.ico");
        r.set("ProductName", "rustydownload");
        r.set("FileDescription", "rustydownload");
        if let Err(e) = r.compile() {
            println!("cargo:warning=could not embed the app icon: {e}");
        }
    }
}
