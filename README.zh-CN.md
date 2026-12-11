<h1 align="center"><img src="assets/nano-technology.png" width="48" height="48" align="texttop" alt="Nano Installer 图标"> Nano Installer</h1>

<p align="center"><b>基于 Rust 构建的现代化、声明式 Windows 10+ 安装包、卸载程序与独立更新器打包引擎。</b></p>

<p align="center">
  <a href="README.md">English</a> |
  <b>简体中文</b> |
  <a href="https://nick2781.github.io/nano-installer/zh-CN/">在线文档</a> |
  <a href="https://github.com/nick2781/nano-installer/releases/latest">版本发布</a>
</p>

<p align="center">
  <a href="https://github.com/nick2781/nano-installer/actions/workflows/ci.yml"><img src="https://github.com/nick2781/nano-installer/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI 状态"></a>
  <a href="https://github.com/nick2781/nano-installer/releases/latest"><img src="https://img.shields.io/github/v/release/nick2781/nano-installer?label=release" alt="最新版本"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT 许可"></a>
</p>

一个工程目录进去，一个独立品牌 Windows `.exe` 出来——无论是完整的桌面客户端安装包、增量差分更新包、CI 多渠道批量打包，还是无内置载荷的独立 `UpdateTool.exe` 更新器。告别 NSIS 宏脚本与 32 位遗留限制，无需让终端用户预装额外运行库或框架，界面、文案、图标与安装逻辑全部由你的工程声明。

> **系统基线：需要 Windows 10（build 1803+）x64 及以上。** 产物（安装包、更新器、MSI）默认不含代码签名；公开分发前请通过 `finalize.installer` 与 `finalize.uninstaller` 接入自有证书签名流水线。实机验证范围与边界见[当前生产状态](site/src/content/zh-CN/project/status.mdx)。

<p align="center">
  <img src="assets/setup-welcome-zh-CN.png" alt="由 examples/TapTap 构建的安装包首页截图" width="720">
</p>

<p align="center"><sub>上图由 <code>scripts/capture_setup_snapshots.ps1</code> 对 <code>examples/TapTap</code> 运行时直接抓拍，非设计稿。</sub></p>

---

## 核心能力

| 能力模块 | 为产品带来的价值 |
| --- | --- |
| **GPUI 声明式 JSON 界面 + XML 兼容** | 基于 `gpui-kit` 的 `layouts/*.json` 声明式页面：支持无边框圆角窗口、自定义背景图与渐变遮罩、运行时动态拉取活动/游戏头图（`set_ui_image`）、可滚动语言/选项下拉框、浅色/深色/跟随系统主题、品牌强调色以及多按钮模态弹窗（`show_dialog`），同时兼容既有 XML 页面布局。 |
| **单文件交付与自补丁去重卸载器** | 输出单个自包含 `.exe`，内置图标、PE 版本信息（支持 `project.file_version` 与独立的字符串 `project.file_version_string`）及 UAC 清单。内嵌卸载程序与安装包共享运行时并通过 `NVPATCH1` 增量自补丁存储，消除双份运行时体积膨胀。 |
| **无载荷引导器与独立更新器模式** | 省略 `resources.payload_file` 即可构建独立的在线下载器 / `UpdateTool.exe`：内置 WinHTTP 流式下载与实时字节进度（`download_text`）、`max_body_bytes` 体积上限、独立连接/接收超时、MD5/SHA-256 摘要校验与 Windows Authenticode 签名主题校验（`verify_signature`）。 |
| **可编程 Rhai 生命周期脚本** | 支持 UI 启动前的 `scripts/bootstrap.rhai`（自定义 CLI 参数解析、单实例互斥锁、切换 `wizard`/`headless`/`auto_progress` 模式、通过 `exit_with` 返回精确退出码），以及 `pages.rhai` / `install.rhai` / `uninstall.rhai`，内置 `parse_json`、实时 `get_locale()` / `t(key)` / `@key` 多语言、注册表、服务、快捷方式、进程与旧版无 manifest 卸载原语。 |
| **面向 CI、零污染源码目录** | 支持通过 `--payload <archive>`、`--tools-dir <dir>`、`--set key=value` 直接从外部传入打包物料，绝不向工程目录写入临时文件；批量渠道打包支持首包 `--export-uninstaller`、后续渠道 `--reuse-uninstaller` 复用已签名卸载程序。 |
| **构建期快速失败与工程健壮性** | `inspect` 与 `build` 自动审计 `installer_config.json` 并预编译校验全部 `.rhai` 脚本语法；PE 资源写入内置防杀软/Defender 瞬时锁退避重试；同时支持 `--delta-from` 差分更新包、`--msi` 封装与 C ABI 插件（[`include/nano_plugin.h`](include/nano_plugin.h)）。 |
| **可视化构建器与 CLI 同核驱动** | CI 流水线直接调用 `nano-installer-native-x64.exe`，本地调试可使用基于 GPUI 的 `nano-installer-gui-x64.exe`，二者共享同一套核心引擎。 |

---

## 快速开始

无需预装环境、无需自行编译。前往 [**Releases**](https://github.com/nick2781/nano-installer/releases/latest) 下载对应版本（包含 CLI、可视化构建器、三个运行时 stub、`SHA256SUMS.txt` 以及 GitHub Build Provenance 证明）。

### 1. 静态检查并构建安装包

```powershell
# 校验配置、页面布局、多语言以及所有 Rhai 脚本语法
.\nano-installer-native-x64.exe inspect --project .\my-app --payload .\dist\app.7z

# 直接传入外部归档完成构建（不修改工程源码目录）
.\nano-installer-native-x64.exe build `
  --project .\my-app `
  --payload .\dist\app.7z `
  --output .\dist\MyApp_Setup.exe `
  --set project.version=2026.12.11-rel.1 `
  --set project.file_version=2026.12.11.1
```

### 2. 多渠道批量打包（卸载器签一次、全渠道复用）

```powershell
# 首个渠道：构建并导出已完成签名的 uninst.exe
.\nano-installer-native-x64.exe build `
  --project .\my-app `
  --payload .\dist\app.7z `
  --output .\dist\MyApp_default.exe `
  --set project.comments=ch:default `
  --export-uninstaller .\tmp\uninst.exe

# 后续渠道：直接复用同一份已签名 uninst.exe
.\nano-installer-native-x64.exe build `
  --project .\my-app `
  --payload .\dist\app.7z `
  --output .\dist\MyApp_partner.exe `
  --set project.comments=ch:partner `
  --reuse-uninstaller .\tmp\uninst.exe
```

### 3. 构建无载荷独立更新器（`UpdateTool.exe`）

```powershell
.\nano-installer-native-x64.exe build `
  --project .\examples\updater-bootstrapper `
  --output .\dist\UpdateTool.exe
```

如果你更偏好图形界面，可直接运行同一发布包中的 `nano-installer-gui-x64.exe`，完整上手步骤见[快速开始](site/src/content/zh-CN/quick-start.mdx)。

---

## 工程目录结构

```text
MyApp/
  installer_config.json     产品元数据、版本号、UI 主题、快捷方式与签名钩子
  layouts/                  声明式 JSON（GPUI）或 XML 页面：欢迎、进度、完成、卸载
  assets/                   图标（.ico）、背景图、Logo（支持 1x 与 @2x）
  locales/                  每种语言一个 UTF-8 JSON 文件（en-US.json、zh-CN.json 等）
  scripts/
    bootstrap.rhai          可选 UI 前置钩子：CLI 参数、互斥锁、运行模式、语言、动态头图
    pages.rhai              可选页面切换钩子
    install.rhai            可选自定义安装、更新与前置依赖流程
    uninstall.rhai          可选自定义卸载与旧版无清单清理逻辑
  payload/app.7z            可选工程内载荷归档（或构建时通过 --payload 从外部传入）
```

### 内置示例工程

| 示例目录 | 说明 |
| --- | --- |
| [`examples/gpui-modern`](examples/gpui-modern) | 基于 `gpui-kit` 的声明式 JSON 现代向导（含主题与品牌色配置） |
| [`examples/updater-bootstrapper`](examples/updater-bootstrapper) | 无载荷独立更新器示例（WinHTTP 流式进度 + 摘要校验 + Authenticode 验签） |
| [`examples/TapTap`](examples/TapTap) | 完整的多语言品牌安装包/卸载程序参考 |
| [`examples/nsis-migration`](examples/nsis-migration) | 从 NSIS 迁移到 Nano Installer 的对照示例 |
| [`examples/plugin-c`](examples/plugin-c) | 基于 [`include/nano_plugin.h`](include/nano_plugin.h) 编译的原生 C ABI DLL 插件示例 |

各示例详细说明见 [`examples/README.md`](examples/README.md)。

---

## 文档导航

完整中英文站点发布在 **https://nick2781.github.io/nano-installer/zh-CN/**（同时提供每页 Markdown 原文、`/llms.txt` 与 `/llms-full.txt`）：

- [快速开始](site/src/content/zh-CN/quick-start.mdx) &middot; [配置参考](site/src/content/zh-CN/reference/configuration.mdx) &middot; [页面布局](site/src/content/zh-CN/guides/page-layout.mdx) &middot; [多语言](site/src/content/zh-CN/guides/languages.mdx)
- [自定义脚本（Rhai）](site/src/content/zh-CN/guides/custom-steps.mdx) &middot; [原生插件（C ABI）](site/src/content/zh-CN/guides/plugins.mdx) &middot; [可视化构建](site/src/content/zh-CN/guides/visual-builder.mdx) &middot; [从 NSIS 迁移](site/src/content/zh-CN/guides/migrating-from-nsis.mdx)
- 维护者参考：[架构设计](site/src/content/zh-CN/reference/architecture.mdx) &middot; [构建与发布](site/src/content/zh-CN/reference/build-and-release.mdx) &middot; [当前生产状态](site/src/content/zh-CN/project/status.mdx)

---

## 参与贡献、安全与许可

- **提交改动**：`main` 仅接受通过 PR 合入的改动，本地构建与必过检查请见 [CONTRIBUTING.md](CONTRIBUTING.md)。
- **反馈问题**：请使用 [issue 表单](.github/ISSUE_TEMPLATE) 并附上版本号与运行日志。
- **安全漏洞**：请通过 [SECURITY.md](SECURITY.md) 私下报告，勿公开提 issue。
- **代码签名政策**：上游发布产物默认不带签名（附带 `SHA256SUMS.txt` 与 GitHub 构建来源证明），详情见 [CODE_SIGNING.md](CODE_SIGNING.md)。
- **社区规范**：所有参与者需遵守 [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)。
- **开源许可**：Rust 源码采用 [MIT 许可](LICENSE)；`examples/TapTap` 内的商标、图片和文案（以及 `assets/` 下的截图）归易玩（上海）网络科技有限公司所有，不属于 MIT 许可范围。
