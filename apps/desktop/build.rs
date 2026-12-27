fn main() {
    // Windows takes the window, taskbar and Explorer icon from the program file.
    // GPUI loads icon resource 1, which is the id `winresource` assigns.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../../assets/app-icon/relay.ico");
        if let Err(error) = winresource::WindowsResource::new()
            .set_icon("../../assets/app-icon/relay.ico")
            .compile()
        {
            println!("cargo:warning=the application icon was not embedded: {error}");
        }
    }
}
