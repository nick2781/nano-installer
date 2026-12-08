#[path = "../../build-support/windows_stub_manifest.rs"]
mod windows_stub_manifest;

fn main() {
    windows_stub_manifest::embed_stub_manifest();
}
