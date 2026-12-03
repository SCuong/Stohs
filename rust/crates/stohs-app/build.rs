fn main() {
    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_TARGET_OS").as_deref() == Some(std::ffi::OsStr::new("windows")) {
        println!("cargo:rerun-if-changed=../../assets/icons/stohs.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icons/stohs.ico");
        res.set("ProductName", "Stohs");
        res.set(
            "FileDescription",
            "Stohs — Native Rust Screen Capture Utility",
        );
        if let Err(err) = res.compile() {
            println!("cargo:warning=winresource skipped: {err}");
        }
    }
}
