//! Puts the app icon into fastText.exe when building on Windows. Nothing is
//! done anywhere else: on macOS the icon is in the app bundle
//! (`scripts/bundle-macos.sh`).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    windows_icon();
}

/// Compiles `resources/fastText.rc` (icon 1, `resources/AppIcon.ico`) and
/// links it into the app's binary. Without it Explorer shows a blank
/// program icon, and GPUI's windows and the taskbar show none.
#[cfg(windows)]
fn windows_icon() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let resources = std::path::Path::new("resources");
    for file in ["fastText.rc", "AppIcon.ico"] {
        println!("cargo:rerun-if-changed={}", resources.join(file).display());
    }
    // The resource compiler looks for the icon in the include folders.
    embed_resource::compile(
        resources.join("fastText.rc"),
        embed_resource::ParamsIncludeDirs([resources]),
    )
    .manifest_optional()
    .unwrap();
}
