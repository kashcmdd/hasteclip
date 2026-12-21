//! Windows: the app icon (Explorer, Start menu, the installer's shortcuts) and
//! version details, built into the .exe.
//!
//! `hw_decode`: the platform has an in-process video decoder
//! (`capture::decode`) for playback, scrubbing and the filmstrip: the
//! graphics card's on Windows and macOS, libavcodec's on Linux.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(hw_decode)");
    // Build scripts run on the host, so `cfg!(windows)` is false when
    // cross-compiling from Linux to Windows (cargo-xwin). Use Cargo's target
    // variable so the .exe still gets its icon and version resource.
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if matches!(target_os.as_str(), "windows" | "macos" | "linux") {
        println!("cargo::rustc-cfg=hw_decode");
    }
    if target_os == "windows" {
        println!("cargo:rerun-if-changed=assets/icon.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico").set("ProductName", "NitroClip").set("FileDescription", "NitroClip");
        res.compile().expect("embedding the Windows icon");
    }
}
