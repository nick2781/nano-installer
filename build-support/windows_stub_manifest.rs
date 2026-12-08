use std::path::PathBuf;

/// Embeds the minimal Windows 10+ ComCtl32 v6 manifest into raw runtime stub
/// binaries so standalone invocations (such as `--extract` smoke tests and
/// delta-update extraction) can resolve `comctl32.dll` v6 exports (`TaskDialogIndirect`)
/// imported by `gpui-kit`. When the builder packages a project, `manifest.rs`
/// replaces this baseline `RT_MANIFEST` with the project's configured manifest.
pub fn embed_stub_manifest() {
    println!("cargo:rerun-if-changed=../../build-support/windows_stub_manifest.rs");
    println!("cargo:rerun-if-changed=../../build-support/windows_stub_manifest.xml");
    if !cfg!(target_os = "windows")
        || std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
    {
        return;
    }
    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let manifest_path = manifest_dir.join("../../build-support/windows_stub_manifest.xml");
    let canonical = manifest_path.canonicalize().unwrap_or(manifest_path);
    let display = canonical.display().to_string();
    // MSVC link.exe rejects the extended-length `\\?\` prefix returned by canonicalize().
    let link_path = display.strip_prefix(r"\\?\").unwrap_or(&display);
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{link_path}");
}
