fn main() {
    // Embed the app icon + manifest into the exe (Windows only).
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("Assets/app-icon.ico");
        res.set_manifest_file("app.manifest");
        res.set("ProductName", "Light Up The Town Mod Injector");
        res.set("FileDescription", "Light Up The Town Mod Injector");
        res.set("InternalName", "LuttInjector");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed Windows resources: {e}");
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=app.manifest");
}
