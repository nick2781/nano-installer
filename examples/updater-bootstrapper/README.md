# Payload-less Updater / Bootstrapper Example

This example demonstrates how to build a standalone script + GPUI executable (such as an application `UpdateTool.exe` or online web installer) with **no embedded `resources.payload_file`** and **no embedded uninstaller**.

## Composable Mechanisms Used

1. **Pre-UI Bootstrap Hook** (`scripts/bootstrap.rhai`): parses custom CLI flags (`--url`, `--sha256`, `--out`, `--log`, `--silent`, `--launch`), acquires a single-instance named mutex (`try_acquire_mutex`), chooses `headless` vs `auto_progress` mode, and terminates early with explicit exit codes (`10`, `11`).
2. **Frameless GPUI Progress Window** (`layouts/progress.json`): uses `chrome: "frameless"`, `corner_radius`, `background_bind`, `overlay_gradient`, `stack` + `positioned` overlay controls, and live `state:*` bindings.
3. **Network & Verification Primitives** (`scripts/install.rhai`): streams downloads with progress (`download_file_with_hash_and_progress`), optionally verifies Authenticode signatures (`verify_signature`), and launches the updated binary as the desktop user (`launch_as_user`).
4. **Build-Time Overrides & Uninstaller Reuse** (for multi-channel full installers):
   ```powershell
   # First channel build: export signed uninstaller once
   nano-installer-cli build --project path/to/project --set tap.channel=sem-001 --export-uninstaller dist/uninst.exe

   # Subsequent channel builds: reuse uninstaller, skip re-signing it
   nano-installer-cli build --project path/to/project --set tap.channel=sem-002 --reuse-uninstaller dist/uninst.exe
   ```
