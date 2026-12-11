<div align="center">

<img src="assets/nano-technology.png" width="88" height="88" alt="Nano Installer">

# Nano Installer

**Modern, declarative Windows 10+ installer, uninstaller & standalone updater builder in Rust.**

<p>
  <a href="https://github.com/nick2781/nano-installer/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/nick2781/nano-installer/ci.yml?branch=main&style=flat-square&label=CI" height="20" alt="CI"></a>
  <a href="https://github.com/nick2781/nano-installer/releases/latest"><img src="https://img.shields.io/github/v/release/nick2781/nano-installer?style=flat-square&label=Release&color=0ea5e9" height="20" alt="Release"></a>
  <a href="https://nick2781.github.io/nano-installer/reference/windows-compatibility/"><img src="https://img.shields.io/badge/Platform-Windows%2010%2B%20x64-2563eb?style=flat-square" height="20" alt="Windows 10+ x64"></a>
  <a href="https://github.com/nick2781/nano-installer/blob/main/LICENSE"><img src="https://img.shields.io/github/license/nick2781/nano-installer?style=flat-square&label=License&color=10b981" height="20" alt="MIT License"></a>
</p>

<p>
  <b>English</b> &nbsp;·&nbsp;
  <a href="README.zh-CN.md">简体中文</a> &nbsp;·&nbsp;
  <a href="https://nick2781.github.io/nano-installer/"><b>Documentation ↗</b></a> &nbsp;·&nbsp;
  <a href="https://nick2781.github.io/nano-installer/quick-start/">Quick Start ↗</a> &nbsp;·&nbsp;
  <a href="https://github.com/nick2781/nano-installer/releases/latest">Releases ↗</a>
</p>

<br>

<img src="assets/setup-welcome-en-US.png" alt="Branded installer welcome page built with Nano Installer" width="740">

<p><sub>One declarative project folder in, one branded native Windows <code>.exe</code> out — no NSIS scripts, no bundled browser runtime.</sub></p>

</div>

---

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Native GPUI Wizard</h3>
      Frameless Windows 10/11 pages in declarative JSON (<code>gpui-kit</code>) with light/dark/system themes, brand accents, dynamic banners, and XML layout compatibility.
    </td>
    <td width="50%" valign="top">
      <h3>Single-File &amp; Deduplicated</h3>
      Self-contained <code>.7z</code> / <code>.zip</code> setup with safe in-place upgrades, rollback on failure, and a shared-runtime embedded uninstaller.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Standalone Updater &amp; Delta</h3>
      Build lightweight payload-less downloaders (<code>UpdateTool.exe</code>) with progress, hash &amp; Authenticode checks, or ship verified incremental delta updates.
    </td>
    <td width="50%" valign="top">
      <h3>Scriptable &amp; CI-Native</h3>
      Customize pre-UI, install, and uninstall flows with Rhai scripts or C ABI plugins; pass external payloads and reuse one signed uninstaller across channels.
    </td>
  </tr>
</table>

## Quick Start

Download the latest release from [**GitHub Releases**](https://github.com/nick2781/nano-installer/releases/latest) — no Rust toolchain required.

```powershell
# Inspect configuration, layouts, locales, and Rhai scripts
.\nano-installer-cli-<version>-windows-x64.exe inspect --project .\my-app --payload .\dist\app.7z

# Build a single branded installer without mutating your project folder
.\nano-installer-cli-<version>-windows-x64.exe build --project .\my-app --payload .\dist\app.7z --output .\dist\MyApp_Setup.exe
```

Prefer a desktop UI? Launch `Nano-Installer-<version>-windows-x64.exe` (Windows) or `Nano-Installer-<version>-macos-arm64.dmg` (macOS) from the same release, or follow the [**Quick Start Guide →**](https://nick2781.github.io/nano-installer/quick-start/)

## Documentation

Everything — configuration, layouts, scripting, signing, and NSIS migration — lives on the [**Documentation Site**](https://nick2781.github.io/nano-installer/) (with Markdown copies and `/llms.txt`):

| Area | Links |
| --- | --- |
| **Get Started** | [Quick Start](https://nick2781.github.io/nano-installer/quick-start/) · [Visual Builder](https://nick2781.github.io/nano-installer/guides/visual-builder/) · [Examples](examples/README.md) |
| **Customize** | [Page Layout](https://nick2781.github.io/nano-installer/guides/page-layout/) · [Languages](https://nick2781.github.io/nano-installer/guides/languages/) · [Custom Steps (Rhai)](https://nick2781.github.io/nano-installer/guides/custom-steps/) · [Plugins (C ABI)](https://nick2781.github.io/nano-installer/guides/plugins/) |
| **Ship & Migrate** | [Distribution & Signing](https://nick2781.github.io/nano-installer/guides/distribution/) · [CLI Reference](https://nick2781.github.io/nano-installer/reference/cli/) · [Configuration](https://nick2781.github.io/nano-installer/reference/configuration/) · [Migrating from NSIS](https://nick2781.github.io/nano-installer/guides/migrating-from-nsis/) |
| **Project** | [Architecture](https://nick2781.github.io/nano-installer/project/architecture/) · [Production Status](https://nick2781.github.io/nano-installer/project/status/) · [Changelog](CHANGELOG.md) |

---

> **Note:** Targets **Windows 10 (build 1803+) x64** and later. Upstream releases and generated setups are unsigned by default — plug your signing command into `finalize.installer` / `finalize.uninstaller` before public distribution (see [CODE_SIGNING.md](CODE_SIGNING.md)).

[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [MIT License](LICENSE) *(Rust source is MIT-licensed; `examples/TapTap` branding & screenshots in `assets/` belong to 易玩（上海）网络科技有限公司).*
