# Examples

Each folder demonstrates a distinct capability of Nano Installer. All sample artwork, layouts, icons, and scripts are original and licensed under the repository's MIT License.

| Folder | What it is | What it proves |
| --- | --- | --- |
| [`custom-skin`](custom-skin/README.md) | A complete custom-skinned installer project (`Prism Studio`): XML pages, eleven languages, image assets at two densities, and both scripts | The end-to-end sample. The welcome page captures in the READMEs come from here, `scripts/capture_setup_snapshots.ps1` photographs every page it declares, and the suite inspects the project and places its first page's controls at 192 dpi |
| [`gpui-modern`](gpui-modern/installer_config.json) | A declarative JSON (`gpui-kit`) installer/uninstaller example | Modern themeable GPUI pages without writing XML layout coordinates |
| [`nsis-migration`](nsis-migration/README.md) | Two NSIS scripts — a representative one and one holding every construct NSIS documents — with the same product written as a Nano Installer project | Every row of the migration guide's mapping table. Neither script is runnable and neither installs anything: `scripts/check_nsi_migration.ps1` reads both with `-FailOnUnknown`, so a construct with no row fails the check instead of printing `unknown` |
| [`plugin-c`](plugin-c/README.md) | A plugin written in C, exporting plain `__cdecl` functions through `include/nano_plugin.h` | That the plugin ABI belongs to the header rather than to Rust. The suite installs one setup carrying this DLL and another carrying the Rust sample in `crates/nano-installer-plugin-sample`, and drives both |

Build the custom-skin example from the repository root:

```powershell
.\target\release\nano-installer-native-x64.exe build --project .\examples\custom-skin --payload .\path\to\app.7z
```

Note that `examples/custom-skin/payload/app.7z` is intentionally not tracked in Git. Provide any `.7z` archive via `--payload` or place one at `examples/custom-skin/payload/app.7z` before building. `scripts/capture_setup_snapshots.ps1` writes a throwaway placeholder for the README screenshots and deletes it afterward. The other examples need no payload at all.
