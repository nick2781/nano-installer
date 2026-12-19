include!("../../build-support/windows_tool_icon.rs");

const BRAND_PNG: &[u8] = include_bytes!("../../assets/nano-technology.png");
const BRAND_PNG_PATH: &str = "../../assets/nano-technology.png";

fn main() {
    embed_tool_icon(
        BRAND_PNG,
        BRAND_PNG_PATH,
        "nano-installer-gui.ico",
        "nano-installer visual builder",
        "nano-installer-gui.exe",
        false,
    );

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let out_dir = std::path::PathBuf::from(
            std::env::var_os("OUT_DIR").expect("OUT_DIR must be set by Cargo"),
        );
        let version = env!("CARGO_PKG_VERSION");
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Nano Installer</string>
    <key>CFBundleDisplayName</key>
    <string>Nano Installer</string>
    <key>CFBundleShortVersionString</key>
    <string>{version}</string>
    <key>CFBundleVersion</key>
    <string>{version}</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
"#
        );
        let plist_path = out_dir.join("Info.plist");
        std::fs::write(&plist_path, plist).expect("write macOS Info.plist");
        println!(
            "cargo:rustc-link-arg-bin=nano-installer-gui=-Wl,-sectcreate,__TEXT,__info_plist,{}",
            plist_path.display()
        );
    }
}
