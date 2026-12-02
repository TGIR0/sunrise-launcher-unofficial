//! Embeds Sunrise's icon (`assets/icons/sunrise.ico`) in the Windows executables, as icon
//! resource 1: Explorer and the task bar show it, and the window takes it as its icon.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        // Resolve imports before main from System32, never a nearby injector DLL (#13108).
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        // Unoptimised builds overflow Windows' default 1 MiB main-thread stack while the window
        // builds its first frame (0xC00000FD at start); release builds keep the default.
        if std::env::var("PROFILE").as_deref() == Ok("debug") {
            println!("cargo:rustc-link-arg-bins=/STACK:16777216");
        }
    }
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    // Optional build-time override for `crates/config`'s built-in Microsoft OAuth client ID.
    println!("cargo:rerun-if-env-changed=SUNRISE_MSA_CLIENT_ID");
    let icon = "sunrise.ico";
    let ico = format!("{dir}/assets/icons/{icon}");
    println!("cargo:rerun-if-changed={ico}");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon(&ico);
        resource.set("FileDescription", "Sunrise Launcher (Unofficial)");
        resource.set("ProductName", "Sunrise Launcher (Unofficial)");
        resource.set("InternalName", "sunrise-launcher");
        resource.set("OriginalFilename", "sunrise-launcher.exe");
        if let Err(e) = resource.compile() {
            panic!("embedding {ico}: {e}");
        }
    }
}
