<h1 align="center"><img src="assets/nano-technology.png" width="48" height="48" align="texttop" alt="Nano Installer icon"> Nano Installer</h1>

<p align="center"><b>Modern, declarative Windows 10+ installer, uninstaller, and standalone updater builder — written in Rust.</b></p>

<p align="center">
  <b>English</b> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="https://nick2781.github.io/nano-installer/">Documentation</a> ·
  <a href="https://github.com/nick2781/nano-installer/releases/latest">Releases</a>
</p>

<p align="center">
  <a href="https://github.com/nick2781/nano-installer/actions/workflows/ci.yml"><img src="https://github.com/nick2781/nano-installer/actions/workflows/ci.yml/badge.svg?branch=main" height="20" alt="CI status"></a>
  <a href="https://github.com/nick2781/nano-installer/releases/latest"><img src="https://img.shields.io/github/v/release/nick2781/nano-installer?label=release" height="20" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" height="20" alt="MIT License"></a>
</p>

Nano Installer turns a plain project folder into a single native Windows `.exe`. You declare your product metadata, UI pages, translations, and custom lifecycle logic as readable files, and Nano Installer packages them into a branded setup, an incremental update, or a standalone online downloader — without NSIS macro scripts, without bundling a browser engine, and without asking end users to install a runtime first.

<p align="center">
  <img src="assets/setup-welcome-en-US.png" alt="Branded welcome page built with Nano Installer from examples/TapTap" width="720">
</p>

<p align="center"><sub>Captured directly from the runtime on Windows using <code>examples/TapTap</code>.</sub></p>

---

## What You Can Ship

| Deliverable | What it solves |
| --- | --- |
| **Desktop Installer & Uninstaller** | Package your app archive (`.7z` or `.zip`) into a single branded `.exe` with a native modern wizard, safe in-place upgrades with rollback, and a deduplicated uninstaller that shares the installer runtime instead of doubling file size. |
| **Standalone Online Updater** | Omit the embedded app archive to build a lightweight downloader or `UpdateTool.exe` with live download progress, SHA-256/MD5 integrity verification, and Windows Authenticode signer checks. |
| **Incremental Delta Updates** | Ship only the files whose bytes changed between releases. Before writing anything, the updater verifies the installed baseline on disk and refuses to proceed if files were altered. |
| **Enterprise & Multi-Channel Builds** | Run silent unattended deployments, wrap builds in MSI when needed, pass payloads and version overrides directly from CI without mutating your repository, and sign `uninst.exe` once to reuse across every channel package. |

---

## Why Teams Pick Nano Installer

- **Modern native UI without browser bloat.** Build frameless, rounded Windows 10/11 wizards with declarative JSON layouts (`gpui-kit`), light/dark/system themes, brand accents, custom backdrops, dynamic hero banners, scrollable selectors, and branded dialogs — while keeping existing XML layouts working.
- **Declarative by default, programmable when it matters.** Most products need only a config file, layouts, and locale JSONs. When you need custom CLI flags, single-instance locks, pre-UI decisions, dynamic skins, or legacy uninstall cleanup, add sandboxed Rhai scripts or call into a native C ABI DLL plugin.
- **Built for real release pipelines.** Pre-build inspection catches invalid configuration, missing assets, and script syntax errors before packing. Your own certificate signing command plugs into `finalize.installer` and `finalize.uninstaller`, and transient antivirus file locks during PE resource updates are retried automatically.
- **One engine for CI and local authoring.** Automate builds with `nano-installer-native-x64.exe` in CI, or configure and preview projects visually in `nano-installer-gui-x64.exe`. Both tools drive the exact same build engine.

---

## Quick Start

Nothing to compile and no Rust toolchain required. Download the latest archive from [**Releases**](https://github.com/nick2781/nano-installer/releases/latest) — it includes the CLI, the visual builder, all three runtime stubs, `SHA256SUMS.txt`, and GitHub build provenance attestations.

Validate a project and build a setup in two commands:

```powershell
# 1. Check config, layouts, locales, and Rhai script syntax before packing
.\nano-installer-native-x64.exe inspect --project .\my-app --payload .\dist\app.7z

# 2. Build a single branded installer without modifying your project folder
.\nano-installer-native-x64.exe build `
  --project .\my-app `
  --payload .\dist\app.7z `
  --output .\dist\MyApp_Setup.exe
```

Prefer a desktop interface? Launch `nano-installer-gui-x64.exe` from the same release archive.

For multi-channel builds (`--export-uninstaller` / `--reuse-uninstaller`), delta packages (`--delta-from`), and standalone updaters, follow the [Quick Start Guide](site/src/content/docs/quick-start.mdx) and [CLI Reference](site/src/content/docs/reference/cli.mdx).

---

## Project Structure

Every installer project is a self-contained folder that stays clean in version control:

```text
my-app/
  installer_config.json   product identity, versions, theme, shortcuts, and signing hooks
  layouts/                declarative JSON (GPUI) or XML pages for install and uninstall
  assets/                 application icons (.ico), backdrops, and logos (1x and @2x)
  locales/                UTF-8 JSON translation tables (en-US.json, zh-CN.json, ...)
  scripts/                optional Rhai hooks (bootstrap, pages, install, uninstall)
  payload/app.7z          optional embedded archive (or pass externally via --payload)
```

### Examples

| Example | What it demonstrates |
| --- | --- |
| [`examples/gpui-modern`](examples/gpui-modern) | Modern declarative JSON (`gpui-kit`) wizard with theme and accent customization |
| [`examples/updater-bootstrapper`](examples/updater-bootstrapper) | Payload-less standalone updater with streaming download progress, hash checks, and signature verification |
| [`examples/TapTap`](examples/TapTap) | Multi-language branded setup and uninstaller reference |
| [`examples/nsis-migration`](examples/nsis-migration) | Side-by-side reference for teams migrating an existing product from NSIS |
| [`examples/plugin-c`](examples/plugin-c) | Native C ABI DLL plugin compiled against [`include/nano_plugin.h`](include/nano_plugin.h) |

See [`examples/README.md`](examples/README.md) for notes on building and adapting each example.

---

## Platform & Distribution Notes

- **Supported OS:** **Windows 10 (build 1803+) x64 and later** (Windows 10 and Windows 11).
- **Code signing:** Upstream releases ship unsigned alongside `SHA256SUMS.txt` and GitHub build provenance attestations. Generated installers, updaters, and MSI wrappers are also unsigned by default; connect your organization's signing tool through `finalize.installer` and `finalize.uninstaller` before public release. See [CODE_SIGNING.md](CODE_SIGNING.md) and [Distribution Guide](site/src/content/docs/guides/distribution.mdx).
- **Verification scope:** See [Production Status](site/src/content/docs/project/status.mdx) for what automated and real-machine tests cover and what your product's own release acceptance should verify.

---

## Documentation

Full bilingual documentation lives at **https://nick2781.github.io/nano-installer/** (with per-page Markdown copies, `/llms.txt`, and `/llms-full.txt`):

- **Getting started:** [Quick Start](site/src/content/docs/quick-start.mdx) · [Visual Builder](site/src/content/docs/guides/visual-builder.mdx) · [Distribution & Signing](site/src/content/docs/guides/distribution.mdx)
- **Authoring guides:** [Page Layout](site/src/content/docs/guides/page-layout.mdx) · [Languages](site/src/content/docs/guides/languages.mdx) · [Custom Steps (Rhai)](site/src/content/docs/guides/custom-steps.mdx) · [Plugins (C ABI)](site/src/content/docs/guides/plugins.mdx) · [Migrating from NSIS](site/src/content/docs/guides/migrating-from-nsis.mdx)
- **Reference & project:** [Configuration](site/src/content/docs/reference/configuration.mdx) · [CLI](site/src/content/docs/reference/cli.mdx) · [Architecture](site/src/content/docs/project/architecture.mdx) · [Build & Release](site/src/content/docs/reference/build-and-release.mdx) · [Production Status](site/src/content/docs/project/status.mdx)

---

## Contributing, Security & License

- **Pull requests:** `main` accepts changes through pull requests only. See [CONTRIBUTING.md](CONTRIBUTING.md) for local build commands and required checks.
- **Bug reports:** Open an issue using the [issue forms](.github/ISSUE_TEMPLATE) and attach the version and runtime log.
- **Security:** Report vulnerabilities privately by following [SECURITY.md](SECURITY.md).
- **Community:** Participation is governed by [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
- **License:** The Rust source code is [MIT licensed](LICENSE). Trademarks, artwork, and copy under `examples/TapTap` (including the screenshots in `assets/`) belong to 易玩（上海）网络科技有限公司 and are not covered by the MIT license.
