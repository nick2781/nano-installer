/// Baseline stub manifest hook.
///
/// With `gpui-kit 1.0.0` using the official `gpui-pre` (`gpui 0.3.0`) backend,
/// `gpui`'s build script already embeds a Windows 10+ ComCtl32 v6 / PerMonitorV2 /
/// `asInvoker` `RT_MANIFEST` (ID 1) into every stub binary. Passing an extra
/// `/MANIFEST:EMBED` here would collide with it (`CVT1100`). When the builder
/// packages a project, `manifest.rs` still replaces that baseline `RT_MANIFEST`
/// with the project's configured manifest.
pub fn embed_stub_manifest() {
    println!("cargo:rerun-if-changed=../../build-support/windows_stub_manifest.rs");
}
