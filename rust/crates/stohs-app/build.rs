fn main() {
    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_TARGET_OS").as_deref() == Some(std::ffi::OsStr::new("windows")) {
        println!("cargo:rerun-if-changed=../../assets/icons/stohs.ico");
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bin=Stohs=/DELAYLOAD:mfplat.dll");
            println!("cargo:rustc-link-arg-bin=Stohs=/DELAYLOAD:mfreadwrite.dll");
            println!("cargo:rustc-link-arg-bin=Stohs=delayimp.lib");
        }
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
