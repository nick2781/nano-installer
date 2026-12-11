<h1 align="center"><img src="assets/nano-technology.png" width="48" height="48" align="texttop" alt="Nano Installer 图标"> Nano Installer</h1>

<p align="center"><b>基于 Rust 构建的现代、声明式 Windows 10+ 安装包、卸载程序与独立更新器打包引擎。</b></p>

<p align="center">
  <a href="README.md">English</a> ·
  <b>简体中文</b> ·
  <a href="https://nick2781.github.io/nano-installer/zh-CN/">在线文档</a> ·
  <a href="https://github.com/nick2781/nano-installer/releases/latest">版本发布</a>
</p>

<p align="center">
  <a href="https://github.com/nick2781/nano-installer/actions/workflows/ci.yml"><img src="https://github.com/nick2781/nano-installer/actions/workflows/ci.yml/badge.svg?branch=main" height="20" alt="CI 状态"></a>
  <a href="https://github.com/nick2781/nano-installer/releases/latest"><img src="https://img.shields.io/github/v/release/nick2781/nano-installer?label=release" height="20" alt="最新版本"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" height="20" alt="MIT 许可"></a>
</p>

Nano Installer 把一个声明式工程目录打包成单个原生 Windows `.exe`。你只需要用清晰的文件定义产品信息、界面页面、多语言文案和自定义安装逻辑，就能构建出品牌化的完整安装包、增量更新包或轻量独立更新器——告别难以维护的 NSIS 宏脚本，也不必为了美观界面塞进一整套浏览器运行时，终端用户无需预装任何框架。

<p align="center">
  <img src="assets/setup-welcome-zh-CN.png" alt="使用 Nano Installer 由 examples/TapTap 构建的安装包欢迎页" width="720">
</p>

<p align="center"><sub>上图由 <code>examples/TapTap</code> 在 Windows 运行时直接抓取，非设计稿。</sub></p>

---

## 你能用它交付什么

| 交付形态 | 解决什么问题 |
| --- | --- |
| **桌面安装包与卸载程序** | 将应用归档（`.7z` 或 `.zip`）打包为单个品牌 `.exe`，提供现代原生安装向导、支持失败回滚的就地升级，以及与安装包共享运行时的去重卸载程序，避免双份运行时膨胀体积。 |
| **独立在线更新器 / 微端引导器** | 不内置应用载荷即可构建轻量下载器或 `UpdateTool.exe`，内置实时下载进度、SHA-256/MD5 完整性校验与 Windows Authenticode 签名核验。 |
| **增量差分更新包** | 仅分发两个版本之间发生变化的文件。写入前会先核验本机已安装基线，发现文件被篡改时拒绝覆盖并提示使用完整包。 |
| **企业部署与多渠道 CI 打包** | 支持静默无人值守安装与 MSI 封装；可在 CI 中从外部直接传入载荷与版本覆盖参数而不污染源码目录，并支持卸载程序只签一次、跨全部渠道包复用。 |

---

## 为什么选择 Nano Installer

- **现代原生界面，不背浏览器包袱。** 基于 Rust 与声明式 JSON 界面引擎（`gpui-kit`）打造无边框圆角 Windows 10/11 向导，支持浅色/深色/跟随系统主题、品牌强调色、自定义背景、运行时动态头图、可滚动下拉框与品牌化弹窗，同时兼容既有 XML 布局。
- **默认声明式，复杂需求可编程。** 常规产品只需要配置文件、页面布局和多语言 JSON；当业务需要自定义命令行参数、单实例互斥、界面启动前决策、动态换肤或旧版历史目录清理时，可直接接入沙箱化的 Rhai 生命周期脚本或原生 C ABI 插件。
- **为真实发布流水线设计。** 打包前自动校验工程配置、资源引用和全部脚本语法，把低级失误挡在发布之前；通过 `finalize.installer` 与 `finalize.uninstaller` 无缝接入企业自有证书签名流程，写入 PE 资源时遇到杀软短暂占用会自动重试。
- **命令行与可视化构建同核驱动。** CI 流水线直接调用 `nano-installer-native-x64.exe`，本地配置与调试可使用 `nano-installer-gui-x64.exe`，两者共用同一套构建引擎。

---

## 快速开始

无需自行编译，也不需要安装 Rust 工具链。前往 [**版本发布**](https://github.com/nick2781/nano-installer/releases/latest) 下载最新压缩包，内含命令行构建器、可视化构建器、三个运行时 stub、`SHA256SUMS.txt` 以及 GitHub 构建来源证明。

两条命令即可完成校验与打包：

```powershell
# 1. 打包前检查配置、页面布局、多语言与 Rhai 脚本语法
.\nano-installer-native-x64.exe inspect --project .\my-app --payload .\dist\app.7z

# 2. 直接构建单个品牌安装包，不修改工程源码目录
.\nano-installer-native-x64.exe build `
  --project .\my-app `
  --payload .\dist\app.7z `
  --output .\dist\MyApp_Setup.exe
```

如果你更习惯图形界面，可以直接运行同一发布包里的 `nano-installer-gui-x64.exe`。

多渠道批量打包（`--export-uninstaller` / `--reuse-uninstaller`）、增量差分包（`--delta-from`）与独立更新器的详细用法，请查看[快速开始](site/src/content/zh-CN/quick-start.mdx)与[命令行参考](site/src/content/zh-CN/reference/cli.mdx)。

---

## 工程目录结构

每个安装包工程都是一个结构清晰、适合直接纳入版本管理的独立目录：

```text
my-app/
  installer_config.json   产品标识、版本号、主题、快捷方式与签名钩子
  layouts/                声明式 JSON（GPUI）或 XML 安装/卸载页面
  assets/                 应用图标（.ico）、背景图与 Logo（支持 1x 和 @2x）
  locales/                UTF-8 JSON 多语言文案表（en-US.json、zh-CN.json 等）
  scripts/                可选 Rhai 生命周期脚本（bootstrap、pages、install、uninstall）
  payload/app.7z          可选内置应用归档（也可构建时通过 --payload 从外部传入）
```

### 内置示例

| 示例目录 | 演示内容 |
| --- | --- |
| [`examples/gpui-modern`](examples/gpui-modern) | 基于 `gpui-kit` 的声明式 JSON 现代向导，含主题与品牌色配置 |
| [`examples/updater-bootstrapper`](examples/updater-bootstrapper) | 无载荷独立更新器，演示流式下载进度、哈希校验与签名核验 |
| [`examples/TapTap`](examples/TapTap) | 完整的多语言品牌安装包与卸载程序参考 |
| [`examples/nsis-migration`](examples/nsis-migration) | 供已有产品从 NSIS 迁移的对照示例 |
| [`examples/plugin-c`](examples/plugin-c) | 基于 [`include/nano_plugin.h`](include/nano_plugin.h) 编写的原生 C ABI 插件示例 |

各示例的构建说明与资源复用边界见 [`examples/README.md`](examples/README.md)。

---

## 运行要求与分发说明

- **系统基线：** **Windows 10（build 1803+）x64 及以上**（覆盖 Windows 10 与 Windows 11）。
- **代码签名：** 上游发布包默认不含代码签名，随包提供 `SHA256SUMS.txt` 与 GitHub 构建来源证明。构建器生成的安装包、更新器与 MSI 默认同样未签名；公开分发前请通过 `finalize.installer` 与 `finalize.uninstaller` 接入自有代码签名流程，详情见 [CODE_SIGNING.md](CODE_SIGNING.md) 与[发布你的产品](site/src/content/zh-CN/guides/distribution.mdx)。
- **验证边界：** 自动化测试与实机验证的覆盖范围见[当前生产状态](site/src/content/zh-CN/project/status.mdx)，各产品发布前仍应结合自身载荷与脚本完成验收。

---

## 文档导航

完整中英文文档发布在 **https://nick2781.github.io/nano-installer/zh-CN/**（同时提供每页 Markdown 原文、`/llms.txt` 与 `/llms-full.txt`）：

- **上手指南：** [快速开始](site/src/content/zh-CN/quick-start.mdx) · [可视化构建](site/src/content/zh-CN/guides/visual-builder.mdx) · [发布与签名](site/src/content/zh-CN/guides/distribution.mdx)
- **定制开发：** [页面布局](site/src/content/zh-CN/guides/page-layout.mdx) · [多语言](site/src/content/zh-CN/guides/languages.mdx) · [自定义脚本（Rhai）](site/src/content/zh-CN/guides/custom-steps.mdx) · [原生插件（C ABI）](site/src/content/zh-CN/guides/plugins.mdx) · [从 NSIS 迁移](site/src/content/zh-CN/guides/migrating-from-nsis.mdx)
- **参考与项目：** [配置参考](site/src/content/zh-CN/reference/configuration.mdx) · [命令行参考](site/src/content/zh-CN/reference/cli.mdx) · [架构设计](site/src/content/zh-CN/project/architecture.mdx) · [构建与发布](site/src/content/zh-CN/reference/build-and-release.mdx) · [当前生产状态](site/src/content/zh-CN/project/status.mdx)

---

## 参与贡献、安全与许可

- **提交改动：** `main` 仅接受通过 PR 合入的改动，本地构建与必过检查请见 [CONTRIBUTING.md](CONTRIBUTING.md)。
- **反馈问题：** 请通过 [issue 表单](.github/ISSUE_TEMPLATE) 提交，并附上版本号与运行日志。
- **安全漏洞：** 请按 [SECURITY.md](SECURITY.md) 私下报告，不要在公开 issue 中披露。
- **社区规范：** 所有参与者需遵守 [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)。
- **开源许可：** Rust 源码采用 [MIT 许可](LICENSE)。`examples/TapTap` 内的商标、图片与文案（含 `assets/` 下的截图）归易玩（上海）网络科技有限公司所有，不属于 MIT 许可范围。
