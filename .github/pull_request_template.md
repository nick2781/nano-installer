## What this changes

<!-- One or two sentences. If it fixes an issue, write "Fixes #123" on its own line. -->

## How it was checked

<!-- Which of these ran, and what the result was. Delete the ones that do not apply. -->

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --locked --workspace --all-targets -- -D warnings`
- [ ] `.\scripts\run_tests.ps1`
- [ ] `.\scripts\run_e2e_setup.ps1` (rebuilt the builder and all three stubs first)
- [ ] `.\scripts\build.ps1` and a setup installed on a machine, if the change reaches the packaged product
- [ ] `.\scripts\audit_application_manifest.ps1` if the change touches manifest generation or setup packaging

## Things this project asks for

- [ ] No new dependency crosses a crate boundary it should not: LZMA stays out of the ZIP and uninstaller crates, ZIP stays out of the LZMA and uninstaller crates, archives stay out of the uninstaller, and eframe/egui stay in `nano-installer-gui`.
- [ ] Published executables target `x86_64-pc-windows-msvc` (Windows 10 build 1803+ x64) on stable Rust; no 32-bit or ANSI artifact was introduced.
- [ ] If I changed a configuration key, `site/src/content/{docs,zh-CN}/reference/configuration.mdx` says so in both languages.
- [ ] If I changed the plugin ABI, the change only appends to the host table and `include/nano_plugin.h` still matches `crates/nano-installer-core/src/plugin.rs` field for field.
- [ ] A documentation change is in both `site/src/content/docs` and `site/src/content/zh-CN`; no generated file under `target/` or an example `dist/` is committed.
