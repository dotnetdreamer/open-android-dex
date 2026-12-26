//! Puts the icons, the version and the manifest into the program (tray.rc).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        for f in ["tray.rc", "tray.manifest", "icons/phone.ico", "icons/tray.ico", "../open-android-dex-tauri/src-tauri/icons/icon.ico"] {
            println!("cargo:rerun-if-changed={f}");
        }
        // 0.3.41 as Windows' four numbers: 0,3,41,0.
        let version = format!("OADX_VERSION={},0", env!("CARGO_PKG_VERSION").replace('.', ","));
        embed_resource::compile("tray.rc", [version]).manifest_required().expect("the program's icons and manifest");
    }
}
