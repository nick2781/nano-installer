<div align="center">

<img src="assets/nano-technology.png" width="88" height="88" alt="Nano Installer">

# Nano Installer

**基于 Rust 的现代声明式 Windows 10+ 安装包、卸载程序与独立更新器打包引擎。**

<p>
  <a href="https://github.com/nick2781/nano-installer/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/nick2781/nano-installer/ci.yml?branch=main&style=flat-square&label=CI" height="20" alt="CI"></a>
  <a href="https://github.com/nick2781/nano-installer/releases/latest"><img src="https://img.shields.io/github/v/release/nick2781/nano-installer?style=flat-square&label=Release&color=0ea5e9" height="20" alt="Release"></a>
  <a href="https://nick2781.github.io/nano-installer/zh-CN/reference/windows-compatibility/"><img src="https://img.shields.io/badge/Platform-Windows%2010%2B%20x64-2563eb?style=flat-square" height="20" alt="Windows 10+ x64"></a>
  <a href="https://github.com/nick2781/nano-installer/blob/main/LICENSE"><img src="https://img.shields.io/github/license/nick2781/nano-installer?style=flat-square&label=License&color=10b981" height="20" alt="MIT License"></a>
</p>

<p>
  <a href="README.md">English</a> &nbsp;·&nbsp;
  <b>简体中文</b> &nbsp;·&nbsp;
  <a href="https://nick2781.github.io/nano-installer/zh-CN/"><b>在线文档 ↗</b></a> &nbsp;·&nbsp;
  <a href="https://nick2781.github.io/nano-installer/zh-CN/quick-start/">快速开始 ↗</a> &nbsp;·&nbsp;
  <a href="https://github.com/nick2781/nano-installer/releases/latest">版本发布 ↗</a>
</p>

<br>

<img src="assets/setup-welcome-zh-CN.png" alt="使用 Nano Installer 构建的安装包欢迎页" width="740">

<p><sub>一个声明式工程目录进去，一个原生品牌 Windows <code>.exe</code> 出来——告别 NSIS 宏脚本，无需捆绑浏览器运行时。</sub></p>

</div>

---

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>现代原生 GPUI 界面</h3>
      基于 <code>gpui-kit</code> 的声明式 JSON 无边框圆角向导，支持浅/深色与系统主题、品牌强调色、动态头图，同时兼容既有 XML 布局。
    </td>
    <td width="50%" valign="top">
      <h3>单文件交付与去重卸载器</h3>
      自包含 <code>.7z</code> / <code>.zip</code> 安装包，内置失败回滚与就地升级；卸载程序与主包共享运行时，避免双份体积膨胀。
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>独立更新器与增量差分</h3>
      支持无载荷在线更新器（<code>UpdateTool.exe</code>，含下载进度、哈希与数字签名校验），以及校验基线的增量差分更新包。
    </td>
    <td width="50%" valign="top">
      <h3>可编程且面向 CI</h3>
      通过 Rhai 脚本或 C ABI 插件扩展启动前、安装与卸载逻辑；支持外部传入载荷并在多渠道包间复用同一份已签名卸载程序。
    </td>
  </tr>
</table>

## 快速开始

前往 [**GitHub Releases**](https://github.com/nick2781/nano-installer/releases/latest) 直接下载发行包，无需安装 Rust 环境。

```powershell
# 打包前校验工程配置、页面布局、语言表与 Rhai 脚本语法
.\nano-installer-cli-<version>-windows-x64.exe inspect --project .\my-app --payload .\dist\app.7z

# 构建单个品牌安装包，全程不修改工程目录
.\nano-installer-cli-<version>-windows-x64.exe build --project .\my-app --payload .\dist\app.7z --output .\dist\MyApp_Setup.exe
```

偏好图形界面？直接运行同发布包中的 `Nano-Installer-<version>-windows-x64.exe`（Windows）或安装 `Nano-Installer-<version>-macos-arm64.dmg`（macOS），或查看完整 [**快速开始指南 →**](https://nick2781.github.io/nano-installer/zh-CN/quick-start/)

## 在线文档

配置参考、界面布局、脚本扩展、代码签名与 NSIS 迁移指南均已发布在 [**在线文档站**](https://nick2781.github.io/nano-installer/zh-CN/)（同时提供每页 Markdown 与 `/zh-CN/llms.txt`）：

| 主题 | 入口 |
| --- | --- |
| **快速上手** | [快速开始](https://nick2781.github.io/nano-installer/zh-CN/quick-start/) · [可视化构建](https://nick2781.github.io/nano-installer/zh-CN/guides/visual-builder/) · [内置示例](examples/README.md) |
| **界面与扩展** | [页面布局](https://nick2781.github.io/nano-installer/zh-CN/guides/page-layout/) · [多语言](https://nick2781.github.io/nano-installer/zh-CN/guides/languages/) · [自定义脚本（Rhai）](https://nick2781.github.io/nano-installer/zh-CN/guides/custom-steps/) · [原生插件（C ABI）](https://nick2781.github.io/nano-installer/zh-CN/guides/plugins/) |
| **发布与迁移** | [发布与签名](https://nick2781.github.io/nano-installer/zh-CN/guides/distribution/) · [命令行参考](https://nick2781.github.io/nano-installer/zh-CN/reference/cli/) · [配置参考](https://nick2781.github.io/nano-installer/zh-CN/reference/configuration/) · [从 NSIS 迁移](https://nick2781.github.io/nano-installer/zh-CN/guides/migrating-from-nsis/) |
| **项目状态** | [架构设计](https://nick2781.github.io/nano-installer/zh-CN/project/architecture/) · [当前生产状态](https://nick2781.github.io/nano-installer/zh-CN/project/status/) · [更新日志](CHANGELOG.md) |

---

> **说明：** 运行基线为 **Windows 10（build 1803+）x64** 及以上。上游发布包与生成的安装包默认不含代码签名，公开分发前请通过 `finalize.installer` / `finalize.uninstaller` 接入自有证书签名（详见 [CODE_SIGNING.md](CODE_SIGNING.md)）。

[参与贡献](CONTRIBUTING.md) · [安全策略](SECURITY.md) · [社区规范](CODE_OF_CONDUCT.md) · [MIT 许可](LICENSE) *（Rust 源码采用 MIT 许可；`examples/TapTap` 品牌资源与 `assets/` 截图归易玩（上海）网络科技有限公司所有。）*
