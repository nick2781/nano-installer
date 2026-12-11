<h1 align="center"><img src="assets/nano-technology.png" width="48" height="48" align="texttop" alt="Nano Installer icon"> Nano Installer</h1>

<p align="center"><b>Modern, declarative Windows 10+ installer, uninstaller, and standalone updater builder in Rust.</b></p>

<p align="center">
  <b>English</b> |
  <a href="README.zh-CN.md">简体中文</a> |
  <a href="https://nick2781.github.io/nano-installer/">Documentation</a> |
  <a href="https://github.com/nick2781/nano-installer/releases/latest">Releases</a>
</p>

<p align="center">
  <a href="https://github.com/nick2781/nano-installer/actions/workflows/ci.yml"><img src="https://github.com/nick2781/nano-installer/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <a href="https://github.com/nick2781/nano-installer/releases/latest"><img src="https://img.shields.io/github/v/release/nick2781/nano-installer?label=release" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT License"></a>
</p>

One project folder in, one branded Windows `.exe` out — whether you are shipping a full desktop setup, an incremental delta update, a multi-channel CI matrix, or a payload-less standalone `UpdateTool.exe`. No NSIS scripting quirks, no Electron/WebView runtime prerequisite for the installer UI, and no host framework for end users to install first.

> **Platform baseline:** **Windows 10 (build 1803+) x64 or later.** Generated setups, updaters, and MSI wrappers are unsigned by default; plug your code-signing command into `finalize.installer` and `finalize.uninstaller` before public distribution. See [production status](site/src/content/docs/project/status.mdx) for verified test coverage and boundaries.

<p align="center">
  <img src="assets/setup-welcome-en-US.png" alt="Installer welcome page built from examples/TapTap" width="720">
</p>

<p align="center"><sub>Captured directly from the runtime via <code>scripts/capture_setup_snapshots.ps1</code> (<code>examples/TapTap</code>).</sub></p>

---

## Why Nano Installer

| Capability | What it gives your product |
| --- | --- |
| **GPUI Declarative JSON UI + XML Compatibility** | Build modern frameless Windows 10/11 wizards with `layouts/*.json` (`gpui-kit`): rounded corners, custom backdrops & gradient overlays, runtime dynamic hero skins (`set_ui_image`), scrollable dropdowns, light/dark/system themes, brand accent colors, and multi-button modal dialogs (`show_dialog`) — while keeping legacy XML layouts working. |
| **Single-File Setup & Deduplicated Uninstaller** | Ships one self-contained `.exe` with your icon, PE version metadata (`project.file_version` + decoupled `project.file_version_string`), and UAC manifest. The embedded uninstaller shares the installer's runtime via an `NVPATCH1` self-patch, eliminating duplicate runtime weight. |
| **Payload-Less Bootstrapper & Updater Mode** | Omit `resources.payload_file` to build a lightweight standalone downloader / `UpdateTool.exe` with WinHTTP streaming progress (`download_text`), `max_body_bytes` caps, split connect/receive timeouts, MD5/SHA-256 verification, and Windows Authenticode signer checks (`verify_signature`). |
| **Programmable Rhai Lifecycle** | Script pre-UI decisions in `scripts/bootstrap.rhai` (CLI parsing, single-instance mutexes, `wizard` / `headless` / `auto_progress` mode switching, custom exit codes via `exit_with`), plus `pages.rhai`, `install.rhai`, and `uninstall.rhai` with native `parse_json`, `get_locale()`, `t(key)`, registry, service, shortcut, process, and manifest-less legacy uninstall primitives. |
| **CI-First, Zero Source-Tree Mutation** | Pass `--payload <archive>`, `--tools-dir <dir>`, and `--set key=value` directly in CI without copying artifacts into your project directory. Batch channel builds export once (`--export-uninstaller`) and reuse (`--reuse-uninstaller`) a pre-signed `uninst.exe` across every channel. |
| **Fast Fail & Production Resilience** | `inspect` and `build` audit `installer_config.json`, validate every `.rhai` script for syntax errors before packing, retry transient AV/Defender locks during PE resource updates, support `--delta-from` differential updates, `--msi` wrapping, and C ABI plugins ([`include/nano_plugin.h`](include/nano_plugin.h)). |
| **Visual Builder or CLI** | Ship from CI with `nano-installer-native-x64.exe` or author locally in `nano-installer-gui-x64.exe` (both powered by the exact same core engine). |

---

## Quick Start

Nothing to install and nothing to compile. Download the latest archive from [**Releases**](https://github.com/nick2781/nano-installer/releases/latest) (includes the CLI, GUI builder, all three runtime stubs, `SHA256SUMS.txt`, and GitHub build provenance attestations).

### 1. Validate and build a setup

```powershell
# Inspect config, layouts, locales, and Rhai script syntax
.\nano-installer-native-x64.exe inspect --project .\my-app --payload .\dist\app.7z

# Build a branded setup without mutating the project directory
.\nano-installer-native-x64.exe build `
  --project .\my-app `
  --payload .\dist\app.7z `
  --output .\dist\MyApp_Setup.exe `
  --set project.version=2026.12.11-rel.1 `
  --set project.file_version=2026.12.11.1
```

### 2. Batch channel builds (sign `uninst.exe` once, reuse everywhere)

```powershell
# First channel: build and export finalized uninst.exe
.\nano-installer-native-x64.exe build `
  --project .\my-app `
  --payload .\dist\app.7z `
  --output .\dist\MyApp_default.exe `
  --set project.comments=ch:default `
  --export-uninstaller .\tmp\uninst.exe

# Subsequent channels: reuse the exact signed uninst.exe
.\nano-installer-native-x64.exe build `
  --project .\my-app `
  --payload .\dist\app.7z `
  --output .\dist\MyApp_partner.exe `
  --set project.comments=ch:partner `
  --reuse-uninstaller .\tmp\uninst.exe
```

### 3. Build a standalone payload-less updater (`UpdateTool.exe`)

```powershell
.\nano-installer-native-x64.exe build `
  --project .\examples\updater-bootstrapper `
  --output .\dist\UpdateTool.exe
```

Prefer a desktop UI? Launch `nano-installer-gui-x64.exe` from the same release, or follow the [Quick Start Guide](site/src/content/docs/quick-start.mdx).

---

## Project Layout

```text
MyApp/
  installer_config.json     product metadata, versions, UI theme, shortcuts, signing hooks
  layouts/                  declarative JSON (GPUI) or XML pages: welcome, progress, finish, uninstall
  assets/                   icons (.ico), backgrounds, logos (1x and @2x)
  locales/                  one UTF-8 JSON file per language (en-US.json, zh-CN.json, ...)
  scripts/
    bootstrap.rhai          optional pre-UI hook: CLI args, mutex, mode, locale, dynamic hero skin
    pages.rhai              optional page transition hooks
    install.rhai            optional custom install / update / prerequisite workflow
    uninstall.rhai          optional custom uninstall & legacy manifest-less cleanup
  payload/app.7z            optional in-project archive (or pass externally via --payload)
```

### Included Examples

| Example | Highlights |
| --- | --- |
| [`examples/gpui-modern`](examples/gpui-modern) | Modern declarative JSON (`gpui-kit`) wizard with theme/accent customization |
| [`examples/updater-bootstrapper`](examples/updater-bootstrapper) | Payload-less standalone updater with WinHTTP progress, hash, and Authenticode verification |
| [`examples/TapTap`](examples/TapTap) | Full multi-language branded setup/uninstaller reference |
| [`examples/nsis-migration`](examples/nsis-migration) | Reference migration layout for teams moving off NSIS |
| [`examples/plugin-c`](examples/plugin-c) | Native C ABI DLL plugin compiled against [`include/nano_plugin.h`](include/nano_plugin.h) |

See [`examples/README.md`](examples/README.md) for walkthroughs of every example.

---

## Documentation

Full bilingual documentation is published at **https://nick2781.github.io/nano-installer/** (with per-page Markdown copies, `/llms.txt`, and `/llms-full.txt`):

- [Quick Start](site/src/content/docs/quick-start.mdx) &middot; [Configuration Reference](site/src/content/docs/reference/configuration.mdx) &middot; [Page Layout](site/src/content/docs/guides/page-layout.mdx) &middot; [Languages](site/src/content/docs/guides/languages.mdx)
- [Custom Steps (Rhai)](site/src/content/docs/guides/custom-steps.mdx) &middot; [Plugins (C ABI)](site/src/content/docs/guides/plugins.mdx) &middot; [Visual Builder](site/src/content/docs/guides/visual-builder.mdx) &middot; [Migrating from NSIS](site/src/content/docs/guides/migrating-from-nsis.mdx)
- Maintainer docs: [Architecture](site/src/content/docs/reference/architecture.mdx) &middot; [Build & Release](site/src/content/docs/reference/build-and-release.mdx) &middot; [Production Status](site/src/content/docs/project/status.mdx)

---

## Contributing, Security & License

- **Pull requests**: `main` accepts changes via PR only. See [CONTRIBUTING.md](CONTRIBUTING.md) for local build commands and required CI checks.
- **Bug reports**: Use the [issue forms](.github/ISSUE_TEMPLATE) and attach the version and runtime log.
- **Security**: Report vulnerabilities privately via [SECURITY.md](SECURITY.md).
- **Code signing**: Upstream releases ship unsigned (with `SHA256SUMS.txt` and GitHub build provenance attestations); details and signing policy are in [CODE_SIGNING.md](CODE_SIGNING.md).
- **Community**: Everyone participating here follows [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
- **License**: The Rust source code is [MIT licensed](LICENSE). Trademarks, artwork, and copy under `examples/TapTap` (and the screenshots in `assets/`) belong to 易玩（上海）网络科技有限公司 and are not MIT-licensed.
