# 更新日志

本文件记录 nano-installer 的版本变更历史。

格式基于 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.0.0/)。
版本号使用 [CalVer](https://calver.org/)（`完整年份.月.日`，月与日不补零），tag 形如 `v2026.9.17`。
日历日取本项目声明的 UTC+08:00（CalVer 允许项目自选日历日，写明即可），因此北京时间的深夜发布
仍算当天。同一个日历日第二次发布加修饰后缀（`v2026.9.17-r2`），不把日期往后写、也不加第四段
数字；`scripts/release_version.ps1` 会校验这些规则，构建与发布都会执行。

每个版本的段落分成两半，分界是 `<!-- release-notes:end -->`：标记之上是发布出去的正文，只写用户能
感知到的变化（新增的功能、变好的行为、修掉的问题、说准的限制）；标记之下是仓库自己的事（脚本、流水线、
分支保护、依赖升级、发布核对），随日志留在仓库里。`scripts/audit_release_notes.ps1` 守着这条线。

> **2026-09-17 版本号校正**：此前发布的 `v2026.9.17`、`v2026.9.18`、`v2026.9.19`、`v2026.9.20`
> 四个 tag 都把日期写在了实际发布日（9 月 16 日至 17 日）之后，后两个甚至是还没到的日期。
> 这些 tag 与对应 release 已删除，当天完成的内容统一作为 `2026.9.17` 重新发布。

## [2026.12.14-r2]

2026.12.14-r2 彻底移除旧版 Win32 自绘界面引擎与 XML 页面布局，全面收敛至基于 GPUI 的声明式 JSON 界面（Windows 10 build 1803+ x64），并同步提供原创 MIT 许可的品牌换肤示例与 Windows 标题栏交互修复。

### 破坏性变更

- **全面收敛至 GPUI + 声明式 JSON 布局**：移除旧版 Win32 自绘渲染器与 `.xml` 页面布局解析，安装包与卸载程序统一使用 `layouts/*.json` 在 GPUI 引擎上渲染。若旧工程仍配置 `ui.renderer: "win32"`、`.xml` 页面、`ui.dialog_layout` 或 `ui.dpi_threshold`，构建与校验阶段会直接给出明确的迁移报错提示；应用内所有安装、卸载、升级、差分、静默、Rhai 脚本、原生插件与 MSI 能力保持完整。

### 改进

- **原创品牌换肤与迁移示例**：新增基于声明式 JSON 布局、11 套多语言表与 `1x`/`@2x` 原创素材的 Prism Studio 品牌示例（`examples/custom-skin/`），并将 `examples/nsis-migration/migrated/` 同步迁移至 JSON 布局；可视化构建器摘要标签与中英文文档同步对齐 GPUI + JSON 架构。

### 修复

- **修复 Windows 可视化构建器标题栏点击拦截**：修复 Windows 下 `nano-installer-gui` 标题栏拖拽区吞掉 Tab 切换、主题下拉与中英文切换按钮点击的问题。

<!-- release-notes:end -->

### 技术细节

- 删除 `crates/nano-installer-core/src/{window,layout,accessibility,contrast,render,text_edit}.rs` 并移除 `roxmltree` 与多余的 Win32 GDI/WIC/IME/UIA/OLE feature 依赖；加固 `e2e_setup` 中 `LocalServer` 生命周期；同步更新官网首页、中英文文档及 313 项测试用例说明。

## [2026.12.14]

2026.12.14 重点修复 Windows 无边框 GPUI 安装器的交互点击拦截与主题配色同步问题，并补齐声明式 JSON 布局的尺寸与表面配置原语。

### 新增

- **声明式布局尺寸、图标与弹窗皮肤原语**：页面支持 `background_color` 与 `border_color`；`button` 支持 `width`、`height`、`size`、`rounded`、`icon`、`icon_right`、`icon_right_badge_bg`、`icon_size` 与 `background_image`；`row`/`column` 支持 `padding_x`、`padding_y`、`width`、`height`、`fit`、`background`、`border_color` 与 `corner_radius`；`input` 支持 `size`、`height` 与 `borderless`；`checkbox`/`link` 支持 `size`（`link` 支持 `underline`）；`progress` 支持 `height`；`divider` 支持 `color`；`spacer` 支持固定 `width`/`height`；`ui.dialog` 支持自定义背景、边框、圆角与图片按钮（`accept_image` / `dismiss_image`），并支持自动优先加载 `@2x` 高清图片资源。
- **脚本项目原地覆盖与可选 manifest**：支持对已有目录原地覆盖安装（替换同名文件并保留无关文件），并通过 `install.write_manifest` 允许自定义安装/卸载脚本项目关闭目录内 `nano-installer-manifest.json` 写入。

### 修复

- **修复 Windows 无边框 GPUI 窗口按钮点击无反应**：移除铺在背景与渐变层上的全窗拖拽命中区，改为独立窗口拖拽配合交互控件与弹窗遮罩的事件隔离，恢复最小化、关闭、展开自定义选项、复选框与主安装按钮的正常点击；同时锁定固定安装窗口尺寸，并在展开高级面板时固定顶部 Hero 背景图高度不拉伸变形。
- **修复 `ui.accent` 未同步到主按钮与进度条**：统一经由主题更新路径派生并同步主按钮背景、悬停/按下态、自动对比度前景字色、勾选框填充色、进度条与链接色。
- **修复单行输入框文字贴底、纯图标按钮裁切与弹窗布局**：消除 `gpui-component` 单行输入框外层纵向内边距挤压与横向 `w_full()` 挤压右侧控件的问题；为纯图标按钮清零内边距；统一弹窗单/双按钮为 160×40 居中尺寸并按关闭确认与普通提示分离按钮文案。
- **修复卸载完成后安装目录残留与 `DisplayIcon` 指向**：卸载器及 `--cleanup` 清理子进程启动时立即将工作目录切出安装目录到 `%TEMP%` 并重试删除空目录，确保卸载后安装目录彻底删除；卸载注册表的 `DisplayIcon` 优先指向主程序（`install.exe_name`）。
- **修复目录选择弹窗重入与输入校验误禁用**：目录选择器移至独立 STA 线程异步弹出，避免阻塞 GPUI 主线程；清空必填路径输入框时不再误禁用最小化、关闭、自定义选项与浏览按钮。
- **完善本地化弹窗与字体渲染**：从语言包自动同步关闭确认弹窗文案与按钮文字（支持 `close_confirm_ok` / `close_confirm_cancel`），补充 Windows 中文字体回退。

<!-- release-notes:end -->

### 技术细节

- 抽离平台无关的 `gpui_theme` 配色派生模块并在非 Windows 宿主支持 `--features gpui-ui` 编译与单测；`WindowDrag` 通过 `raw-window-handle` 复用 Win32 `SetCapture`/`SetWindowPos` 实现无冲突拖拽并增加左键状态守卫；同步完善项目官网与文档站点。

## [2026.12.11-r2]

2026.12.11-r2 首次带来 **macOS（Apple Silicon）原生构建与桌面应用**、全新 5 套主题的可视化构建器、带 SHA-256 校验的应用内自更新，以及统一的跨平台发行包命名规范。

### 新增

- **macOS 原生构建与 `.app`/`.dmg` 发行包**：CLI 构建器、可视化构建器与 PE 资源写入引擎均已原生支持在 macOS/Linux 上交叉打包 Windows 安装包；同步提供 `Nano-Installer-2026.12.11-r2-macos-arm64.dmg`、`.zip` 与独立 `nano-installer-cli-2026.12.11-r2-macos-arm64` 二进制。
- **应用内自更新**：桌面端 `Nano Installer` 内置「检查更新」与下载/校验/安装重启流程，强制校验 HTTPS 源与 SHA-256 摘要（macOS 额外校验架构、`Info.plist` 版本与签名完整性，Windows 校验 PE 头），支持原子替换与失败自动回滚。
- **5 套主题与原生桌面菜单**：可视化构建器支持深夜 / 曜黑 / 北欧 / 素白 / 暖纸 5 套中英文配色方案（标题栏下拉切换）、macOS/Windows 常规菜单栏与快捷键、Apple 风格独立「关于」窗口及快捷键一览面板。

### 改进

- **全新 Indigo Prism 品牌图标**：桌面应用、macOS `.icns` 图标与项目文档统一升级为 Indigo Prism 品牌图标集。
- **跨平台发行包命名规范**：Windows 发行包升级为带版本、系统与架构标识的单文件可执行程序（`Nano-Installer-2026.12.11-r2-windows-x64.exe` 与 `nano-installer-cli-2026.12.11-r2-windows-x64.exe`），与 macOS 资产命名保持一致，同时保留运行所需的三个 Windows stub 与 `SHA256SUMS.txt` 校验清单。
- **异步文件选择器**：桌面端打开项目、选择输出路径与浏览目录改为原生异步弹窗，修复 macOS 下的界面阻塞与重入异常。

<!-- release-notes:end -->

### 技术细节

- `nano-installer-core` 接入 `editpe` 与 `sha2` 实现跨平台 Windows PE 图标、版本资源与清单写入；移除 `rfd` 改用 GPUI 原生 `prompt_for_paths` / `prompt_for_new_path`；`updater.rs` 支持同日 `-rN` 修订号比较及新旧 Windows 资产名回退匹配；新增 `scripts/package-macos.sh` 与 `scripts/package-windows.ps1` 并接入 `.github/workflows/release.yml` 双平台发版流水线。

## [2026.12.11]

2026.12.11 是 Nano Installer 面向 Windows 10+ 的一次大版本升级：全面引入基于 GPUI 的现代原生界面、新增无载荷独立更新器模式、打通从窗口启动前到卸载收尾的全生命周期脚本定制，并针对多渠道 CI 发布与防杀软干扰做了系统性加固。

### 新增

- **现代原生声明式界面**：安装包、卸载程序与可视化构建器全面引入基于 GPUI 的 JSON 声明式界面（参见 `examples/gpui-modern/`），支持无边框圆角窗口、浅色/深色/跟随系统主题、品牌强调色、自定义背景与渐变遮罩、运行时动态拉取活动或游戏头图、可滚动下拉选择器以及多按钮品牌弹窗，同时保持对既有 XML 布局与静默模式的兼容。
- **独立更新器与在线引导模式**：省略应用压缩包即可构建轻量的独立更新器或微端下载器（如 `UpdateTool.exe`，参见 `examples/updater-bootstrapper/`）。内置带实时字节进度的流式下载、MD5/SHA-256 完整性校验与 Windows 数字签名核验，并自动跳过内嵌卸载器打包。
- **启动前介入与全生命周期定制**：支持在打开向导窗口或进入静默流程之前运行前置脚本，可按产品需求解析自定义命令行参数、控制单实例互斥、动态切换向导/自动进度/无界面运行模式、指定初始页与安装路径、切换语言和动态头图，并返回精确的自定义退出码。脚本层同时补齐了 JSON 解析、实时多语言查询、进程与文件锁检测、系统配置读取以及对旧版无清单安装目录的卸载清理能力。
- **零污染 CI 构建与多渠道卸载器复用**：打包时可从外部直接传入应用归档、工具目录及版本/渠道覆盖参数，全程不修改工程源码目录；多渠道批量打包支持导出并复用同一份已完成签名的卸载程序，省去重复签名开销。同时支持将文件属性展示的版本文案与四段数字版本号解耦，方便承载带渠道或构建标识的发布号。
- **打包前静态检查**：命令行构建器新增工程校验命令（`inspect`），在打包前自动检查配置、页面布局、语言表以及全部脚本语法，把配置失误和语法错误提前拦截在构建阶段。

### 改进

- **系统基线升级至 Windows 10+**：最低运行要求调整为 Windows 10（build 1803+）x64，并为生成的安装包与卸载程序补充 Windows 10/11 兼容性声明。
- **消除单文件安装包的双份运行时体积**：内嵌卸载程序改为与主安装包共享同一运行时，仅以增量补丁形式保存差异部分，在保持独立图标、版本信息与安装/卸载双端独立签名的同时，显著降低安装包冗余体积。
- **可视化构建器焕新**：桌面端构建器 `nano-installer-gui` 全面迁移至现代原生界面，支持浅色/深色主题、中英文切换、实时构建进度与分级日志视图，并在项目摘要栏直观展示界面引擎、布局格式与主题配置。

### 修复

- **静默运行与语言切换体验**：启动阶段同时识别 `/S`（不区分大小写）与 `--silent`，且不再要求参数位于命令行首位，避免无界面模式下前置脚本出错时弹出阻塞对话框；在界面中切换语言下拉框时同步更新运行时语言状态与脚本查询结果。
- **防杀软短暂锁文件干扰**：向可执行文件写入图标、版本信息与清单等资源时，遇到安全软件或系统扫描造成的短暂占用会自动退避重试，提升 Windows 打包稳定性。
- **下载、解压与增量更新安全加固**：文件下载禁止 HTTPS 重定向降级到明文 HTTP、优先协商 TLS 1.2/1.3、支持超过 4 GiB 的大文件与独立的连接/读取超时及响应体积上限，并补齐 IPv6 与不带斜杠查询串的 URL 解析；ZIP 解压显式拒绝符号链接，增量更新校验保留文件路径以拦截绝对路径、盘符前缀与目录穿越。
- **卸载收尾与边界健壮性**：卸载自删脚本增加重试上限并转义路径中的 `%` 字符，避免文件被长期占用时后台残留进程无限等待；同时修正了安装包页脚回扫遇到伪标记、插件回调空指针防御以及系统目录查询异常路径上的边界问题。

<!-- release-notes:end -->

### 技术细节

- **前置脚本、网络/校验与 CI 参数实现细节**：新增 `scripts/bootstrap.rhai` 钩子及 `get_cli_args`、`try_acquire_mutex`、`set_ui_image`、`set_state`/`get_state`、`exit_with`、`parse_json`、`get_locale`、`t`、`@key` 弹窗翻译、`http_get`/`http_get_to_file_with_progress`（支持 `max_body_bytes`、`connect_timeout_ms`、`receive_timeout_ms`、`download_bytes`/`download_total_bytes`/`download_text`）、`hash_file`、`verify_signature` 等原语；`inspect` 与 `build` 新增 `--payload`、`--tools-dir`、`--set`、`--export-uninstaller`、`--reuse-uninstaller` 与 `project.file_version_string`（与 `VS_FIXEDFILEINFO` 解耦）；内嵌卸载程序改用 `NVPATCH1` 自补丁存储；PE 资源更新（`update_pe_resources`）对 `ERROR_OPEN_FAILED` / `ERROR_SHARING_VIOLATION` 等瞬时锁做指数退避重试；页脚回扫支持跳过尾随数据中的伪 `NATVEND1` 标记；`ComGuard` 仅在 `CoInitializeEx` 成功时配对 `CoUninitialize`；`site/` 文档站通过 `pnpm-workspace.yaml` 的 `overrides` 修复 `cross-spawn`、`css-what`、`undici`（7.x/8.x）与 `ws` 的全部安全告警。


- 可视化构建器升级到 eframe 0.36.2，最低 Rust 版本随依赖要求升到 1.95。本地、CI 与发布构建统一固定为
  `nightly-2026-02-25`，继续用 `build-std` 构建 Win7 目标。当前实测构建器 616 KiB、三个运行时
  1.44-1.55 MiB，中英文构建说明与体积记录同步更新。

- ZIP 依赖升级到 9 系列，增量包写入和运行时的文件名、路径 API 随之适配。保留 Deflate 后端并关闭
  不需要的 Zopfli。新增 ZIP 路径回归用例，确保绝对路径、盘符前缀和越过目标目录的上级路径仍被拒绝。

- 发布流水线为 5 个可执行文件增加 GitHub build provenance attestation。它和 `SHA256SUMS.txt` 一起证明发布
  文件来自被 tag 的 `Release` workflow，但不替代 Windows Authenticode 签名；可信证书仍需发布方接入。

- 三项都在最低支持的版本上补做：Windows 7 Ultimate 内部版本 7601 x64、简体中文界面、以管理员运行。拖动和卸载
  用 v2026.10.10 发布版的构建器与三个运行时构建；注入的拖动位移是 −72/+48（矩形 600/295 → 528/343）。卸载
  那条的做法是静默安装后先记下目录里有什么（`data`、`logs`、`nano-installer-manifest.json`、`TapTap.exe`、
  `uninst.exe`、`data\deep.txt`），静默卸载并等 30 秒再看，目录整棵不在，脚本建的 `logs` 目录和卸载程序
  本身都在收走之列。窗口的最小化与还原在同一台 QEMU 虚拟机中用 `2026.9.22-rel.1` 安装包补测。读屏、
  多显示器缩放、服务与依赖下载仍未覆盖；读屏这一项为什么
  没做成，见下一条。

- 读屏这次尝试的方法与证据记在这里：NVDA 2023.3 的 `--debug-logging -f` 能把「打算念的话」逐句写进日志，
  在宿主上实测过；可在 Windows 7 SP1 的虚拟机里，三次非提权运行都是 NVDA 一起来虚拟机就终止，QEMU 的
  QMP 连接被拒即为证据，唯一活下来的一次是提权运行的，而它不肯以管理员身份运行，打印用法说明后退出，
  等于根本没跑；加上这台虚拟机没有音频设备（`setSynth failed for espeak`），所以第 8 项仍然未覆盖，只是
  原因写准了：它要在有声卡的机器上做，或者由人坐在旁边听。

- 文档站换引擎：从 docsify 外壳改成 `site/` 下的 Astro + Cloudflare Nimbus 静态构建，页面在
  `site/src/content/docs/` 与 `site/src/content/zh-CN/`，两棵树是两个 collection，`site/dist/` 由
  GitHub Pages 发布在 `/nano-installer/` 下，地址与过去一一对应。`scripts/build_docs_index.ps1` 与
  `scripts/docs_index.json` 删除，索引改由构建从页面写出（`llms.txt`、`llms-full.txt`、`robots.txt`、
  `sitemap-index.xml` 与每页的 Markdown 版本），生成器与数据文件不可能再和页面脱节。

- 新增两条文档审计：`scripts/audit_docs_sidebar.ps1` 把侧栏与两棵内容树互相校验（PR 阶段跑，不需要
  构建），`scripts/audit_docs_links.ps1` 读构建产物查站内链接与锚点（在构建之后跑，因为锚点要渲染完
  才存在）。语言审计改为比对两棵内容树，`docs.yml` 改为在 `site/` 构建并发布产物，`ci.yml` 增加侧栏
  审计这一步。

- 顶栏语言切换在 `site/src/components/LanguageSwitch.astro`：用页面自己的 `entryId` 拼出另一种语言的
  同一页；首页与 404 页没有所属语言树，因此不渲染它。

- 行文重写覆盖 18 对页面：行内代码、数字、命令、链接目标、锚点、转义竖线这些事实令牌逐项比对未变动，
  中英段落数保持对应。可量的例子：英文 `QUICK_START` 平均句长 22.6 → 18.7 词、最长句 54 → 37，中文
  `PRODUCTION_STATUS` 的口水词 10 → 5。写作标准同步改写进 `docs/AGENTS.md` 与
  `docs/zh-CN/AGENTS.md`，含「啰嗦 / 电报体 / 目标」三版本对照——上一版标准只强调别啰嗦，有人据此把
  文档改成了电报体，这次把「句子要完整」写成了第一条。

- 平台基线切换为 Windows 10（build 1803+）x64 与 Stable Rust（`x86_64-pc-windows-msvc`）：移除 `rust-toolchain.toml`、`ci.yml`、`release.yml` 与 `scripts/build.ps1` 中的 `nightly-2026-02-25` / `-Z build-std` / `-Cpanic=immediate-abort` / `audit_win7_imports.ps1` 依赖，保留 `Native Win7+ Build` check 名称以兼容分支保护规则，并将 `audit_embedded_uninstaller.ps1` 内嵌卸载程序上限放宽至 64 MiB 以衔接后续 `gpui-kit` 运行时迁移。
- 同步将工作区 `windows` 与 `windows-core` 升级至 `0.62`（消除与 `gpui-kit` 并存的双份 `windows 0.58` 依赖）；拆分 CI 构建作业为并行的 `Native Win10+ Build Tools` 与 `Native Win10+ Build Stubs`，为所有 CI/Release 作业启用 `cache-on-failure: true`，关闭三方依赖 dev 调试符号并让 `Setup End to End` 直接复用预编译 release stub，同时补齐声明式 JSON（`gpui-kit`）项目的端到端安装/卸载回归用例。
- 合并已通过 CI 验证的依赖升级：`eframe` 0.36.2 → 0.38.0、`rfd` 0.17.2 → 0.18.0、文档站 `astro` 7.3.1 → 7.4.7 / `zod` 4.6.5 → 4.6.7 / `fast-uri` 3.1.8 → 3.1.9、`sigstore/cosign-installer` 4.1.2 → 4.1.4，并在 `.github/dependabot.yml` 将 `windows` 与 `windows-core` 划入同一分组避免再次单升导致主版本不匹配；同步修复 `manifest.rs` 测试加载数据文件后的 `FreeLibrary` 释放、`icon.rs` 1-based 资源 ID 上限校验，以及 `examples/plugin-c/sample.c` 的 `struct_size` 先行校验与数值解析边界防护。
- 完成 `crates/nano-installer-core/src/lib.rs` 剩余运行时模块拆解：将 XML 页面与流式布局引擎拆至 `layout.rs`、将 Win32 窗口宿主/`WndProc`/DPI 与高对比度刷新/交互与对话框处理拆至 `window.rs`（`lib.rs` 进一步收敛至约 1,430 行，累计缩减超 90%），并将 `run_window` 的 COM 生命周期统一纳入 `ComGuard`。
- 继续拆解 `crates/nano-installer-core/src/lib.rs`：将 GDI/WIC 渲染与文本测量排版拆至 `render.rs`、将就地文本编辑/选区/IME/剪贴板逻辑拆至 `text_edit.rs`、并将单元测试拆至 `tests.rs`（`lib.rs` 从约 15,400 行降至约 6,300 行）；同时为 `draw_layer` 补齐 DIB 指针与像素缓冲长度守卫，为剪贴板读取补齐 `GlobalSize` 上界防护并完善关键 `unsafe` 边界注释。
- 将整个工作区升级至 Rust Edition 2024，配置 `[workspace.lints.rust]`（`unsafe_op_in_unsafe_fn = "deny"`）并在所有 7 个成员 crate 中继承，同时将二进制 bundle 读取与页脚回扫逻辑从 `lib.rs` 拆至独立模块 `bundle.rs`；同步修正 `docs/zh-CN/AGENTS.md` 失效相对链接、`AGENTS.md`/`README`/`examples/TapTap/README.md` 及中英参考文档中的过期表述。
- 将 `crates/nano-installer-core/src/lib.rs` 中约 1,550 行纯构建期逻辑拆出到独立模块 `builder.rs`，并将 `zip` 与构建期模块（`builder`/`config`/`icon`/`manifest`/`msi`/`version`/`delta::build_update`）收进 `builder` feature；三个运行时 stub（`lzma`/`zlib`/`uninstaller`）禁用默认 feature 后，卸载程序与 LZMA 运行时的依赖树已彻底移除 `zip` 与 `flate2`，`scripts/build.ps1` 同步将构建器与三个运行时分两次编译，防止 Cargo 特性统一重新把 `builder` 特性带入运行时。
- 修复 `scripts/report_data.ps1` 用 `$line.Split("|")` 拆分 Markdown 表格行时不认 `\|` 转义的已知问题，新增 `Split-MarkdownRow` 按未转义竖线拆分并还原 `\|`，同时在 `scripts/verify_reports.ps1` 补齐 `a_name_too_long_for_a_short_name_carries_one_the_file_system_can_keep` 完整描述的回归校验。
- 统一工作区 `Cargo.toml`：`rust-version` 统一提升至 `1.95`，所有成员 crate 统一继承 `license.workspace` 与 `repository.workspace`，移除未使用的 `workspace.package.description`，并将 `windows` 与 `windows-core` 提升至 `[workspace.dependencies]`。
- 同步 `.github/workflows/release.yml` 构建步骤，改用 `NanoStepCommand` 与 `Start-StepWatchdog`（与 `ci.yml` 对齐）；同步更新 `crates/nano-installer-core/README.md`、`include/nano_plugin.h`、`examples/nsis-migration/legacy.nsi` 及中英 `coverage.mdx` 中的过期表述。

## [2026.10.10]

### 修复

- 首页不再声称一个并不存在的签名安排：面向开源项目的免费证书计划以公信力不足为由拒绝了这个申请，签名政策页改成
  说明现状——发布目前没有签名，同时记下演练怎么走。

### 改进

- 状态页写清了签完名之后怎么核对，以及为什么时间戳不是可选项：短时效证书的签名正是靠时间戳才在证书过期
  之后仍然有效。

- 文档地图多了「这些页面怎么写」一节：句子长短交错，连接词留着，一段讲一个意思，用中文计算机领域的通用
  说法，括号里的补充不与前面的词重复；而事实、数字、命令、路径、标题、锚点与链接目标一个都不动。状态页
  也记下了签名的实测结论：走真实 `finalize` 钩子签出来的安装包与取出的内嵌卸载程序都通过
  `signtool verify /pa`，时间戳来自 DigiCert；示例安装包签上自签证书之后，Windows 的提示从「来自未知
  发布者」变成「已验证的发布者: nano-installer signing test」。

- 新增 `CODE_SIGNING.md`：SignPath Foundation 要求的签名政策，写明签名由谁提供、签哪些文件、维护者各是
  什么角色，以及软件与网络的关系；两个 README 都加了 **Code signing policy** 小节指向它。

- 状态页记下了光标形状的实测结果：不再依赖截屏，而是问机器当前设的是哪个光标——整屏网格采样得到 6 个
  手型光标点（两簇，各三个相邻点，正是两个按钮的位置），其余都是箭头。

- 卸载结束时卸载程序被删掉、安装目录空了才跟着删，这两件事现在有用例守着：目录里还留着用户自己放进去的文件
  时，卸载程序先走，目录留在原处。
- 文档站多了回到顶部的按钮：换页回顶是查看器本来就有的行为，但读者自己往下滚之后没有回去的路，现在滚动超过
  一屏高度就会出现，文案跟着所在的语言树切换。
- 状态页记下了签名申请的结果：SignPath Foundation 以项目公信力不足为由拒绝，所以真证书暂时不办；签名流程
  本身没有停下，已通过手动触发的演练走通整条路（10 分钟证书、分离签名、验签通过、透明日志与时间戳齐全）。
<!-- release-notes:end -->

### 技术细节

- 新增 `scripts/cursor_probe.ps1`：在来宾机里按网格采样 `GetCursorInfo`，把页面声明的 `cursor="hand"`
  从「截不到」变成可观察的事实。要用 `powershell -ep bypass -f` 启动——来宾机上的 PowerShell 默认执行
  策略是 Restricted，直接运行会被拒绝。

- 新增 `scripts/verify_signing.ps1`：读安装包与它内嵌的那份卸载程序，报出各自的签名者和是否带时间戳，
  链不受信或缺少时间戳就失败，`-RequireSignature` 可要求必须有签名，`-ExpectPublisher` 可核对发布者；
  用自签证书测试时加 `-AllowUntrustedRoot`。它属于发布产品的流水线——本仓库自己的产物不签名，构建器也不该
  替谁签名。

- `scripts/verify_signing.ps1` 靠从文件尾部回扫 `NATVEND1` 找 bundle 页脚，而这个魔数也会落在程序自己的
  代码段里：拿一份不是安装包的文件（比如裸 stub）喂它，代码字节会被当成 bundle 长度，报出一个看不懂的
  转换错误。现在长度必须落在文件范围内，落不进去就直接说明「这不是安装包」。

- 核心库为 `cleanup_after_uninstall` 加了一条用例
  `the_uninstaller_is_deleted_and_the_empty_directory_follows_it`：临时目录里造出安装目录、`uninst.exe`
  和一个应用文件，断言卸载程序被删掉、目录因非空而留在原处，删掉最后那个文件之后再清一次，目录也随之消失。
  删当前进程映像的 `self_delete_current_image` 没有用例，它在测试里会删掉测试宿主自己的 exe。两份用例表各加
  一行，核心库计数改为 282，套件总数改为 396。

## [2026.10.9-r2]

### 修复

- 脚本用 `create_dir` 建的目录，卸载时会一起收走。以前它只进回滚账，不记进清单，于是卸载删完文件、顺手
  修剪掉那些空目录之后，它自己留在安装目录里；就地升级过的机器同样如此。现在清单多出一份 `directories`，
  卸载时按深度从深到浅删这些目录，而且**只删空的**——目录里放着用户自己的东西就留在原处，里面的东西一点
  不动。

- 被禁用的控件现在会出现在无障碍树里。「安装」按钮在协议未勾选时用不了，以前它连元素都不出现，读屏用户
  听不出页面上有这个按钮、更听不出它在等什么。现在它带着名字和「不可用」状态，出现在版面给它的位置上，勾选
  协议后照旧变成可用；键盘的 Tab 环仍然跳过它，点击与悬停也不落在它身上。

<!-- release-notes:end -->

### 技术细节

- 清单新增 `directories` 字段：本次运行在安装目录内新建的目录，写相对路径，不含安装目录本身。卸载重放时
  先读完这份列表再动手（清单不可信就在删除之前失败），然后按深度从深到浅 `remove_dir`，错误一律忽略——
  绝不用 `remove_dir_all`，所以目录里凡是清单没记录的东西都保得住。字段缺失的老安装包行为完全不变：不报错、
  不删任何目录。无脚本的内建流程传空列表，因为它建的每个目录都是为放已登记的文件而建，文件列表已经覆盖了。
- 升级会沿用上一版清单里**现在仍然是目录**的条目。不这么做的话，新清单覆盖旧清单之后，那些目录不是本次
  新建的、不在快照差分里，之后再卸载就会漏掉它们；已经不存在或不再是目录的条目会被丢掉，不会留着白跑。
- 无障碍：布局记录的可达控件现在区分「页面收起来了」与「画在页面上但现在用不了」，后者带 `enabled: false`
  留在它原本的版面位置。Tab 环只走可用的那些，默认动作为空，`get_accState` 报 `STATE_SYSTEM_UNAVAILABLE`，
  `accSelect` 拒绝把焦点给它。`focusable` 的既有含义是「键盘能不能落到它上面」，所以这一条仍然为假；
  `Control` 另加一个 `unavailable`，因为「任务发布的文字和进度条」是另一种东西：本来就不打算让用户到达，
  并不是坏了。平台绑定里没有生成 `STATE_SYSTEM_UNAVAILABLE`，按该文件既有做法写了同值的本地常量。
- 新增四条用例：`a_directory_a_script_created_is_removed_with_the_installation`、
  `a_directory_a_script_created_is_kept_while_it_holds_a_user_file`、
  `a_directory_an_earlier_install_created_is_removed_after_an_upgrade`、
  `a_disabled_control_is_described_as_unavailable_even_though_the_keyboard_skips_it`。两条既有断言按新契约
  更新过（用例名没改）。整套测试 361 通过：核心库 281、安装包级 75、工程检查 5；`cargo fmt` 与
  `cargo clippy -D warnings` 干净。

## [2026.10.9]

### 修复

- 发布正文不再把正文里引用的标记变成死链接。v2026.10.8 的正文有一句在说明「链接标记」长什么样，
  其中的 `[《服务协议》](agreement)＆[《隐私政策》](policy)` 被当成了真的链接，指向一个不存在的
  文件；现在只有真正的相对链接会被提升成绝对地址，引用的标记原样保留，那一版的正文也已按改正后的
  方式重新发布。


### 改进

- 安装包更小了：安装包不再带那两份已经注入到 exe 里的图标，内嵌的卸载程序也只带它自己那几个页面用到的
  图片。同一个示例工程实测，安装包从 9,433 KB 降到 8,729 KB（少 704 KB），其中内嵌的卸载程序从
  4,653 KB 降到 4,286 KB。省下来的都是没人读的重复：图片来自项目自己，只是以前整个目录塞了两遍。
- 文档更好读了：以前每一页都是一句一条的短句堆叠，现在长短句交错、连接词把逻辑接上，每段讲一件事；
  术语统一用中文计算机领域的通用说法。事实、数字、命令、路径、标题与链接一个没动。
- 文档不再说这是早期实现。最低支持的版本上的验收已经跑完，发布前唯一还挡着的是代码签名，而签名属于发布方的
  流水线，通过 `finalize.installer` 和 `finalize.uninstaller` 接进来；所以 README 现在直接说「可以拿来构建
  和发布产品」，并写清未签名会让 Windows 提示「未知发布者」。没覆盖到的部分仍逐条列在当前生产状态里。
<!-- release-notes:end -->

### 技术细节

- 发布说明生成器会把相对链接提升成绝对仓库链接，好让发布正文里的路径能点开，但这一步以前没有跳过
  代码块与行内代码：变更日志引用 `[文字](目标)` 这种标记时，正文里会出现一个指向不存在文件的链接，
  而本机看不出任何异常——它要发布出去之后才看得见。现在先按行切出代码跨度，只改写其余部分；
  `scripts/verify_release_notes.ps1` 加了一条检查：段落里带 `](` 的代码跨度必须原样出现在正文里，
  所以这个缺陷不会悄悄回来。


- 打包时按「谁来读这个 bundle」决定带什么。安装包能打开项目声明的每一页，所以它全带；卸载程序只带
  `wizard.uninstall_pages` 声明的页面、对话框页面，以及这些页面按文件名引用到的图片（含 `@2x` 配对）。
  页面列表取自运行时自己读的那个字段，所以工程改页面顺序或改名都照旧；卸载页面一张图片都没引用的工程，
  得到的是一个不带图片的 bundle，而不是一个猜测。
- `output.installer_icon` 与 `output.uninstaller_icon` 指的文件作为 PE 资源注入 exe，Windows 用
  `LoadIconW` 从自身资源读它，所以它不再往 bundle 里放第二份。新增两条用例：
  `a_bundle_does_not_carry_an_icon_the_build_injects_as_a_resource` 与
  `an_uninstaller_carries_only_the_pictures_its_own_pages_name`。
## [2026.10.8]

### 新增

- 布局可以用 `accessible-name` 给控件起无障碍名字。按钮的名字本来是它画出来的字，而字画在图片里的按钮
  （示例工程的最小化、关闭、「自定义选项」几个就是）没有字可给读屏，客户端只能报出一个没有名字的按钮。
  现在这类按钮用 `accessible-name="@key"` 说明自己叫什么；写 `@key` 时按当前语言查表，写普通文本时
  原样使用，同时声明 `text` 与它时以它为准。示例工程的三个按钮已经改用它，三个语言表补上了 `minimize`
  与 `close` 两个键。这一处是 Windows 7 实机测试读无障碍树时读出来的。

### 修复

- 画出来的字里带的链接标记不再被念进无障碍名字。协议勾选框的名字以前是
  `我已阅读并同意[《服务协议》](agreement)＆[《隐私政策》](policy)`，读屏会连方括号和圆括号一起念；
  现在念的是去掉标记的那句话。

- 用自己 `scripts/install.rhai` 的工程现在能装在自己的上一版之上了。以前会报「安装脚本没有部署
  TapTap.exe」并整场回滚：运行时靠「安装前后目录里多出来的路径」判断脚本部署了什么，而重装时应用文件
  的文件都已经在目录里，差集是空的，于是判定脚本什么都没部署。现在脚本的写入原语自己记下它们写进安装
  目录的每个文件，manifest 由这份记录构成，所以覆盖安装既能替换共有的文件、删掉新版不再带的文件，也能
  在卸载时把升级装下的东西全部带走。这是 Windows 7 实机测试跑出来的第三条缺陷；修好之后在同一台机器上重跑
  了一遍升级：`data/pack.dat` 被删掉、`data/added.txt` 落地、共用文件被替换、「程序和功能」里的卸载条目版本号从
  `2026.9.22-rel.1` 变成 `2026.9.23-rel.1`，卸载后升级装下的文件一个不剩。

- 从管理员命令提示符里运行静默安装不再失败。以前在这种控制台上装到一半会报「安装器解压后端启动失败：
  句柄无效」并整场回滚——安装包把本次运行的标准输入交给了它启动的解压进程，而管理员控制台里没有一份可用的
  标准输入可以交出去。现在解压、依赖安装、启动产品与清理这几处都不再继承标准输入。这是 Windows 7 实机测试
  跑出来的第二条缺陷，而静默部署脚本正是这样运行的。

- 直接装在盘符根目录下的文件夹不再被拒绝。`--dir C:\MyApp` 以前会报「install path cannot be a drive
  root」：那条判断写成了「父目录的父目录不存在」，于是把根目录下面一层也一起挡掉了，而不只是根目录本身。
  这个缺陷是 Windows 7 实机测试跑出来的（`C:\TapTapProbe` 被拒、`C:\Temp\TapTapProbe` 正常），修好之后
  `C:\MyApp` 与 `\\服务器\共享\产品` 都能装，`C:\` 仍然被拒绝。

### 已知问题

- 被禁用的控件整个不在无障碍树里。「安装」按钮在协议未勾选时不可用，于是它连元素都不出现——读屏用户
  听不出页面上有这个按钮，更听不出它在等什么；勾选协议之后它才带着名字出现。树是按 Tab 顺序建的，而
  不可用的控件进不了 Tab 顺序。这是 Windows 7 实机测试读无障碍树时读出来的，与平台无关（Windows 11 上
  一样），要改就得决定不可用的控件在树里的位置与顺序。

### 改进

- 安装包更小了：三个运行时从 2.02-2.11 MB 降到 1.47-1.54 MB，构建器从 702 KB 降到 583 KB。运行时会被
  嵌进每个安装包，所以这一项直接落在用户下载的那个文件上；可视化构建器体积不变。

- Windows 7 SP1 x64 完成了一次实机测试：内部版本 7601 旗舰版，临时虚拟机，一个由当前构建器构建的安装包
  走完安装、卸载与两次静默运行。装出来的东西与宣传的一致——无边框圆角窗口、布局画出的背景位图与中文
  文字、`require_admin` 的管理员权限提示、应用文件连同嵌套目录落地、桌面与开始菜单快捷方式、字段齐全的卸载
  登记项、完成页启动装好的程序、卸载删净文件与快捷方式与注册表并结束正在运行的产品、静默安装与卸载
  各退出码 0 且日志完整。无障碍树也在那台机器上读了一遍：一个 MSAA 客户端（先用记事本验过它读得到标准
  窗口）读到的内容与 Windows 11 逐字节一致——窗口名、语言下拉框的名字与取值、协议勾选框的那句话都在，
  四个按钮在列。这次数值也暴露了两处不足，两处都不是平台问题：字画在图片里的按钮没有无障碍名字，读屏
  用户只会听到「按钮」；勾选框的名字带着行内链接的标记而不是只有文字。没有覆盖到的部分（讲述人与 NVDA
  没有被真的听到、窗口拖动、光标形状、服务、依赖下载、KB 更新）与这次运行的结果一起写在
  [当前生产状态](docs/zh-CN/PRODUCTION_STATUS.md)里，不再写成「理论能力」。

- 仓库首页与两个文档首页改成能快速读一遍的样子。`README.md` 原来 181 行：功能表一个格子塞进三条，
  一份把同样内容再列一遍的 20 条清单，一段讲截图是怎么量出来的说明，外加两组长链接列表，读者翻完
  还不一定知道这是个什么东西；现在 94 行（`README.zh-CN.md` 84 行，`docs/{en,zh-CN}/README.md` 同样
  改法）：三行说清它是什么，一段状态提示，一段「装出第一个安装包」（第一步就是从 Releases 取构建器与
  三个运行时，正文里只有一条命令），一张 12 行、每行一句话的功能表和一张项目目录树，最后是文档、
  参与与安全、许可各一节。删掉的都是重复的部分：那 20 条清单、讲截图怎么量出来的那段和两组链接列表；
  功能表里每一条都保留，只是各压到一行，状态提示里 Windows 7、未签名与虚拟机这三件事一句不少。
- 发布的说明从此只写用户能感知到的变化。以前它把仓库内部的事和产品的事混在同一份清单里一起发出去，
  读的人得自己在里面挑；现在发布正文只剩功能、改进与修复，内部的事留在仓库日志里。
- 从 NSIS 迁移这一页现在收的是整套 NSIS 指令集，而不只是示例脚本用到的那几十种写法。以前真实脚本里
  常见的 `ExecShellWait`、`SetDetailsPrint`、`InitPluginsDir`、`GetDlgItem`、`InstType`、`LicenseText`
  之类都只会报 `unknown`，而这一页又要求迁移前 `unknown` 归零，于是那一步对真实脚本根本走不到；现在
  对照表按 NSIS 文档逐条收录，包含 `${...}` 形式的 FileFunc、StrFunc、WordFunc、TextFunc 宏与 LogicLib
  的全部流程宏，每条都标明是配置或页面元素直接对应、要写进脚本，还是没有对应物。标号不再被当成语句，
  所以「unknown 归零」对一份真实脚本是可达的。顺带改正两处说错的判定：`IfSilent` 原先写成可以用
  `get_mode()` 问出这次是不是静默运行（脚本没有这个能力，`show_message`、`ask_yes_no` 自己会按静默
  运行作答），`ExpandEnvStrings` 原先写成「多数原语自己展开 `%NAME%`」（实际只有安装目录、依赖自己的
  路径和 `reg_read_expand_string` 会展开）。
- 「当前生产状态」里那组用例数字跟着套件改准：安装包级用例现在是 73 条，其中 25 条会开窗口，48 条
  不开（原先写作 69 条、44 条）。

<!-- release-notes:end -->

### 技术细节

- 运行时体积是一次一项测出来的，不是猜的：`opt-level = "z"` 约 −350 KB；链接器 `/OPT:ICF=3` 约
  −170 KB（MSVC 链接器默认不做这一级等价折叠）；`panic = "immediate-abort"` 约 −170 KB；Rhai 的
  `no_optimize` 与 `no_time` 合计约 −45 KB（脚本 API 都到不了）。同一批参数让可视化构建器反而增大
  400 KB，所以它改用继承 release 的 `gui` profile。panic 策略经 RUSTFLAGS 传入，而不是在 Cargo.toml
  里开那个不稳定特性——后者会让稳定版 cargo 连这份清单都读不了。
- 瘦身后的产物在 Windows 7 SP1 上重新走了一遍：不用管理员权限静默安装（应用文件连嵌套目录落地、项目脚本建目录、
  manifest、卸载程序）、向导把页面画出来（截图上读得到语言选择器）、卸载（日志「the product is
  removed」，注册表清空）。`scripts/smoke_backends.ps1` 用真实 ZIP 与 7z 过了三个运行时，Win7 导入
  审计在构建时通过。

- Windows 7 实机测试是在 QEMU 里跑的，方式记在这里好让下一次可以重来：这台机器上 VBS/HVCI 占着虚拟化，
  WHPX 一启动客户机就报 `Unexpected VP exit code 4`，于是改用 TCG 纯软件模拟（`-accel tcg,thread=multi`），
  既不需要管理员也不需要重启。客户机无头运行（`-display none`），驱动方式是一个自写的 PowerShell 脚本：
  走 QMP 发键鼠、`screendump` 截图、Windows 自带的 `Windows.Media.Ocr` 读屏定位控件，客户机的回读走
  COM1（QEMU 的 `-serial file:`），因为 vvfat 的 U 盘只在虚拟机关机时才把改动写回宿主目录。安装媒体与
  共享盘做成两块 vvfat U 盘，两块卷标相同、Windows 只挂载其中一块，因此安装完成后不再挂应答盘。
  实机测试用的应用文件是现造的：用 `gcc -mwindows` 编一个小 Win32 程序当产品，外加几 MB 数据与一层嵌套目录。
  这些脚本不在仓库里，它们是这台机器的工具，不是产品的一部分。
- 迁移指南里 `AllowRootDirInstall` 那一行跟着这次修复改了判定：安装包拒绝盘符根目录本身，所以
  `AllowRootDirInstall true` 授予的那种安装在这里没有对应物，判定从 `none` 改成 `manual`。
- 端到端套件现在会清掉上一次被中断的运行留在这台机器上的东西。用例自己的 drop 守卫在进程被杀时跑不到，
  留下的是一个指向已被删除的临时目录的「程序和功能」里的卸载条目——「程序和功能」里列着它，点卸载必然失败。套件在构建
  任何东西之前先扫一遍 `HKCU` 下属于自己探针的登记（名字前缀 `nano-installer`），只删掉记录里的安装目录
  已经不在的那些，因此不会碰到另一个进程正在跑的用例。`scripts/clean_probe_installs.ps1` 管的是管理员权限才够
  得着的那一半：探针在管理员会话里装出来的 MSI 产品登记在 HKLM，普通运行的套件收不回来，这个脚本列出并
  删除它们（同样只删包与安装目录都已不在的那些），需要管理员权限时会说明。新增用例
  `a_stale_probe_registration_is_reaped_and_a_live_one_is_left_alone`，两份用例表与覆盖页的计数跟着改
  （套件 388 条、安装包级 74 条、不开窗口 49 条）。
- 迁移检查器修了两处会埋掉真实脚本的缺陷。一是 NSIS 自带头文件里的宏按 `${GetSize}` 写，而表里那一行
  写作 `GetSize`，于是 FileFunc、StrFunc、WordFunc 这些宏在真实脚本里永远匹配不上；现在按名字取出
  `${...}` 里的那一段再查表，字面名字仍然先查，`${If}` 因此还落在 LogicLib 那一行。二是标号（`done:`）
  原来被当成一条语句报 `unknown`，而一个真实脚本的每个函数里都有标号，`-FailOnUnknown` 于是永远不可能
  通过。新增的样例 `examples/nsis-migration/instructions.nsi` 把 NSIS 文档里的每条指令、每个属性、每个
  自带头文件的宏各写一行（403 条语句），CI 里与 `legacy.nsi` 一起用 `-FailOnUnknown` 跑，对照表的完整性
  从「对着一个脚本」变成「对着语言本身」；`legacy.nsi` 那份报告仍是 92 条语句、31 direct / 43 script /
  13 none / 5 manual，与两份指南正文里引用的数字一致。两份指南的对照表现在各 179 行、逐行判定相同。
- 每一个已发布版本的说明都重分过一次：仓库自己的事（流水线、分支保护、测试套件与报告、依赖与发布
  核对脚本、文档索引、社区档案）移到标记之下，发布正文只留用户能感知的部分，GitHub 上这些版本的正文
  已按新正文重新发布。此前发布过的 `2026.9.30`、`2026.9.29`、`2026.9.28`、`2026.9.17-r2` 与
  `2026.9.15` 都在其中，五个版本的正文合计从 538 行收到 312 行。
- `scripts/audit_release_notes.ps1` 是新的检查，CI 里排在 `scripts/verify_release_notes.ps1` 之后，发布
  任务在拼正文之前也会再跑一次：它逐段读 `CHANGELOG.md`，要求每段都有标记，且标记之上没有仓库专属的
  词汇（仓库脚本、工作流文件、Cargo 命令、分支保护、依赖机器人之类），命中就报出行号与命中的词。
  有三处故意不查：项目自己的 `scripts/` 目录是产品词汇；示例工程住在 `crates/` 与 `examples/` 下，
  提到它们是产品说明；而「流水线」这个词留给读者那一侧——构建器把做好的安装包交给项目自己的签名
  流水线，说的是用户的流水线。规矩写进了 `docs/{en,zh-CN}/BUILD_AND_RELEASE.md` 的「发布说明」一节与
  本文件开头。
- 例行依赖升级：`tempfile` 3.25.0 → 3.27.0（只有测试用到）与 `roxmltree` 0.20.0 → 0.21.1（布局 XML
  解析，随运行时编进三个 stub）都直接合入，套件全绿。按新的 lock 重建，五个产物与 v2026.9.30 相差
  几 KB：0.69 / 3.84 / 2.11 / 2.07 / 2.02 MB（v2026.9.30 是 0.68 / 3.84 / 2.10 / 2.07 / 2.01 MB），
  三个运行时的区间因此是 2.02-2.11 MB，`PRODUCTION_STATUS`（两语）里的区间跟着改准。
- 可视化构建器的 GUI 框架升到 `eframe` 0.35（0.33 → 0.35）。这一次不是改个版本号就能过的：新版把
  `App` 的入口从 `update(&Context, &mut Frame)` 换成 `ui(&mut Ui, &mut Frame)`，侧栏与上下两条面板
  合并成一个 `Panel`（`Panel::left/top/bottom`，`exact_height` → `exact_size`、`default_width` →
  `default_size`、`width_range` → `size_range`），`Context::style_mut` 换成 `all_styles_mut`，
  `TextEdit` 的边框从 `bool` 换成 `Frame`，滚动源里的 `drag` 从 `bool` 换成 `DragScroll`。无头绘制
  用例跟着改用 `Context::run_ui`，与实际窗口走同一套面板。移植只动了这一个文件里的六处，外观没有跟着
  变：新旧两个二进制各自开窗口拍图，窗口尺寸一致（1093x776），逐像素差别与「同一个构建拍两次」的噪声
  同量级，也就是没有肉眼可见的差别。
- 代价如实记下：`nano-installer-gui-x64.exe` 从 3.84 MB 涨到 5.58 MB（+1.74 MB）。egui 0.35 把
  accesskit 与新的 CPU 光栅器（`vello_cpu`）变成强制依赖，`default-features = false` 也关不掉。
  涨的只有这一个开发工具：安装包与三个运行时的体积不受影响（0.69 / 2.11 / 2.07 / 2.02 MB）。

## [2026.9.30]

### 改进

- 文档站换了语言就整页换。每一页只用一种语言，顶栏的下拉菜单负责切换，切换落到另一种语言的**同一页**；
  站点根目录按浏览器语言选一个落地，从 `/en/`、`/zh-CN/` 进来时记住这个选择。
- 文档改成按用户的路子讲。第一步是从 Releases 下载构建器与三个运行时，不必先装 Rust 或自己编译；
  从源码构建挪到页面末尾的一节，标成贡献者的路径。
- Windows 7 的说法改准了。功能表里原来写「Windows 7 SP1 x64 及以上」，读起来像已经支持，现在写成
  「面向它构建、但 Windows 7 本身未验证」：每次构建都以这条基线为目标，导入审计守着它，但没有任何
  安装包在真实 Windows 7 SP1 机器上跑过。要发给 Win7 用户，请照文档里的实机测试流程自己测一遍。
- 文档里不再有只写一种语言的页：一棵树里有的页，另一棵树里就有同名的一份，用例说明与文档地图都补齐了。
- 文档里的运行时体积按实测改准：三个运行时是 2.01-2.10 MB，原文写的「约 1.8-1.9 MB」差了一成。

### 修复

- 项目自己的两个 JSON 现在容忍 UTF-8 BOM。`installer_config.json` 与 `locales/*.json` 带 BOM
  （Windows 上的编辑器、PowerShell 的 `Set-Content -Encoding UTF8` 都会写）时，原来会被直接拒绝，
  报的是「expected value at line 1 column 1」，而文档恰恰是让人手写这两个文件。现在读的时候先摘掉
  BOM，它也不会跟着进安装包；布局 XML 一直没事。

<!-- release-notes:end -->

### 技术细节

- 发布之后的核对从「job 绿了」变成一条命令。`scripts/smoke_release.ps1` 按 tag 把全部资源下载下来，
  逐个重算摘要与 `SHA256SUMS.txt` 对照，读构建器与 GUI 的版本资源并要求与 tag 同名；除非 `-SkipUi`，
  它还会用**下载来的**构建器与 stub 把 TapTap 示例构建出来、把示例声明的每一页真的跑一遍并对照工程
  自己的布局检查：画出来的是「用户收到的字节」本身，而不是源码构建出来的东西。实测这一次：
  v2026.9.29 五个摘要全对、两个面向产品的可执行文件都报 2026.9.29、9 张快照全过；`v2026.9.17` 默认被
  拒（它早于摘要清单），加 `-AllowNoDigests` 后通过并报出 2026.9.17；不存在的 tag 报 release not found。
- 发版的收尾写清楚了：issue 表单里的版本占位符跟着版本走（这次改成了 `v2026.9.30`），这条规矩进了
  `docs/{en,zh-CN}/BUILD_AND_RELEASE.md`，与「怎么核对一个已发布版本」一节放在一起。
- 发布阻塞项里那条「没在 Windows 7 真机上实机测试过」原来只有要求、没有做法，现在补成了可照着执行的流程：
  准备什么机器与补丁（SP1 build 7601、KB3033929，涉及下载依赖时还要 KB3140245 起支持 TLS 1.2）、
  用发布出来的构建器与 stub 构建哪一份安装包、按顺序观察哪九件事（窗口与 PNG 绘制、拖动最小化、
  切语言、走完每一页、装完核对文件/快捷方式/卸载项/manifest、脚本做了什么、卸载回收、读屏念出页面与
  输入、服务的安装与移除），以及结果记到哪里（PRODUCTION_STATUS 的「已验证」、CHANGELOG 的「已验证」，
  并改掉文档开头那句「从未被观察过」）。同时写明何时需要重跑、以及它证明不了什么（32 位 Windows 7 与
  ARM64 不支持，没有 SP1 的机器不是这条基线）。阻塞项本身也指向了这份流程。
- 文档的语言整理了一遍。站点首页原来是**一句中文接一句英文**交替写的，读起来两头都不顺；现在
  中文与英文各自成段，中间用一条分隔线断开，每段自带本语言的截图、状态提示、指南表和「仓库文件在
  GitHub」那一行，中文段里 0 个英文句子、英文段里 0 个汉字。每页顶部那行提示也按页面语言各说各话
  （中文页给中文，英文页给英文），不再是中英挤在一行。`llms.txt` 的抬头、分组标题与 `llms-full.txt`
  的说明统一用英文（它是给工具读的，规范也是英文），页面条目仍然各用各的语言；站点首页是中英双语的，
  所以新增了按页面覆盖分组的开关，把它排除在英文合成文档之外（合成文档现在是 AGENTS.md 加 15 个英文页）。
- 这一轮新写的中文段落按中文重写了一遍，去掉直译腔与破折号堆叠：Windows 7 实机测试流程、构建与发布里的
  镜像与「核对一个已发布的版本」、项目结构里的「文档站」、以及 README 与生产状态里的几处。
- 这一轮之前就存在的中文页全部通读并整理了标点。改法不是把破折号一律换掉，而是按中文该用的
  标点逐处判断：解释用冒号，另起一句用句号，追加用逗号，补充说明用括号。先做最脏的四页：
  `MIGRATION_FROM_NSIS`（16 处英文式插入语）、`BUILD_AND_RELEASE`（22 处）、`PRODUCTION_STATUS`
  （14 处）与 `TEST_COVERAGE`（13 处）；随后把剩下 9 个文件里的 74 处一并改完（用例说明表 43 处，
  架构、配置、布局、脚本、插件、测试计划与界面各若干，加上 `README.zh-CN`）。`docs/zh-CN/` 下的每
  一页现在都是 0 处破折号，行数一行未增未减（插入与删除逐文件相等；改动前后抽出的代码片段、数字与
  HTML 标签逐文件一致），只动了文字，没动技术内容。改完又通读了一遍标点：同一句里出现第二个
  冒号的 25 处，按句子本来要表达的意思换成逗号或句号。
- 文档站的语言开关由两份检查守着：树里的页按名字配对，`docs/` 根目录下的页（agent 的文档地图）配中文树
  里的同名页，首页本身是选语言的入口页；页名写在 `docs/index.html` 里，`scripts/audit_docs_languages.ps1`
  拿它和两个目录逐个核对，路由本身由 `scripts/check_language_switch.js` 在没有浏览器的情况下跑一遍；
  两个检查都在文档工作流里。
- `PRODUCTION_STATUS`（两语）里的运行时体积对完实测之后，顺带核对了 `time` 0.3.55 升级后的体积：
  五个产物与 v2026.9.29 完全一致（0.68 / 3.84 / 2.10 / 2.07 / 2.01 MB），这个发布指标没有变化。
- Windows 7 的说法落在这些地方：两个首页的状态提示、`WINDOWS_COMPATIBILITY`（两语）与
  `PRODUCTION_STATUS`（两语）。原文写的是「基线是每次构建的目标、导入审计守着它」，现在补上后半句：
  这只是关于导入的论证而不是实测。
- BOM 的实现：构建器读配置、逐语言检查、以及打进安装包的字节都过同一处，所以 BOM 不会跟着进安装包。
  在此之前 `serde_json` 会以「expected value at line 1 column 1」拒绝带 BOM 的文件。布局 XML 一直没事，
  XML 解析器本来就按规范处理 BOM。
- 文档改口径的落点：GUI 页、`BUILD_AND_RELEASE` 的开头与仓库根目录的两个 README。构建器找运行时的
  顺序（自己旁边、旁边的 `stubs`、`--stubs`、`NANO_INSTALLER_NATIVE_STUB_DIR`）、输出的默认落点、
  以及未签名会触发 SmartScreen 提示都写明了。
- 两份对照页是逐条翻译出来的：`docs/en/TEST_CASES.md` 是用例说明的英文版（386 条；源码里 216 条用例
  没有 doc comment，所以是逐条翻译的，翻完逐条核对用例名、代码片段与数字），`docs/zh-CN/AGENTS.md`
  是 agent 文档地图的中文版。语言检查因此不再允许例外：一棵树里有的页，另一棵树里必须有同名的一份，
  根目录下的页要在中文树里有同名的一份。顺带一个好处：英文测试报告不再退回 doc comment 或用例名，
  386 条都有了自己的英文说明；`scripts/audit_case_descriptions.ps1` 现在默认两种语言都查
  （也可以 `-Language` 只查一种）。
- `CODE_OF_CONDUCT.md` 换成 Contributor Covenant 2.1 的完整原文，执行联系方式只替换成一个账号；
  社区档案现在把它认成 Contributor Covenant。之前多写了一句说明、又在文末加了一节项目自己的话，
  GitHub 就不认了，所以项目自己的两条约定（中英文都能写、只争代码不争人）与上报路径改放在
  `CONTRIBUTING.md` 的行为一节。
- `main` 上了分支保护，现在三条规矩对管理员同样生效：强推与删除分支由一条没有豁免的 ruleset 挡住
  （先在一条临时 ref 上试过才落到 `main`）；改动一律经 PR 进入，因为必需检查得在落地那个提交上是绿
  的，而直推的提交在推上去之前根本没法先跑检查；`Native Win7+ Build` 与 `Setup End to End` 就是那两项
  必需检查，分支还要先与 `main` 同步。PR 不需要批准（一个人维护的仓库，这条规矩管的是检查），合并后分支
  自动删除。规矩写进了 `CONTRIBUTING.md` 与 `AGENTS.md`。
- `ci.yml` 的触发收窄到 `main` 与 PR。一次分支推送会同时产生 push 与 pull_request 两次同样的套件，
  supersede 会结束较旧的那次，于是同一个提交上留下 cancelled 的检查记录；而必需检查一旦是 cancelled，
  分支保护就直接拒绝合并（实测报 `2 of 2 required status checks are cancelled`）。现在分支由它的 PR
  回答，`main` 由自己 push 的那轮回答，发布前的检查读的正是后者。
- 仓库安全设置打开了：secret scanning、push protection 与 Dependabot 安全更新（另外两项 secret
  scanning 能力属于付费档，公开仓库也开不了）。

## [2026.9.29]

本次发布的头条是**插件**：第三方照 `include/nano_plugin.h` 编一个 DLL 随安装包发布，脚本用
`plugin_call("dll::function", [...])` 调它；这份契约属于头文件而不属于某一种语言，仓里同时有 Rust
与 C 两份示例互相钉住它。插件经宿主写下的文件与注册表值都记录，所以卸载照样把它们收回去；运行时
永远加载不了的 DLL（32 位、ARM64、不是 DLL）在构建期就被点名拒绝。文档站的每一页同时是一个
Markdown 文件，取下来读或者交给 agent 读都是同一份。

### 新增

- 第三方可以给安装包写插件了，规范就是一份头文件。工程在 `resources.plugins_dir` 点名一个目录，里面每个
  DLL 都随安装包走（读回来时对一遍构建记下的摘要，第一次用到才解到临时目录），脚本按 NSIS 那种形状调用：
  `plugin_call("dll::function", ["参数", …])` 取回它交回的第一个值，`plugin_values` 取回全部。契约写在
  `include/nano_plugin.h` 里，三条规则：文本进、文本出；要写就走宿主；不认识 ABI 版本就别读后面的字段。
  宿主交给插件的服务有 `push`、`log`、`window`、`cancelled`、`install_dir`、`write_file`、
  `write_registry` 与 `error_text`。文档在 `docs/{en,zh-CN}/PLUGIN_API.md`，可抄的实现在
  `crates/nano-installer-plugin-sample`（Rust）与 `examples/plugin-c/sample.c`（C）。
- 这个 ABI 属于头文件，不属于某一种语言。C 那份示例只用 MSVC 和 `include/nano_plugin.h` 编出来，不经过
  Rust 工具链；端到端用例会各装一次带两份示例的安装包并驱动它们——两个独立实现互相把对方钉在同一份头文件
  上。写它的时候发现一处必须写进规范的东西：C/C++ 里少一个 `__declspec(dllexport)`，DLL 照样编得出来、
  也加载得起来，可就是没有那个名字的导出，而且什么都不说。头文件因此多了 `NANO_PLUGIN_EXPORT`，放在签名
  旁边，而不是让每个作者自己踩一次。
- 插件**只经宿主写**才进 manifest，这是「卸载只删 manifest 里记的东西」这条承诺的一部分：`write_file` 只
  收安装目录里的路径，`write_registry` 按脚本原语的方式记录。插件想*读*什么、*查*什么，直接调 Win32 API
  就行——它是这个进程里的原生代码，只有写要过宿主。
- 构建期就拒绝这个运行时永远加载不了的 DLL，并点名是哪一个：32 位映像、ARM64 映像、不是 DLL 的可执行
  文件、或者根本不是 Windows 映像的文件。让作者在构建时知道，而不是在别人的机器上收到一句「不是有效的
  Win32 应用程序」。
- 迁移指南里那几行「这里没有插件 ABI」改判了：插件调用变成 `plugin_call`，DLL 自己按我们的头文件重编；
  现成的 NSIS 插件仍然加载不了（32 位，而且通过 `extra_parameters` 回调 NSIS 自己的运行时），这一点
  在指南里写得比从前更清楚，而不是含糊过去。

### 修复

- 两份 README 上的截图不糊了。之前提交的是 96 dpi 那一档，在会缩放的屏幕（或放大过的浏览器）上，
  浏览器只能自己把缺的像素补出来，于是看着发虚；现在换成 192 dpi（200% 缩放）那一档，同样的
  `width="720"` 在 HiDPI 上就是每个 CSS 像素两个设备像素。

<!-- release-notes:end -->

### 技术细节

- 截图换档的量法：原来是 720x450，一个布局像素一个文件像素，而 README 里按 720 CSS 像素显示；
  实测这批资源确实撑得住 200%：`logo@2x`、`v2_logo_tagline@2x`、`btn_close@2x`、`select-arrow@2x`
  与「把 1x 放大一倍」的差别分别是 14.7、28.5、16.3、64.7（满分 255），是真的 2x 图而不是放大图；
  文字在 200% 下也是按 2 倍字号重新光栅化的。有一点如实说明：页面背景 `bg_main@2x` 与「1x 放大一倍」
  只差 0.37/255——它本身是张平滑的图（1x 下相邻像素差 0.71），放大它不丢东西，所以背景这一层不会有
  额外细节可拿，能变清晰的是文字、logo、标语和那些小图标。

- 一个跑失败的套件现在真的会留下报告。这条路上有两处「读一个不存在的东西」，都在
  `Set-StrictMode` 下直接终止脚本：一次是构建没跑起来时 `run_e2e_setup.ps1` 去读插件的构建结果
  （`$plugins.Output`、`$pluginC.Command` 为 `$null`），一次是共享的 HTML 渲染器拿到 `$null` 的
  集合却去读 `.Count`。发现它的是那个依赖升级 PR：Rust 构建失败后，脚本先正确打印「运行时构建失败，
  套件没有运行」，紧接着以「The property 'Output' cannot be found on this object」死掉，**一份报告
  都没留下**——最需要证据的那次运行反而没有证据。现在三处都按「缺席就说缺席」处理：缺少构建结果时
  报告写明这一项没跑（区分「因为前一步失败而没跑」与「这台机器没有 C 工具所以没跑」），渲染器在入口
  把 `$null` 集合统一读成空集合。`scripts/verify_reports.ps1` 把这条路径钉住：用全套 `$null` 渲染一次
  （模拟一次什么都没开始的运行），再用真实目录里读出来的一条用例渲染一次，两次都必须写出页面并带上
  自己的标题/内容。它一秒跑完、不需要套件也不需要桌面，所以进了 CI；实测把渲染器里那十行防线删掉，
  它就会以同一类错误失败。
- 流水线不再为 tag 推送跑一遍测试。tag 推送是发布事件：产物由 `release.yml` 构建发布，而发布前的检查读的是
  「这个提交背后这套套件绿过」——tag 推送自己触发的那一轮会变成**更新的一次、还在跑**的整套套件运行，
  检查于是拒绝了一个刚刚绿过的提交。v2026.9.28 就是这么被拒的：那一轮跑完、重跑一次发布作业才发出去。
  现在 `ci.yml` 只在分支推送、PR 与手工派发时跑；同一个提交测两遍本来也买不到什么。按 tag 派发整套套件
  这条退路不受影响，它是 `workflow_dispatch`，与 `push` 的过滤无关。

- 依赖升级本身不改产品行为，但**两个各自绿的 PR 只要都动 `Cargo.lock`，合并后的那一份就可能不一致**：
  这次 `rfd 0.17` 的 diff 删掉了 `windows-sys 0.48.x` 全家，而 `winapi-util` 仍在引用
  `windows-sys 0.48.0`，于是合并后的 lock 指向一个已经不存在的包。表现是 CI 里那条 `--locked` 构建
  0.6 秒就退出，报告里只有一句 cargo 的原话：`the lock file needs to be updated but --locked was
  passed`。修复是 cargo 自己解出的一行（`winapi-util` 改引 `windows-sys 0.52.0`），并做了前后对照：
  把提交里的那份还原，`cargo metadata --locked` 退出 101；换回修复版退出 0。写在这里是因为它不是
  代码错，而是合并本身的产物——两张都绿的 PR 之间 main 仍可能构建不起来，而只有合并后的那份文件
  会被真正构建。

### 已验证

- 插件这条路的证据分三层。九条单元用例：宿主交给插件的那张表逐字段对得上头文件、`dll::function` 的写法、
  以及构建期拒绝三种 DLL（32 位映像、可执行文件、根本不是映像的文件——后三条真的跑一次 `pack_project`，
  看它点名哪个文件失败）。四条安装包级用例：两次真的装一遍带插件的安装包（一次带 Rust 那份示例、一次带
  只用 MSVC 编出来的 C 那份），取回的值逐条核对，插件经宿主写下的文件与注册表值在卸载之后都不在了，
  往安装目录外写被当场拒绝并把原因交回脚本，失败与拒绝 ABI 的插件按名字报给脚本；其中一条还让**卸载脚本**
  去调插件——那是另一个映像的另一次运行，卸载程序带的是自己那份 bundle，所以这条同时说明插件在那份里也
  随包走。本机整套套件 386 条
  全跑到（385 通过、0 失败、1 忽略；这次桌面是解锁的，两条指针用例也通过了），
  `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`
  与三个审计脚本（用例描述 386/386、测试目标、脚本编码）全部退出码 0。
- 插件 panic 的行为是量出来的，不是推测：Rust 在 panic 要穿过 `extern "system"` 边界时直接中止进程
  （本机看到 `thread caused non-unwinding panic. aborting.`），宿主根本来不及报告。所以头文件与插件文档
  写的是「不允许任何异常或 panic 逃出导出函数」，而不是留一句「宿主会接住」。

### 改进

- 仓库的门面按「外人第一次看到它」重写了一遍。两份 README 开头多一张截图，就是 TapTap 那个工程装出来的
  第一页，`scripts/capture_setup_snapshots.ps1` 在 96 dpi 下截的中文、英文各一张，页面本身由截图脚本拿工程
  自己的布局逐项核对过；更新包、读屏、插件这三项能力补进了特性表；文档一节给出 Pages 站点、配置参考、
  插件规范与 `SHA256SUMS.txt` 各自的位置；克隆要从 LFS 取二进制这件事也写明了，源码 ZIP 里拿到的是指针文件。
- 想要人参与，门槛就得写下来。`CONTRIBUTING.md` 说明怎么装（LFS、钉住的工具链、构建与测试脚本）、一个改动
  必须过哪几条命令，以及几条这个仓自己才有的规矩：发布基线、crate 之间的依赖边界、插件 ABI 只许追加、
  配置项改动必须同时改中英两份文档。`SECURITY.md` 说明漏洞走私有上报而不是 issue，并列出哪些**不是**漏洞
  （未签名、按设计需要管理员权限、安装程序本来就要写文件、示例里的品牌素材）。
- `.github` 下补齐了社区文件：缺陷、插件问题、功能请求、使用提问四张 issue 表单（因此关掉了空白 issue）
  与一份 PR 模板。PR 模板把「必须过的检查」和「这个仓自己才有的规矩」做成勾选项，让评审回到规则上，
  而不是靠谁记得。仓库的私有漏洞上报已开启；`CODE_OF_CONDUCT.md` 写清了这个仓期望什么样的行为、
  违反了会发生什么、以及往哪儿报——它是 Contributor Covenant 2.1 里这个项目真能执行的那一部分，
  而不是把整篇抄一遍。每周一次的开源依赖更新也配上了：分组、限量，改动仍然由人看完再合，
  因为归档与 Win32 那几个 crate 得先在 Windows 7 基线上编过、套件全绿才算数；同一个大版本号之外的
  补丁与次版本合并成一条，大版本单独一条——它常常要跟着改这个仓自己的代码，不该替八条无关的升级
  背锅。
- `examples/` 有了一份索引：三个目录各自是什么、各自能证明什么，以及动手抄之前该知道的两件事——
  示例里的素材不属于你（归权利人），TapTap 的应用文件不在仓库里，所以新克隆的目录要先自己放一个
  压缩包才构建得出来，截图脚本那句「写一个临时应用文件、用完删掉」也一并写明。
- 文档站开始对 agent 也开门。站点本来就是个 docsify 外壳：发布出去的 HTML 里没有一句正文，agent 抓
  站点根拿到的是空壳；但每一页本来就是与它并列发布的 Markdown 文件（`Content-Type: text/markdown`），
  缺的只是「去哪儿拿」。于是 `docs/llms.txt` 按 llms.txt 的写法列出每一页、每条都直接指向那一页自己的
  Markdown 文件并带一句说明，另有 `docs/robots.txt` 与 `docs/sitemap.xml`；每页顶部多一行「本页
  Markdown」提示（人和 agent 都看得见），`docs/index.html` 里补了站点级 JSON-LD。这三个文件由
  `scripts/build_docs_index.ps1` 从 `scripts/docs_index.json` 生成，`-Verify` 用的就是同一份代码，所以
  生成与检查不可能对不上：页面没有条目、条目指向不存在的文件、标题与页面自己的 `# 标题` 不一致、说明
  为空、仓库文件搬走、页面不属于任何分组，全都失败——新增一页却忘了写它那一行，会在 PR 的 CI 里失败，
  而不是悄悄从索引里消失。实测：三个失败路径都真的抛出，本地无头 Edge 渲染确认提示在深层页、目录页和
  首页三种地址下都指向正确的 `.md`。
- 这一层又补了两份「只取一次就够」的东西。`docs/AGENTS.md` 是这套文档自己的地图：哪个问题看哪一页、
  两种语言怎么对应、机器可读的入口在哪——它故意没有中文版，因为读者正是已经在读英文 `AGENTS.md` 与
  `CONTRIBUTING.md` 的那类 agent，再抄一份只会和它指向的东西一起漂移（`docs/zh-CN/TEST_CASES.md` 是
  另一个这种文件，两份都在自己的正文里写明了原因）。`docs/llms-full.txt` 把英文文档合成一份（213 KB、
  17 页），每页前面写上它自己的地址，给「宁可只发一次请求」的读者；测试覆盖表没收进来，那是用来查的表
  而不是通读的内容。它收哪些页由 `scripts/docs_index.json` 里分组自己的 `inFull` 标记决定——新页面因为
  所在分组自动进来，不靠谁记得更新名单；而「写了却不是页面」的名字、以及「没有任何分组要这份文件」，
  都会让检查失败。两份 README 的「文档」一节也写上了这件事，免得这层能力只有读源码的人知道。

### 变更

- 工作流里的 runner 镜像改成写死名字：Windows 那几个 job（含**发布**的那个）用 `windows-2025-vs2026`，
  Ubuntu 那几个用 `ubuntu-24.04`。理由和固定 nightly 一样——发布出去的可执行文件由哪套镜像编出来，
  应该由一个能被读、能被测的提交决定，而不是由 GitHub 的日历决定：`windows-latest` 已经在我们没有任何
  提交的情况下换过一代 Windows。这两个名字就是今天 `-latest` 解析到的东西（job 日志里写着
  `Image: windows-2025-vs2026` 与 `Image: ubuntu-24.04`），所以现在什么都不变；等 GitHub 挪动 label，
  改这一行才是那个刻意的动作。`ubuntu-latest` 已宣布 2026-10-19 迁到 Ubuntu 26，这也是顺手避开的坑。
  注释不是机器能检查的承诺，所以配了 `scripts/audit_workflow_images.ps1`：某个 job 退回 `-latest`、
  镜像写成它读不出来的表达式、或者**发布 job 与给 tag 背书的那套套件不再用同一个 Windows 镜像**
  （那时被审计的二进制就不是发出去的那个），它都会失败。两条失败路径都实测过。
- 七个 crate 一律 `publish = false`。它们是这个仓自己的构建单元，不是给别人 `cargo add` 的库：只在 Windows 上
  编、由 `scripts/build.ps1` 一起建，其中几个存在的唯一理由是不让某个归档后端进到另一个二进制里。单独发一个
  出去，等于发布一个「入口是生成出来的可执行文件」的库。理由写在 `Cargo.toml` 的注释里。
- 删掉三样没人引用的东西：根目录 `build.rs`（根清单是 virtual workspace，没有任何包声明它，所以它从来没被
  编过；它引用的 `assets/nano-installer.ico` 在这个仓里并不存在，正文还留着「语言包内嵌」时期的两百多行
  死代码）、`check_dpi.ps1`（手工探 DPI 的脚本，布局与截图脚本已经覆盖它）与 `rebuild-all.bat`（四行，
  只是转手调用 `scripts/build.ps1`）。全仓检索确认没有第二处引用。

## [2026.9.28]

本次发布把向导交互、项目脚本与读屏三条线一起补齐了：字段按工程写下的规矩判断取值，长列表可以滚动，
正在跑的任务能中途停下；脚本的提示与提问画在产品自己的卡片上，脚本可以把要用的辅助程序与依赖随安装包
带走，也可以只发一份字节变了的更新包。读屏这边，输入框里敲进去的每一个字符都会被念出来，走 `IDispatch`
晚绑定的客户程序拿到的答案与走 `MSAA` 接口的逐项一致。这一版的 5 个产物连同 `SHA256SUMS.txt` 摘要清单
一起发布，下载下来的文件可以逐条核对。

### 新增

- 企业分发的 MSI 包也能在构建里签名了：配置里多一个 `finalize.package`，构建写出 `.msi` 之后把那个文件
  交给工程自己的命令（和 `finalize.installer` 同一个写法，`%1` 是包的完整路径）。签名会改写文件，所以
  构建日志与结果里的包大小是命令跑完之后从磁盘上量的；命令退出码非零就中止构建，那份包也不会留在磁盘上。

- 脚本发出的提示、报错和提问画在向导窗口里的卡片上，和产品自己问的那张用同一份布局：卡片的标题
  就是脚本写的那句话，提问带上「是」「否」两个答案，用户点中的那个就是脚本接着往下走的答案。
  没有对话框布局、静默运行，或者窗口还没建立时，仍旧用系统对话框。
- 输入框可以带上工程对取值的规矩：必填，按字符数算的最短与最长长度，以及一段掩码——`*` 代表
  任意长的一段（可以为空），`?` 代表恰好一个字符，整段值都要对得上。没写规矩的字段一律合格，
  可留空的字段空着也算合格。页面可以拿「合格」「不合格」当按钮的启用条件，也可以用一条提示说出
  值最先破坏的那条规矩，文案按工程自己的语言查表。空的输入框照样能点进去。
- 下拉框和单选按钮成为页面能提供的选择，不只是语言控件。下拉框按工程声明的选项列出来，收起时
  显示当前那一行的文字；单选按钮按组归属，一组任何时刻只持有一个取值，布局可以标出起始选中的
  那一行；按钮可以按「某一行被选中」来决定自己能不能点。
- 长列表可以滚动。声明 `scrollable="true"` 的容器保住自己拿到的尺寸，子元素按各自声明的尺寸
  排开，放不下的部分整体裁掉。滚轮每格移动 48 像素，尾部一条滚动条说明列表露出了哪一块，点滑块
  两侧的轨道各翻一页；被滚过去的那一行既不画出来，也不再登记点击，列表下方的按钮因此能接到原本
  会被它吃掉的点击。
- 跑着的任务可以停掉。`cancel` 按钮，或者对关闭提问回答「是」，都会让任务在下一个检查点停下，
  撤回已经写下的内容，而不是在机器上留下一份装了一半的产品；工程脚本能看到同一个取消请求。
- 工程可以把脚本要用的辅助程序一起打进安装包：在配置里指明目录后，目录按原样进包，子目录也在内，
  脚本拿到解好的路径就能把它跑起来。工具放在临时目录，不会变成已安装产品的一部分，也不会进卸载
  清单。没指明目录的工程不会带上任何工具；脚本向一个没带工具的安装包要工具时，拿到空路径和一条
  日志告警，安装照常继续。
- 脚本可以写入当前用户的环境变量，也可以让某个扩展名默认用这个产品的程序打开。写过的值和建过的
  键都会记下来，卸载只按记录收回这些：环境变量记的是值而不是键，`PATH` 不会跟着被删掉。
- 页面之间可以前后走：按钮用 `next` 与 `back` 两个动作在工程声明的页面之间移动，走到头就停住，
  不打转。页面还可以声明自己是报告进度的页还是结束页，许可页、选项页因此可以排在它们前面；
  一个职责只能由一个页面承担。
- 工程可以把安装内容切成组件，让用户挑着装。`resources.payload_file` 之外，`components.items` 里的每个
  组件带自己的 ZIP 或 7z 归档，页面上同名的 `Checkbox` 决定这次装不装它；工程写在组件上的 `required`
  一律装，页面上没有这个复选框（含静默运行）时按 `default` 决定。脚本用 `is_component_selected` 与
  `selected_components` 读到同一个答案。所有归档由同一个运行时解压，格式不一致的组件在构建时就被
  拒绝；两个归档带同一个相对路径的组件在安装时报错，而不是按声明顺序互相覆盖，用户装到的东西不再
  取决于工程把组件排在前面还是后面。
- 脚本读得到用户留在页面上的取值。文本框里的字、下拉框和单选组当前的那一行，各按布局里的控件 id
  或组的名字取回，页面没有声明的 id 读成空串而不是报错；静默运行没有页面，读到的也是空串。
- 工程可以声明机器上必须先有的东西，安装时先补齐、再装产品。每条依赖写清怎么认（查一个文件，或查注册
  表的某个值是否存在、是否等于某个值、是否不低于某个版本）、怎么装（随安装包带一个 `.exe`，或按 URL
  下载一个），以及缺了算不算致命：已经有的不动，缺的装上，必需的装不上就停下并说出依赖名与安装程序的
  退出码，非必需的只记一条告警。下载回来的程序要先对得上工程记下的 SHA-256 才允许跑，对不上就地删掉。
  装进机器的是依赖本身，它不在卸载清单里——产品卸掉之后，机器上原本缺的东西仍然留着。脚本要自己挑时机
  时，`dependency_installed`、`install_dependency`、`download_file`、`download_file_with_hash` 和
  `sha256_of_file` 问的是同一份声明、走的是同一条取文件的路径。
- 脚本能读写注册表里的每一种类型：文本、可展开的文本、多行文本、DWORD、QWORD 与二进制，也能只问
  一个值在不在、机器把它存成了什么类型；用错类型的读法返回空值而不是硬把值转一次。键名可以在根键
  后面带上 `32` 或 `64`，指名 64 位 Windows 里的哪一份拷贝，视图跟着键名一起记进 manifest，卸载
  收回的正是脚本写过的那一份。删除键不再接受以根键本身为目标，脚本没法写一个 `HKCU\Software`
  就带走整棵软件树。
- 脚本跑过的程序，写下的内容能收回来：`run_command_output` 把退出码、标准输出与标准错误一起交回，
  字节先按 UTF-8 解、解不开就按这台机器的 ANSI 代码页解，中文 Windows 上的 `ipconfig` 因此读成中文
  而不是替换字符；用户停掉任务时，连这个程序已经写下的内容一起结束。
- 项目脚本可以装上自己的服务（`service_install`、`service_exists`、`service_running`、
  `service_start`、`service_stop`、`service_set_start_type`、`service_delete`）。服务不是安装目录
  里的文件，而是机器自己的一条记录，所以卸载按 manifest 先停后删，而且排在删文件之前——服务的程序
  就在安装目录里。同名却跑着别的程序的服务会被拒绝，卸载不会把别人的服务带走。这些都要求管理员权限，
  没有权限时调用返回 `false` 并把 Windows 的原话写进日志；`service_install` 只装不启，
  什么时候让它跑由脚本自己决定。
- 每次安装或卸载都在磁盘上留下一份运行日志：默认落在临时目录的 `nano-installer` 目录里，
  文件名带着安装程序的名字、时刻和这次做的事；静默运行可以用 `--log` 指定写到哪个文件，
  无人值守部署因此能把日志收到一处。日志开头是这台机器——是否管理员权限、Windows 版本与内部版本号、
  位数、界面语言——接着是产品名与版本、装到哪个目录，然后是运行自己的每一步和脚本写下的每一行，
  不再只有向导内存里那最后 32 行。运行失败时这份文件留在原地，向导把它的完整路径写在错误下面，
  静默运行写进标准错误，用户或者运维把它交出去就够；它不在安装目录里，所以失败的全新安装
  撤掉自己创建的目录之后，日志还在。
- 翻页可以由项目脚本决定。项目里放了 `scripts/pages.rhai` 并定义 `next_page(from)` 之后，用户每点
  一次「下一步」，运行时就把当前页的 id 交给它，由它回答去哪一页：点名一页就照它走，工程声明在中间
  的那一页直接跳过；回答空串、工程没给这一页写 `id`、或者根本没有这个函数，都按工程声明的页序继续
  走。钩子只能看不能动——只注册 `system`、`ui`、`registry`、`file` 的查询与 `get_mode()`、`log_*`，
  装文件、写注册表、弹卡片都不在其中，另有一条自己的操作数上限：100 万次运算，安装脚本是 1 亿，因为
  这一次点击是在画窗口的那个线程上处理的。钩子报错或点名了不存在的页不会把人困住：原因画在安装程序
  自己的卡片上，向导接着走声明顺序里的下一页。`back` 走的是用户来时的路，被跳过的那一页不会因为按
  Back 而出现；页面 id 在同一个页面列表里必须唯一，两页共用一个 id 在构建时就被拒绝。
- 一次发布可以只把变了的文件发出去。构建时用 `--delta-from` 点名它替代的那一版的应用文件归档，
  构建器展开两份归档逐个比对，没变的文件不进安装包，只在包里留下一句话：这些文件应该已经在机器上，
  各自多大、摘要是什么。安装时先核对这句话，对不上就停下来让人改用完整安装包，核对通过才动手；
  留在原地的文件仍然算这次安装的，卸载时一并收走。产品没变的那些字节因此不用再下一次，
  一份只改了几 MB 的新版本也就不必再发一份完整的几百 MB。
- 卸载项补齐成 Windows 安装列表要的那一组字段：除产品名、版本、发布者、安装目录、卸载命令和图标，
  还写静默卸载命令（部署出来的卸载程序加 `--silent`，脚本和无人值守部署用的就是它）、容量（按安装
  目录占用的字节数折算成千字节，连卸载程序本身一起算，按 Windows 读的那种数字存下去），以及
  `NoModify`、`NoRepair` 两个标记——这个安装器没有单独的修改或修复步骤，两个标记让「程序和功能」
  不去摆出通往空处的按钮。容量一栏以前一直是空的。

- 安装包自带的内容逐条核对摘要。捆绑数据里的每个条目都记着构建时算出的 SHA-256，读的时候对一遍：
  应用文件是边读边算的，中途出错或摘要对不上时那份副本会被删掉，会拿它去解压的那一步因此无从跑起；
  被截断的下载、坏掉的一块盘、任何人动过的手脚，都会在解开之前停下来，按条目名报出记录值与实际摘要，
  让人去拿一份新的安装包，而不是把对不上号的字节装进机器。捆绑格式因此升到版本 2，运行时不接受
  版本 1 的包。

- 安装包和内嵌卸载程序写完后，构建器可以先交给工程自己的命令再收工，也就是 NSIS 的
  `!finalize` 与 `!uninstfinalize`。配置里写下 `finalize.uninstaller` 与 `finalize.installer`
  两条命令，卸载程序在还是独立文件、尚未嵌进安装包时被处理一遍，安装包在图标、版本资源、捆绑数据
  和页脚全部写完、文件关掉之后被处理一遍；命令里的 `%1` 换成那个文件的路径，写下的每一行都进构建
  日志，返回非零就中止构建，那份被拒的安装包也不会留在磁盘上——流水线的下一步不该捡到一份没人
  签过的成品。签名是它通常的用途，构建器自己不签名：证书、时间戳服务与密钥环仍留在流水线里。

- 用屏幕阅读器的用户能听见向导里的这一页。运行时把控件都画成像素，客户程序顺着子窗口找下去什么也
  找不到，所以窗口自己回答 Windows 唯一会问的那句「你在显示什么」：页面上的控件按布局顺序报出去，
  每个都带上它是什么（按钮、链接、复选框、单选按钮、下拉框、输入框）、叫什么（布局写下的文字；
  输入框取它上方的标签，下拉框取它收起时显示的那一行）、此刻是什么状态（有没有被选中、有没有拿到
  键盘、下拉框能展开）、在屏幕上的哪里（客户程序据此画出高亮框），以及按下它会做什么——客户程序
  请求执行默认动作时走的就是用户点一下的那条路，请求把键盘交给某个控件就是 Tab 走到它。清单变动、
  取值变动和翻页时窗口主动发出通知，用户每按一次 Tab 都会被念出来，不必等阅读器再问一遍。对话框
  打开时整棵树换成卡片上的两个答案，窗口的名字就是那句提问。

- 输入框破坏规矩时那句提示也会被念出来。页面上每一个 `value-source="field-error:<字段 id>" 的标签都是「哪条规矩没过」的说明，它只在破坏规矩时画出来；现在它同时被记成字段自己的描述（客户程序问这个字段「还有什么要说的」，拿到的就是这句），并在出现或换成另一条规矩时按活动区域播报——用户看不到按钮为什么是灰的，这一句是唯一的解释。提示消失不播报：值合格了，没有话要念。
- 正在装的那一步也会被念出来。安装跑起来之后页面上已经没有可以点的东西了，剩下的就是任务自己报的
  那句话和一根进度条，而这两样原先根本不在读屏能看到的清单里：现在它们作为「一行状态文字」和
  「一根进度条」被报出去（进度条的值是它画着的百分比），并且每变一次都由窗口主动播报——状态文字
  按活动区域播报（客户程序听见就念，不必先来问），进度条报成取值变化（每百分之一都念会吵得没法用）。
  播报按「变了才报」发：页面重画的次数远多于任务报进度的次数。工程脚本的 `set_status`、
  `set_status_key`、`set_progress` 与运行时内置的每一步走的是同一条路。

- 向导可以用键盘走完一整页。`Tab` 与 `Shift+Tab` 按布局声明控件的顺序走遍带动作的控件与能输入的
  输入框，走到两头就绕回来；键盘落在哪个控件上，就在那个控件自己的矩形上画一圈一像素的点状环，颜色
  取这个控件的 `focus-color`、再取页面的、最后是默认强调色。`Enter` 与空格做环底下那个控件会做的事，
  环圈住输入框时同时把光标交给它，可以直接打字；鼠标点中的控件也拿到环，键盘接着从刚点过的地方走。
  被禁用的按钮、只读字段、隐藏的元素、没有动作的标签和没有 `id` 的输入框都进不去这段路，菜单或
  对话框打开期间键盘归它们。

- 用户打开高对比时，布局声明的颜色让位给系统配色。运行时画出来的页面是一张图，Windows 不会往里面
  画自己的控件，所以颜色按它画的是什么交给系统：页面与弹层用 `COLOR_WINDOW`，卡片、控件自己的面、
  进度条轨道与滚动条滑块用 `COLOR_BTNFACE`，描边用 `COLOR_WINDOWFRAME`，页面上的字用
  `COLOR_WINDOWTEXT`、按钮上的字用 `COLOR_BTNTEXT`，焦点环与键盘所在的那一行菜单用
  `COLOR_HIGHLIGHT`、其上的字用 `COLOR_HIGHLIGHTTEXT`，滚动条轨道用 `COLOR_SCROLLBAR`。角色分开
  是必要的：Windows 自带的高对比主题里页面颜色与控件面色常常相同，而按钮上的字与页面上的字往往不同。
  工程画的图片保留自己的像素；展开的菜单补一条描边，不然它和页面同色、看不出从哪儿开始；用户开关
  开关或者换一套配色时，窗口重新排一遍布局再重画。

- 从 NSIS 搬过来这件事有了自己的文档与示例。`docs/{en,zh-CN}/MIGRATION_FROM_NSIS.md` 把 NSIS 的
  命令、指令与 `${...}` 变量逐条归成四类——原样对应一条配置或一个原语、要写一段脚本、只能人工处理、
  NSIS 自带而这里没有对应——并写明每条变成什么，两份语言是同一张表。
  `examples/nsis-migration/legacy.nsi` 是一份用遍这些构造的老脚本，
  `examples/nsis-migration/migrated/` 是照指南写出来的同一个产品：配置、七页布局、两种语言、安装与
  卸载脚本，一张图片素材都不用。

- 安装包可以再封一层 MSI：构建时多给一个 `--msi <文件>`，就把刚做完的安装包封成 Windows Installer
  的 `.msi`，域策略、Intune、SCCM 这些按 MSI 分发的环境可以直接推。MSI 里带的是这个安装包本身，
  装的时候用静默参数把它跑起来，卸的时候跑它部署的卸载程序；装在哪个目录由 MSI 决定（要管理员权限
  的工程装到 `%ProgramFiles%` 下，否则装到 `%LOCALAPPDATA%\Programs` 下），管理员也可以在命令行上
  另指一个目录，卸载时 MSI 会按它自己记下的位置去卸。新版本的 MSI 先收掉旧版本再装，所以升版本是
  升级而不是并存。工程没声明支持静默安装时，构建会拒绝出包并指出缺哪个设置。

### 改进

- 构建器不再接受自己不读的配置键。以前能解析却什么都不做的设置会让构建失败，并指出该改用哪个
  设置；`links` 表和构建器不认识的段落照旧留给工程自己用。
- 可视化构建器的参数页也能要 MSI 包了：勾上之后这次构建同时写出企业分发的 `.msi`，路径默认跟着
  输出 exe 走（同名 `.msi`），自己改过就不再跟着变；下面那行等价命令行会带上 `--msi`，构建结果里
  也报出包的大小。没勾的构建和以前一样，请求里既没有包、预览里也没有这个开关。
- 输入框里敲进去的每一个字符都会被念出来。以前只有「别的东西改了字段」（选目录对话框、脚本写入）才发一次
  取值变化通知，用户自己打字这条路上什么都没发——读屏于是在打字时是哑的，只在进到字段时读一次当时的值。
  现在每一次字符输入、删除、粘贴、剪切、撤销、重做都会发一次取值变化通知（客户程序据此重读字段），而
  只在文字里移动光标的按键一次都不发：取值的比较就写在发通知之前，因为方向键是打字时最常按的键，每按
  一次就重念一遍整个字段，比不念更难用。
- 走 `IDispatch` 晚绑定的客户程序也被服务了。以前它们只拿到 `E_NOTIMPL`：名字换不成编号、成员也调不动。
  现在 `GetIDsOfNames` 认得 MSAA 的那 18 个成员名（`accName`、`accRole`、`accState`、`accLocation` 这些），
  `Invoke` 把它们逐个接到 `IAccessible` 同一个实现上——晚绑定是「怎么调这个接口」，不是第二个接口，
  所以两条路给出的答案必须一致（用例就是这么比的）。老实的部分也照旧老实：MSAA 没有的名字返回
  `DISP_E_UNKNOWNNAME`，这个对象本身不服务的成员（`accSelection`、`accHelpTopic`）返回它们各自的
  拒绝，不编一个空答案糊弄过去；`accParent`/`accChild` 交回的对象在 VARIANT 里是 unknown 而不是
  dispatch 指针——这一处与接口签名不同是有意的，从这一侧没有安全办法造出 dispatch 类型的 VARIANT，
  而客户程序要调用它本来就要 QI 一次 `IDispatch`。
- 生产状态那份文档（`docs/{en,zh-CN}/PRODUCTION_STATUS.md`）的头一句不再是笼统的「当前实现尚不能用于
  生产发布」，而是写清真正缺的是什么：Windows 7 SP1 一次都没有被观察过，其余每一条都在 Windows 11 与
  CI 上验证过，并指向「阻塞发布的问题」那一节——读这份文档的人要能一眼看出「可以依赖什么、还差什么」。
- 发布带上摘要清单：5 个可执行文件各一行 `SHA256SUMS.txt`（`sha256sum -c` 认的那种格式），随其他
  文件一起上传。下载是安装里唯一事后没人能检查的一步，而安装包自己拉依赖时本来就要求摘要对得上——
  它自己发布的文件现在也给了同一条规矩。

### 修复

- 空输入框不再把向导画崩。有读屏客户程序连着时，把输入框填好再清空、然后再问一次页面，向导进程会以
  `0xc000041d`（回调里逃出来的异常）结束。Windows 的事件日志把故障点写在 `user32.dll` 里 `DrawTextW`
  的范围中（偏移 `0x24a82`，异常 `0xc0000005`）；按「每次画一段文字就记一行」追下去，最后一行正是
  **一个字符都没有** 的那一段——空输入框画出来的那段。空 `Vec<u16>` 拿到的指针是悬垂指针，
  `DrawTextW` 在排版路上会去读它。现在没有字符的片段直接跳过。这条路径本来就在每个输入框一开始、
  以及用户清空之后的每一帧上跑，只是要有客户程序连着才稳定复现。
- 同一天再发一版的 MSI 装得上了。以前同一天的第二版与第一版共用产品码，Windows Installer 会以 1638
  「已安装这个产品的另一个版本」直接拒绝它，`/i` 连装都装不进去；现在产品码按 `project.version`
  **写下的样子**推导（`2026.9.17` 与 `2026.9.17-r2` 是两个），升级表的上限改成含等号（`513`：含等号
  是 512，而 2 是只检测——找到旧产品却什么都不收），于是第二版先把第一版收掉再装上，机器上始终只有
  一份产品，卸载也还是普通的一次卸载。
- 签过名的安装包能装了。签名把证书表追加在捆绑数据之后，而运行时原先直接读文件的最后十几个字节，
  于是对签过名的安装包报「找不到捆绑数据」；现在它从文件尾部向前搜索那个标记。
- 用 `inset-right` 或 `inset-bottom` 贴边的元素现在贴到了那一边，之前会退回普通的流式位置。
- 绝对定位的复选框不再失灵：它之前既不画勾选状态的图，也不接收点击，示例工程卸载页上的
  「保留用户数据」因此是死的。
- 空的输入框可以点进去。没有文字的字段之前不留光标，也不登记点击区域，页面要用户先填一个目录
  再开始安装时，用户点不进去。

### 已知限制

- 安装包尚未签名，Windows SmartScreen 仍会提示「未知发布者」。
- MSI 的版本号只有 `主.次.构建` 三段（Windows Installer 自己只比较这三段），`project.version` 里的
  修饰后缀与第四段在这里被丢掉，三段都必须能读成数字。同一天再发一版（`-r2`）因此与上一版的 MSI
  版本号相同：这两版是两个产品（产品码按写下的版本号推导），升级表把「等于当前版本」也算作要收走的
  旧产品，所以第二版会把第一版替换掉——但要让机器认得出版本号变了，仍然得让三段数字真的变。
- 装到 `%ProgramFiles%` 需要管理员权限：静默安装（`/qn`）在没有管理员权限的会话里会被 Windows 拒绝，
  这是 Windows Installer 的规则，不是安装包的问题。
- `msiexec /a`（管理安装）只把 MSI 里的安装包解出来，不装产品；这个 MSI 是分发安装包的载体。
- MSI 和安装包一样没有签名，Windows SmartScreen 仍会提示「未知发布者」。
- 尚未在真实 Windows 7 SP1 虚拟机上完成端到端实机测试。
- 脚本发出的提示与提问在没有对话框布局、静默运行或窗口还没建立时，仍旧是系统对话框。
- 更新包只覆盖应用文件里的文件，layouts、assets、locales、scripts 始终随安装包一起走；改了页面的
  那一版仍然要发完整安装包。内容切成组件的工程也没有一个归档可以拿来比对，构建更新包时会被拒绝。
- 安装包不带自动更新器，和 NSIS 一样：什么时候去问新版本、要不要静默装上，由产品自己决定。框架给的
  是做出更新包和跑起新安装包的原语——`download_file_with_hash` 取回新安装包并核对摘要，
  `run_command` 把它静默跑起来——所以配置里没有「检查更新」这个开关。

<!-- release-notes:end -->

### 技术细节

- MSI 不手写复合文档，而是让 Windows Installer 自己的数据库引擎来写：`MsiOpenDatabase` 建库，包自己
  用 `CREATE TABLE` 声明用到的那些表（创建模式建出来的库是空的，标准表并不在里面，`RegisterProduct`
  这类标准动作会因为没有 `Media` 表而按 2228 失败），行用 `INSERT` 加参数记录写入，安装包本体作为
  `Binary` 流用 `MsiViewModify` 放进表里，摘要信息走 `MsiGetSummaryInformation` 那组 API。安装与
  卸载都是排进脚本的延迟动作（类型 2 与 50，各加 `+1024`；要管理员权限时再加 `+2048` 走不模拟用户
  的系统上下文）。延迟动作拿不到任意属性，所以卸载程序的位置由一个立即动作（类型 51）从 MSI 自己
  写下的 `InstallLocation` 值格式化出来，而那个值是安装时用 `[INSTALLDIR]` 格式化写进去的——
  `INSTALLDIR` 在卸载时会回到包内默认值，只有记下来的位置才是产品真正所在。升级用同一张 `Upgrade`
  表：`Remove` 列必须留空（写成空字符串会什么都不删），上限取当前版本且含等号（512 是含等号，2 是只
  检测：找到旧产品却什么都不收），下限留空以覆盖所有更早的版本；同一天再发一版时三段数字没变，那一版
  靠产品码与这条含等号的边界把上一版收走；`RemoveExistingProducts`
  排在 `InstallInitialize` 之前，否则旧版本的卸载会把刚装上的新产品一起带走。产品自己那条卸载条目里
  的 `InstallLocation` 因此不再带 `\.`：MSI 传目录时写的是 `"[INSTALLDIR]."`（目录属性格式化出来以
  反斜杠结尾，而反斜杠加引号在命令行解析里是转义引号），运行时现在把路径按组件重读一遍去掉它。

- 组件：配置新增 `components.items` 段（`id`、`payload`、`default`、`required` 四个键），
  `config::audit_components` 逐个条目校验，构建期报出缺 id 或应用文件、重复的 id 或归档、指向
  `resources.payload_file` 的归档，以及 `required: true` 配 `default: false` 这种没有意义的组合。
  `install::selected_components` 按「写 required 的一律装、页面有同名复选框就听页面的、否则听
  default」算出这次装哪些；`extract_payload` 改为逐个归档先各自解到独立目录、比对之后才合并进暂存
  目录，重叠当场报错而不是互相覆盖；组件归档与基础应用文件的格式一致性在 `inspect_project` 里校验。
  `ScriptEnvironment` 带上这次的选择，`api_ui::is_component_selected`/`selected_components` 读它，
  卸载侧一律为空数组。
- 对话框：`DialogKind` 新增 `Question`，`script_dialog()` 按 `ui.dialog_layout` 打开与
  `close_confirm` 同一份卡片，`ask_yes_no` 在工作线程上等点击，窗口照常重绘与接收点击，答案经
  `WindowAction::DialogOk`/`DialogCancel` 回到脚本；两个按钮的文字取 locale 的 `yes` 与 `no` 键，
  `visible-with="dismiss"` 现在也覆盖脚本的提问。没有布局、静默运行或窗口未建立时退回
  `MessageBoxW`。
- 字段校验：`TextInput` 的 `required`、`min-length`、`max-length` 与 `pattern` 各带一条消息键
  （`required-message` 等），值最先破坏的那条规矩决定 `value-source="field-error:<字段 id>"` 的
  `Label` 画出哪句文案；`enabled-when` 除复选框与面板外还认 `<字段 id>:valid` 与 `:invalid`。
  空字段原先在取文字的提前返回处被丢掉，`push_text_input` 现在在绝对与流式两条路径上都登记命中
  区域。
- 页面取值：`InstallSelection` 除复选框外还带上 `texts` 与 `choices` 两份快照，由 `start_install()` 从
  `InteractionState` 拷出，`api_ui::get_text_value`/`get_choice_value` 按同一份映射取值，缺失的 id 是
  空串；静默运行交出的是一份空选择，所以没有页面时读到的就是空串。
- 选择：当前取值存在 `InteractionState.choices` 里，键是下拉框自己的 `id` 或单选组的名字；
  `ToggleLanguageMenu` 改名 `ToggleSelectMenu`，展开的菜单按打开它的控件记录，键盘只走当前打开的
  那个菜单。
- 滚动：`ScrollView` 记 id、视口、偏移与上限，偏移存在 `InteractionState` 下同名的键上，重绘与
  翻回本页都留在原处；`scrollbar_track`/`scrollbar_thumb`/`scrollbar_pages` 画 8 像素轨道与不小于
  24 像素的滑块，`SCROLL_STEP = 48` 随 DPI 缩放；`WindowAction::ScrollPage` 承接轨道点击；图层、
  文字、命中区域、悬停区域与输入框按视口统一裁剪；声明 `flex-wrap` 或没写 `id` 的容器不滚动。
- 取消：`Cancellation` 句柄每个任务一个，`request_cancel()` 置位、`check_cancelled()` 在检查点读取；
  `Cancelled` 是独立的错误类型，向导因此报 `Operation cancelled` 而不是失败；等解压子进程的那一步
  改成轮询，收到请求就结束子进程，那一步本来没有东西要撤销；脚本侧的 `api_ui::is_cancelled` 读同
  一个句柄。
- 工具目录：`resources.tools_dir` 参与构建，捆绑索引新增按路径顺序整目录回读；`get_tools_dir()`
  解包到本次运行的临时目录并缓存路径，没带工具时返回空串并写一条「工程没有打包工具目录」告警。
- 环境与文件类型：`api_system::set_env`/`remove_env` 写 `HKCU\Environment` 并通知外壳；从资源管理器
  启动的进程读到的是它启动时缓存的那份环境块，所以新值要等下一个新进程才看得见，脚本自己的进程
  也一样。`api_association::register_file_association` 与
  `unregister_file_association` 按 Windows 读取文件类型的四处写注册表，写入前拒绝带路径分隔符的
  扩展名与程序 ID。清单把环境变量记成「值」这一片共享叶子，所以卸载删的是这个变量，不是 `PATH`。
- 页面导航：`WindowAction::NextPage`/`PreviousPage` 由 `action="next"`/`"back"` 解析，走到列表两端
  停下；`config.rs` 的 `PAGE_ROLES` 只接受 `progress` 与 `finish`，两个页面抢同一个角色在构建期
  报错。
- 配置审计：构建前按 `config.rs` 的键表核对 `installer_config.json`，一次报出所有不被读取的键并
  给出替代设置，`links` 表与构建器不认识的段落除外。顺带把「目标盘空间不足」从一个没有用例看守的
  隐性检查提成独立函数，并补上它一直没有的用例。
- 签名：运行时不再读文件最后 16 字节，而是在尾部向前搜索捆绑数据的尾标记；
  `a_setup_with_a_signature_appended_still_installs` 钉住这条行为。签名仍由发布方执行
  （`scripts/sign.ps1` 用 `NANO_INSTALLER_CERT_THUMBPRINT` 指定的证书签并校验），构建不调用它。
- 测试与报告：`run_tests.ps1` 与 `run_e2e_setup.ps1` 把每条命令的输出交给操作系统打开的文件再读回，
  不再用 PowerShell 管道：管道会在构建留下的孙进程上等待，本机实测同一子进程 8668 毫秒对 464
  毫秒。报告由 `report_data.ps1`、`report_html.ps1` 与 `report_text.json` 生成，语言用 `-Language`
  选（默认 `zh-CN`），用例说明取自 `docs/<语言>/TEST_CASES.md`，行为与用例的对应取自
  `docs/<语言>/TEST_COVERAGE.md`，`audit_case_descriptions.ps1` 在构建期检查每条用例都有说明。
- 指针：唯一需要真实鼠标指针的两条用例（悬停与按下换上的状态位图、窗口回哪种标准光标）现在互斥。
  它们各自把自己的窗口提到最前，再读回光标形状与像素；同时跑就会读到对方窗口的答案，
  谁先谁后因此由一把锁决定，而不是由套件的调度碰巧决定。
- 窗口级覆盖：`e2e_setup.rs` 新增四条真窗口用例，分别读回悬停与按下换上的状态位图、窗口在按钮、
  输入框和页面空白处回的标准光标、语言菜单的上下键与 Enter/Escape，以及 `pick_directory` 按钮开出
  的选目录对话框；它们把窗口提到最前、真的移动指针，读完一帧再比像素。运行时的组字点与候选点抽成
  `composition_points()`，由核心用例 `an_input_method_anchors_at_the_caret_the_page_drew` 钉住。
- 快照：`capture_setup_snapshots.ps1` 按 `wizard.pages` 与 `wizard.uninstall_pages` 逐页构建并拍照，
  对照布局检查客户区、切角、绝对坐标下的图片与标签、整页颜色数以及各页互不相同；
  `review_setup_snapshots.ps1` 把字形的判断交给本机运行的视觉模型。拍照需要桌面会话，因此不进 CI。
- 文档：新增 `docs/{en,zh-CN}/TEST_COVERAGE.md` 与 `docs/zh-CN/TEST_CASES.md`（报告在中文页面读这张
  表里的说明，英文页面读用例自己的文档注释），`SCRIPT_API.md`、
  `XML_LAYOUT_GUIDE.md`、`CONFIG_REFERENCE.md`、`ARCHITECTURE.md`、`TEST_PLAN.md`、
  `BUILD_AND_RELEASE.md` 与 `PRODUCTION_STATUS.md` 同步本次能力；中文页面按中文技术写作重写，去掉
  「由…」被动和「产物/自身/该/其」这类译文腔，落地页的 logo 与语言切换改成在站点根目录下也成立
  的路径。

- 依赖与获取：配置新增 `dependencies.items`，`config::audit_dependencies` 在构建期校验 id 非空且唯一、
  应用文件与下载二选一、应用文件必须是 `.exe`、`detect` 必填且文件与注册表二选一、`equals` 与 `at_least` 需
  要值名且互斥、下载必须是 http(s) 且带 64 位十六进制 `sha256`。`dependency::install_missing` 排在脚
  本分派之后、解压应用文件之前（占进度 6% 到 14%，状态键 `status.dependencies`），缺哪条装哪条，必
  需的失败就中止这次安装；`dependency::detect` 按文件或注册表值回答「有没有」；`dependency::install`
  用 `CREATE_NO_WINDOW` 起安装程序并轮询等待、可取消，退出码 0、1638（已装更新版本）、3010 与 1641（
  要重启）算成功，其余报出依赖名与退出码。`net::download` 走 WinHTTP（默认代理、跟随重定向、https 打
  开 TLS 1.1/1.2、逐块检查取消），哈希用 CryptoAPI 算（`advapi32`，不是 Windows 8 才有的
  `bcryptprimitives`）；长度与 `Content-Length` 不符或哈希不符都会把目标文件删掉。脚本侧新增
  `dependency_installed`、`install_dependency`、`download_file`、`download_file_with_hash` 与
  `sha256_of_file`：前两个读同一份声明，卸载模式下 `install_dependency` 一律返回 false。构建时依赖的
  应用文件一并收进捆绑数据，`inspect_project` 校验这些文件确实存在。
- 注册表：核心库新增 `RegistryView`（`Native`、`Wow6432`、`Wow64`，分别对应不带标志、
  `KEY_WOW64_32KEY` 与 `KEY_WOW64_64KEY`）与 `RegistryKey { root, path, view }`，读、写、删都经过它；
  视图写在键名里，由 `parse_registry_key` 解析（`HKLM32`/`HKCU64`，`HKEY_LOCAL_MACHINE32` 这样的长名
  也认）。`registry_path` 因为要把根键与子键分开交给独立进程的卸载器，遇到带视图的键直接报错，
  卸载注册键与自启动项因此只能落在原生视图。删除键改成先按视图打开父键、再
  `RegDeleteTreeW(parent, leaf)`，单段路径（如 `HKCU\Software`）因此被拒绝，而不是删掉整棵软件树。
  `api_registry` 的十七个原语共用一条写入路径，写成功才把键与值记进 manifest。
- 命令输出：`shell::run_captured` 用 `CREATE_NO_WINDOW` 起子进程，两个输出管道各由一个线程读到底，
  主线程每 50 毫秒查一次取消并与 `try_wait` 一起等；收到取消就结束子进程、退出码记 `-1`。读回来的
  字节先按 UTF-8 解，解不开按这台机器的 ANSI 代码页解（`MultiByteToWideChar(CP_ACP)`，为此在核心库
  开了 `Win32_Globalization`）。`run_detached`、`run_command` 与 `run_command_output` 都走这条路径，
  `run_command_output` 返回 `#{code, stdout, stderr}`，起不来时 `code` 为 `-1`、`stderr` 里放着原因。
- 依赖检测：`dependency::detect` 改用 `parse_registry_key`，`dependencies.items[].detect.registry.key`
  因此可以带视图后缀，按位宽分开装的运行库可以用同一条规则来问。
- 服务：新增 `crates/nano-installer-core/src/service.rs`，`service::install` 用 `CreateServiceW` 装、
  `DeleteService` 删（先 `ControlService(SERVICE_CONTROL_STOP)` 再删，状态最多等 10 秒）、
  `QueryServiceStatus` 读状态、`ChangeServiceConfigW` 与 `ChangeServiceConfig2W` 改启动方式与延迟
  自启；命令行由 `command_line` 拼出，程序路径始终加引号。同名服务已经存在时先读回它的
  `lpBinaryPathName`，与这次要写的命令行逐字比较：一样就当自己（升级重放这一步），不一样则拒绝，
  并把两条命令行都写进错误。`script/api_service.rs` 把七个原语接到这套实现上：装成功后
  `ScriptState.services` 记名，`service_delete` 成功后划掉。manifest 新增 `services` 数组，
  `install::remove_recorded_artifacts` 从 `remove_recorded_services` 起手，排在删快捷方式与注册表
  之前。装、改、停、删都要求管理员权限，`is_elevated` 的实现挪到 `shell.rs` 由两个模块共用。顺带让两份
  测试报告写明本次是否管理员权限运行（`Test-Elevated`），因为从这一版起有几条用例的答案取决于它。

- 运行日志：新增 `crates/nano-installer-core/src/install_log.rs`，`begin` 打开文件并写下这台机器的
  事实（管理员权限与否取 `shell::is_elevated`，Windows 版本从注册表的
  `SOFTWARE\Microsoft\Windows NT\CurrentVersion` 读——`GetVersionExW` 对我们这种没声明
  `supportedOS` 的清单会答 6.2，位数取 `GetNativeSystemInfo` 与 `size_of::<usize>()`，界面语言取
  `GetUserDefaultLocaleName`），`describe` 补上产品与目录，`note` 逐行写入磁盘（每行 `flush`，写到 1 MiB
  停笔并注明截断），`end` 写下结局并把「日志在哪」那一行交回调用方。日志开关走
  `parse_silent_arguments`——它现在返回 `SilentOptions { directory, log }`，`--log` 与 `--dir`
  一样可以给一次，也可以不给；卸载侧只认 `--log`。`script::log` 除内存里的 32 行尾巴之外再写一份
  到文件，`install_setup` 与 `uninstall` 各写一条产品事实、并在每一步留一行。写日志失败一律不影响
  安装（`begin_log` 只把原因写进标准错误），因为写不了日志的机器照样得装上产品。向导的失败提示
  由 `result_notice` 拼出，错误下面跟着日志文件的完整路径。

构建代理上那个卡死的步骤查清了，原先的判断只对了一半：作业对象确在收拾脚本留下的进程，但步骤的
每个子孙进程同时继承着步骤自己的输出，runner 又要等输出关闭才算这一步结束，于是任何一个活过命令
的进程——链接器的遥测助手、用例没关掉的窗口——都能把步骤按在那里，而且不受任何期限约束。
为了分清卡住的是套件还是包着它的脚本，另起了一个一次性分支，把套件拆成三步、每步带自己的期限、
输出落到文件后上传：CI 上套件本身是绿的（服务用例 6 条 0.01 秒、核心库单线程 5.76 秒、整个工作区
210 通过、42 跳过、5 与 29 全过、0 失败）。真正的修法是断掉继承：`run_tests.ps1` 与
`run_e2e_setup.ps1` 用 `UseShellExecute` 给命令一个自带控制台的进程，`Build Win7+ toolchain`
与发布流水线的构建步骤同样处理。期限分支另加一段进程快照，超时时把还活着的进程连同父进程与
命令行写进日志——下次再卡，不必再从外面猜。

- 更新包：`crates/nano-installer-core/src/delta.rs` 是全部实现。`build_update` 不自己读归档，而是
  用 `find_native_stub` 找到对应的运行时，`--extract <archive> <dir>` 展开上一版与这一版两份归档——
  比对走的就是安装时要解包的那条路径——再按「同尺寸 + 同 SHA-256」把新版本的文件切成 `keep` 与
  `changed`。变了的文件由构建器自己写成 ZIP（core 新增 `zip` 依赖），以工程声明的应用文件名字嵌进
  bundle，所以 `summary.payload_format` 与 `payload_size` 会改成这份归档的形状，setup 也就自动选上
  zlib 运行时；留一句话写在 bundle 的 `update/plan.json` 里（`{from, version, keep:[{path,size,sha256}]}`）。
  组件工程直接 `bail!`，因为没有一个归档可以拿来比对。运行时侧 `install.rs` 先 `UpdatePlan::read`
  读这份计划：`requires_installed_product` 要求目标目录里有 `MANIFEST_NAME`，`verify` 在写任何文件
  之前逐个核对 keep 文件的存在、尺寸与摘要，不符就报错并让人改用完整安装包。文件清单是
  `deployed ∪ kept`，manifest 因此仍然写全，卸载照旧收干净；陈旧文件的判断仍按上一版的 manifest。
  部署这一侧，`PayloadFiles { deployed, kept, update }` 让 `deploy_files` 只铺 `deployed`，并且在
  `update` 为真时对「目标文件已经和应用文件一模一样」的复制直接跳过（`same_contents` 分块比较，
  一次 64 KiB，不把文件读进内存）。脚本流程走的是同一个 `extract_payload`，`record_kept` 把留在
  原地的文件记进上下文，`finish_install` 把它们并进 manifest。日志里留一行
  `update package: N file(s) verified in place, M deployed`，静默运行加 `--log` 就能确认。
- 卸载项字段：`crates/nano-installer-core/src/install.rs` 的字段表改成 `UninstallField { Text, Dword }`，
  写入循环按类型分别用 `REG_SZ` 与 `REG_DWORD`（`value.to_le_bytes()`）。`EstimatedSize` 由
  `installed_size_kib` 算：把 manifest 记下的每个文件与卸载程序本身的大小加起来除以 1024 向下取整，
  结果不小于 1（0 在 Windows 那里读作「大小未知」），并夹在 `u32::MAX` 以内，因为这个字段本身是
  DWORD。`QuietUninstallString` 用运行时的 `SILENT_FLAG` 拼出来，静默参数因此只有一处定义。
  `register_uninstaller` 与 `rewrite_uninstall_registration` 都多收一个 `files: &[PathBuf]`：
  安装路径传的是 `PayloadFiles::all()`，脚本路径传的是 `finish_install` 记下的那份清单。

- 页面钩子：新增 `crates/nano-installer-core/src/script/page.rs`——`PAGE_HOOK` 是 `next_page`，
  `next_page(request)` 先编译脚本、查 `ast.iter_functions()` 里有没有这个函数，再 `call_fn` 并把
  返回值当文本读，返回布尔或数字之类当场报错而不是被当成某一页的名字；`MAX_PAGE_OPERATIONS` 是 100 万次
  运算，比安装脚本那 1 亿次低两个数量级——这一次点击是在画窗口的那个线程上处理的——钩子因此冻不住窗口。
  `script::context::ScriptContext::for_page` 是它专用的上下文：
  journal 惰性、bundle 为空、只注册 `api_system`、`api_ui`、`api_registry`、`api_file` 各自新拆出的
  `register_queries`，写机器与动窗口的原语一概不在其中。运行时侧 `lib.rs` 把 bundle 里的
  `scripts/pages.rhai` 读进 `RuntimeState.page_hook`，`navigate_forward` 每次点击问一次、
  `navigate_back` 走 `InteractionState.page_history`（`show_page` 清空它，任务开始、失败返回与结束
  都会重设），`forward_page` 把「钩子挑的页不在列表里」「就是当前页」「钩子失败」三种情况统一退回
  声明的下一页并写出原因，声明的顺序走到尽头仍是 `MoveTrouble::End`。`initial_interaction` 现在为
  每一页的控件填入默认值，钩子与 `get_checkbox_value` 读到的因此是真实的页面默认值；
  `config::audit_pages` 新增同一列表内页面 id 唯一。

- 捆绑条目摘要：`BUNDLE_VERSION` 升到 2，条目布局变成
  `name_len(u16) | name | size(u64) | sha256(32B) | data`，写入端与读取端都在
  `crates/nano-installer-core/src/lib.rs`。`BundleEntry` 多一个 `digest`；`parse_bundle_index`
  与测试用的 `parse_bundle` 各读满 32 字节；`check_entry_digest` 用一个函数说清「哪一条、记录的是
  什么、实际是什么」。`read_file` 读回来后核对；`copy_file_to` 改为走新的 `stream_file_to`：
  1 MiB 分块复制时把同一批字节喂给 `net::Sha256`，摘要对不上或中途读写出错都删掉目标文件，只剩
  一份不完整的副本比没有更糟。摘要算法复用下载校验用的那份 CryptoAPI 实现——`Sha256` 改成
  `pub(super)`、`finish()` 返回 `[u8; 32]`，新增 `sha256_bytes` 与 `hex_digest`，`sha256_file`
  与 `download` 只是把结果格式化成十六进制。`scripts/audit_embedded_uninstaller.ps1` 同步读到
  版本 2，并在取出内嵌卸载程序后用 `Get-FileHash` 核对它的摘要。

- 捆绑条目摘要那两条用例这一次都跑通：一条在单元层面把应用文件翻掉一个字节，`read_file` 与
  `copy_file_to` 都按条目名报出 `is damaged`，没被动过的条目照旧读得到，流式复制失败之后磁盘上
  一个文件都没留下；一条在真机器上把构建好的安装包的应用文件翻掉一个字节再静默安装，这次安装失败、
  输出点出 `payload/app.archive` 与摘要不符，目标目录连建都没有建出来。
- `cargo test --locked --workspace`：共 320 条用例，319 通过、0 失败、1 忽略，退出码 0（核心库 233
  含 1 忽略、安装包级 51、工程检查 5、可视化构建器 29、解压运行时 2）。报告在
  `target/test-report.txt` 与 `target/test-report.html`。
- 安装包级的 51 条全部跑通（`run_e2e_setup.ps1 -RequireDesktop`，把跳过当失败），光标那两条也在内：
  这是它们第一次在本机整批转绿，前几次失败是工作站锁屏所致，与改动无关。报告在
  `target/e2e-report.txt` 与 `target/e2e-report.html`。
- 审计脚本自己那一段也验过：用构建器给一个小工程做出真实安装包，
  `audit_embedded_uninstaller.ps1` 按版本 2 的索引取出内嵌卸载程序、核对摘要通过；把其中一个字节
  改掉之后，它按名字报出 `Embedded uninstaller is damaged`。

- 两个钩子的位置就是它们唯一说得通的地方：卸载程序在 `build_uninstaller_executable` 写完自己的 UI
  捆绑数据与页脚、关掉文件之后、读回字节之前调用（它此后只作为安装包里的一个条目存在），安装包在
  `build_project_with_progress` 页脚写完之后调用。命令写进临时目录下的 `finalize.cmd` 再交给
  `cmd.exe /d /c`：一条同时引用两个带空格的路径的命令行会被 cmd 重新解析，脚本文件没有这个问题。
  标准输出与标准错误逐行进构建日志，命令失败时错误里点名是哪个设置、退出码是多少，并删掉刚写出来
  的安装包（`output_size` 因此改成在钩子之后读文件长度，报出的大小是签完名之后的大小）。设置写成
  空串会被配置审计拒绝：写了不存在的命令，工程会以为自己签过名。运行时的页脚搜索窗口早就为签名
  而设（文件尾部 1 MiB），`scripts/audit_embedded_uninstaller.ps1` 改成同一套读法——它此前假设页脚
  就是文件的最后 16 个字节。

- 成品上的那两个钩子这一次跑通了：一条安装包级用例让工程自己的命令往被处理过的文件末尾留一个标记，
  看它是否真的落在成品上——卸载程序的标记在嵌入之前就已经写进那个条目里，安装包的标记落在页脚之后
  也就是签名会长出来的地方；两条命令各跑一次、先卸载程序后安装包，各自拿到自己的文件，被处理过的
  安装包照常安装并注册。另一条用例的命令以 7 退出，构建因此停下、错误里点出 `finalize.installer`
  与 `exit code 7`、命令自己写下的那行进了日志、那份安装包没有留在磁盘上。
- `cargo test --locked --workspace`：共 323 条用例，322 通过、0 失败、1 忽略，退出码 0（核心库 234
  含 1 忽略、安装包级 53、工程检查 5、可视化构建器 29、解压运行时 2）。报告在
  `target/test-report.txt` 与 `target/test-report.html`。
- 安装包级的 53 条全部跑通（`run_e2e_setup.ps1 -RequireDesktop`，把跳过当失败），光标那两条也在内：
  报告在 `target/e2e-report.txt` 与 `target/e2e-report.html`。
- 签名走真实钩子的那条路从头到尾跑了一遍：探针工程把两条 `finalize` 都指向 `scripts/sign.ps1`，
  用本机签发的代码签名证书构建。安装包与从安装包里按尾部搜索取出的内嵌卸载程序都通过
  `signtool verify /pa`（含 DigiCert 时间戳）；`audit_embedded_uninstaller.ps1` 在签过名的安装包上
  找得到页脚、取得出卸载程序、核对得过它的摘要与版本资源，Win7 导入审计与清单审计也在那枚卸载
  程序上通过；签过名的安装包静默装上了产品、写下了卸载项，再静默卸载干净。桩按发布的方式构建
  （`nightly-2025-11-08` + `x86_64-win7-windows-msvc` + `-Z build-std=std,panic_abort`，即在
  `target/x86_64-win7-windows-msvc/release`），否则审计那一步会报一个与签名无关的导入。
- 探针自己踩到一个坑，值得记下来：安装包与卸载程序都是 `WINDOWS_GUI` 镜像，PowerShell 对这类程序的
  直接调用会立刻返回，`& $setup --silent` 因此在安装还在进行时就认为「什么都没装」。套件里的用例走的是
  `Command::status`，它等进程结束，探针改成 `Start-Process -Wait` 之后与用例的答案一致。

- 构建成本现在自己量得出来：`scripts/measure_build.ps1 -PayloadMiB 8,128,512,1024` 造出应用文件为指定
  大小的工程（ZIP 里一个 stored 条目，零字节文件由 `fsutil file createnew` 造，所以造多大都不费时间），
  逐档构建并记下耗时与峰值工作集——工作集每 20 ms 采样一次，因为 `PeakWorkingSet64` 在进程结束后读不到
  ——写完 `target/build-cost.txt` 再把中间文件与每档的安装包删掉。归档没长到该有的大小就报错退出，所以
  这个脚本不会自己悄悄写一个越来越大的文件。本机实测：应用文件从 8 MiB 到 1024 MiB，安装包 11.9 MiB
  到 1028.1 MiB，耗时 1.5 s 到 4.7 s，四档的峰值工作集都是 2.5 MiB。内存不跟着应用文件走，正是分块
  复制（1 MiB 一块，同一块边写进安装包边喂给捆绑数据记下的 SHA-256）换来的；这一节写在
  `docs/{zh-CN,en}/BUILD_AND_RELEASE.md` 的「构建时间与内存 / Build time and memory」。

- 键盘走的那串控件就是排版自己记下来的：每个带 `WindowAction` 的控件与每个可编辑输入框，在排版走过
  文档树时按顺序连同矩形记成一个 `FocusRegion`，所以用户走的顺序就是页面显示的顺序，没有第二张要与
  布局保持同步的表。环是画在控件自己矩形上的 1 像素点状层，排在页面内容之后，颜色取控件的
  `focus-color`、再取页面的、最后是向导的强调色。往回走在运行时是向 Windows 问 Shift，窗口用例投递
  的按键消息带不上修饰键，所以 Shift+Tab 只有单元用例（`docs/{en,zh-CN}/TEST_PLAN.md` 写着这一条）。

- 正在跑的任务报出来的话和进度条也是「被描述的东西」，但它们不是控件：排版遇到 `ProgressBar` 和
  绑定 `value-source="status"` 的文字时，除了画出来再记一条 `LiveRegion`（种类、文字或百分比、
  矩形），它们排在可键盘到达的控件之后——进度页通常一个控件都没有，客户程序要念的就是这两样。
  广播走 `update_runtime` 之后的 `WM_APP_REFRESH`，也就是窗口线程重画的那一处：`RuntimeState` 里
  留着上一帧报过的值，只有变了才发事件，因为页面重画的次数远多于任务报进度的次数。状态文字发
  `EVENT_OBJECT_NAMECHANGE`（它说的就是它的名字）加 `EVENT_OBJECT_LIVEREGIONCHANGED`（让客户程序
  不必先问就念出来），进度条只发 `EVENT_OBJECT_VALUECHANGE`。第一帧只记录不播报：那是阅读器打开
  窗口时自己会读到的内容，否则同一句话会被念两遍。状态文字与进度条在 `accState` 里不带
  `STATE_SYSTEM_FOCUSABLE`，客户程序因此不会以为它们能到达。

- 屏幕阅读器接的是 MSAA，也就是 Windows 从 Windows 95 起就一直在问的那套接口。窗口收到
  `WM_GETOBJECT`（只认 `OBJID_CLIENT`，窗框与标题栏仍交给系统）时，用 `LresultFromObject` 交出一个
  `IAccessible`；跨进程的封送由它和 COM 一起做，客户程序在自己进程里问，回答的是向导进程里的状态。
  新模块 `crates/nano-installer-core/src/accessibility.rs` 用 `#[implement(IAccessible)]` 实现这个接口，
  另加 `implement` 特性与 `windows-core` 依赖（宏写的是 `::windows_core` 路径）。对象每次被问都从
  `RuntimeState` 现算一份清单，不缓存：`FocusRegion` 因此多了 `kind`（布局标签决定角色）与 `name`
  （布局写下的文字，按语言表解好）；输入框的名字取它上方同栏最近的一行文字（布局没有标签属性，
  就近取是唯一的办法，太远的行按字段高度的三倍划断），下拉框的名字与取值取它矩形里画着的那行字。
  子项编号从 1 起、顺序与 Tab 相同——`FocusRegion` 本来就是排版走过文档树的顺序。位置按
  `ClientToScreen` 换成屏幕坐标，因为客户程序拿它画高亮框。事件用 `NotifyWinEvent` 发：`set_focused_control`
  发 `EVENT_OBJECT_FOCUS`，复选框/单选组/下拉框改动发 `EVENT_OBJECT_STATECHANGE`，字段被程序改写发
  `EVENT_OBJECT_VALUECHANGE`，翻页与开关卡片发 `EVENT_OBJECT_REORDER` 再补一次焦点。窗口线程在建立窗口
  之前 `CoInitializeEx(COINIT_APARTMENTTHREADED)`，因为封送要求调用线程进过套间；它活到消息循环结束，
  没有配对的 `CoUninitialize`。对话框打开时清单换成卡片上的答案按钮，窗口自己的名字换成那句提问。

- 高对比就是一个模块加一次参数传递。`crates/nano-installer-core/src/contrast.rs` 把八个角色映射到
  `GetSysColor` 的八个索引；`palette()` 用 `SystemParametersInfoW(SPI_GETHIGHCONTRAST)` 读开关再按
  `HCF_HIGHCONTRASTON` 判断，而不是看颜色像不像系统色——没开高对比的机器照样有窗口色和高亮色，照它
  画就等于把工程自己的美术丢在一边。`LayoutContext` 多一个 `contrast: Option<Palette>` 与
  `colour(role, declared)`：没有方案时借用声明值，所以没开高对比的页面渲染得逐字节与从前一样。窗口收
  `WM_SETTINGCHANGE`、`WM_SYSCOLORCHANGE`、`WM_THEMECHANGED` 时读一次方案，与当前帧用的相同就什么都
  不做，不同才重新排版并重画。用例把答案写进 `NANO_INSTALLER_TEST_HIGH_CONTRAST`（`1` 开、`0` 关、
  未设问机器），因为这个开关属于用户，用例不该替他打开或关掉它；`lib.rs` 的夹具用自己指定的八个颜色，
  因为 Windows 自带的高对比主题会给两个角色同一个颜色，那样就分不清运行时问的是哪一格。菜单那条描边
  只在有方案时才画：菜单是画在页面之上的，而方案把页面与列表画成同一个颜色。

- 迁移示例的两个脚本写的是运行时真正的行为，有两处容易写反，指南、示例与检查器现在说的是同一件事。
  卸载脚本读「保留数据」这个答案用的是 `keep_data`：运行时自己看的是布局上的 `chkReserveData`，
  但它交给脚本的是这个答案本身，脚本若照抄布局 id 去读，读到的是一个这次运行从没填过的复选框，
  而读不到的复选框一律答 `false`——正好把用户要留的数据删掉。另一处是装了 `install.rhai` 的工程，
  安装步骤由它自己负责：`chkAutoRun` 这条自启动记录由脚本写进 Run 共享键，manifest 记下这个值，
  卸载只收回这一个值、不动同一个键里别的产品；不写安装脚本的工程才由 `autostart` 配置代劳。

- 每次测试运行都留下可以读的报告：一份文本和一份可以点开看的网页，列出每条用例、它的结果，以及
  它守住的文档行为，CI 把两份都留成产物。安装包级的用例由专门的脚本先构建运行时再跑，整批跳过
  不会被读成通过。
- 流水线的测试步骤不再挂住。它曾多次跑上几十分钟也不结束，连日志都留不下：步骤的每个子孙进程
  都继承着步骤自己的输出，而步骤要等输出关闭才算结束，于是一个活过命令的进程就能把它按在原地。
  这种步骤不理会任何期限——本机脚本的超时分支、workflow 给步骤写的 `timeout-minutes`、作业的
  `timeout-minutes` 都碰不到它（最近两次运行里都看到作业到了 62 分钟仍在跑，取消也要十几分钟
  才落到 `cancelled`）。要断的是继承：两个跑套件的脚本和构建步骤都把命令放进自带控制台的进程，
  命令的输出仍旧写进操作系统打开的普通文件，脚本读到的内容不再被构建的子孙进程握住；命令启动
  的进程另进一个随脚本结束的作业，作为第二道防线。命令都带着期限，超时的命令先把最后写下的
  几十行、以及当时还活着的进程（父进程与命令行也在内）打出来，再整棵结束掉，步骤随后以失败
  结束，日志因此留在产物里，也能看出它停在了哪里。
- 卡住的测试步骤现在会留下它停在哪一条命令。工作流历史里这类运行并不少见：最近 15 次 main 上的 CI
  里，「Native Win7+ Build」有 8 次被下一轮取消、2 次失败，只通过 1 次（同一时间「Setup End to End」
  13 次通过），而卡住的作业什么也没留下——作业被强制取消时，它那一份日志根本不会上传。套件的每个
  阶段因此另外发一条提交状态（上下文 `suite phase`，内容带上时刻、阶段名，以及运行中那条命令最后
  写下的一行）：提交状态不随运行结束而消失，被取消的运行因此仍然说明它停在了哪一个 target、那一条
  命令最后在等什么。这条状态故意写成 success，它是一块告示牌而不是结论——结论仍由作业自己的检查
  给出，而留一条 pending 会被读成一个从没通过的检查。它也换来了根因：卡住的那一轮停在**第一条**命令
  （`cargo test -p nano-installer-core --lib`）上。
- 套件把「编译」和「跑测试」分开了，卡死因此有了对症的处理。冷缓存下第一条命令要先把整棵依赖树
  编出来，这比「某条命令不再答话」的期限长得多——10 分钟的单条期限于是正好落在编译上，跑进那个
  本该结束卡死步骤的分支，而这个分支自己又卡在往里打印上。现在套件先跑一遍
  `cargo build --locked --workspace --tests`（自己的 40 分钟期限，属于构建），下面每个 target 的
  10 分钟期限才真正是在管跑测试。缓存键随之升到 `ci-v3`：换键后的那一轮就是冷启动，而冷启动正是
  套件必须活下来的那种情况。
- 向导的指针与键盘行为第一次有自动化用例看守：悬停与按下换上的状态位图、按钮上的手型与输入框上的
  工字光标、语言菜单的上下键与 Enter/Escape、以及选目录按钮打开的那个系统对话框，都在真实窗口里
  跑一遍，读过窗口自己画出来的像素才算通过；其中光标那条要求会话真的在显示指针，托管 runner
  没有鼠标，它会在那里打印跳过理由。
- 流水线自己结束被替代的运行。`Test workspace` 这一步偶尔永远不结束，原因在构建机上：步骤要等自己
  的输出关闭才算结束，而这一步启动的某个进程有时一直握着它，构建机上任何超时都够不着这样一步；它
  占着并发组不放，于是下一次推送只在它后面排队，而不是开始构建。新的 `supersede` job 在两个构建
  job 之前把这些还在进行、还在排队的同分支运行强制取消掉，并且允许失败——取消被拒不能让一次本来
  全绿的构建变成红的。
- 期限分支不再问 WMI。它要写下的那份「当时还活着的进程」原本来自 `Get-CimInstance Win32_Process`，
  而这个调用本身可能在机器不顺时无限期卡住：本该结束一次卡死步骤的分支，于是把那个步骤一起按在原
  地，连日志都留不下。现在它读进程表（pid、进程名、启动时间、CPU、窗口标题），一定有界；命令行只有
  WMI 拿得到，这里有意舍弃——它买不来一个不再卡住的步骤。
- 期限分支收进程树也带上期限。`taskkill /T` 要等的正是可能把一切按住的那棵树，所以它和这条分支里
  别的调用一样有界：两分钟收不掉就交给这一步加入的 job，脚本进程一退，它就跟着结束。`step_job.ps1`
  因此多了一个 `Stop-ProcessTree`，两个脚本共用。
- 发布只从套件绿过的提交发出。tag 是手推的，发布 job 自己不跑套件，「这个提交测过」此前只是一个假设——
  而本仓库的运行经常因为下一次推送被取代（结论是 cancelled，不是结论），所以这个假设经常站不住。
  现在发布 job 在动手构建之前先问一遍：这个提交上最新的一次**整套套件**运行是不是成功
  （`scripts/audit_release_evidence.ps1`）；不是就当场拒绝，几秒钟结束，而不是先构建二十分钟再发出去。
- 检查收下「派发出来的整套套件」，tag 因此有了一条不必再推一个提交的退路。此前派发的运行一律不算数，
  因为派发的运行可以只跑指定的 target——于是 push 运行被取消的提交只剩「再推一个提交」这一条路，而那
  改变的正是要发布的东西。现在 `ci.yml` 把这件事写进被影响的那个 job 的名字：`suite_command` 非空
  （也就是被收窄）的运行，跑 target 的那个 job 叫 `Native Win7+ Build (narrowed)`。检查因此可以按 job
  名字分辨两种派发：没有这个 job 的算整套套件，和 push 运行同等看待；带它的不算。多出来的一层是提交
  本身：提交上的工作流文件里还没有这个标记时（这个标记是这一版才加的），它的派发运行一概不算——事后
  没有办法分辨那一次是整套还是收窄，而检查不做猜测。于是恢复发布的操作是：
  `gh workflow run ci.yml --ref <tag>`，跑绿之后再让发布 job 跑一遍。标记放在 job 名而不是运行名上，
  是因为运行名默认就是提交的主题：把它改成一个固定字符串，运行清单里每条都变成同一句话，而那份清单
  正是人用来找「哪一轮是哪件事」的地方。
- 测试套件按 target 拆开跑。`run_tests.ps1` 现在一条命令一个 target（核心库单元、e2e、工程检查、GUI、
  CLI、两个 stub、卸载程序、doc-tests），每条命令各有自己的期限：哪个 target 停住，日志里就是哪条命令
  没结束——之前整个套件是一条命令，卡住时只能猜。一条 target 失败也不再挡住排在它后面的 target。另外，
  命令的输出文件改成按共享方式读：命令自己的子进程可能还握着它，之前这会直接让整次运行报错退出。
- 缓存可能是卡死的原因，换一次 key 就能丢掉旧的那份。被取消的运行永远走不到「保存缓存」那一步，下一次
  运行却把上一次保存的 `target/` 解包回来接着用；如果那次保存是被打断的，恢复出来的就是一棵 cargo 会在
  上面停住的树。`ci.yml` 的两个缓存步骤因此加了 `key: ci-v2`（把旧缓存整批丢掉一次）：换 key 之后那次运行
  的 `Test workspace` 103 秒通过，而在此之前用旧缓存的连续六次都卡 19 到 28 分钟不结束。这是一次观察而不是
  证明，所以它写在文档里：再遇到「套件起来之后不再应答」，先换一次缓存 key 看看。
- 不再应答的步骤由外面的看门狗结束。一个步骤是否结束取决于它的输出有没有关闭，而不再应答的步骤永远不会
  关闭它，构建机上任何超时都够不着——步骤自己内部的那条期限分支也在步骤里。`step_job.ps1` 因此多了一个
  `Start-StepWatchdog`：它在步骤之外起一个进程（走同一套启动器，所以它自己不持有这一步的输出），到点还没
  结束就把这一步的进程结束掉。卡住于是只花掉它的期限，而不是构建机愿意等的一小时，而且这次失败会带着日志
  留下来。
- 卡住的流水线会自己重新开一次。`Native Win7+ Build` 的 `Test workspace` 偶尔永远不结束——构建机上
  任何超时都够不着它。新的 `CI janitor` 工作流每十五分钟检查一次：凡是在跑的 CI 运行超过 30 分钟，就在同一
  分支上派发一次新的运行；新运行自己的 `supersede` job 会把卡住那次收走，所以定时任务本身不需要取消任何
  东西，也不需要有人推一次提交。
- 期限分支读命令的输出时只读「现在已经写下的那些」。原来它读到文件末尾，而永不结束的命令不会停止写：
  一个跑不完的测试会让套件每分钟写一行，于是这个读取永远不结束，本该结束卡死步骤的分支就和它一起卡在
  那里。现在读的是打开文件那一刻的长度。
- 步骤启动命令时不再把自己的输出交给子进程。构建机给每一步的是一根输出管道，并在这根管道关闭时才
  认为这一步结束；`Start-Process` 与 `Process.Start` 无论走哪条路都会把当前进程所有可继承的句柄
  交给子进程，于是一个活得比命令久的进程就把这一步永远按住。实测：让一个孙进程活 8 秒，按老办法
  启动时这一步的输出在它自己退出后 7.5 秒才关，按新办法（`CreateProcess`、`bInheritHandles = false`
  且不给控制台）立刻关。`step_job.ps1` 因此多了一个 `NanoStepCommand`，`run_tests.ps1`、
  `run_e2e_setup.ps1` 与 CI 的构建步骤都用它启动命令。命令不再有自己的控制台：控制台要由系统先建
  好进程才能跑，那一步握手本身就是步骤可能停住的地方，而命令的输出本来就由外壳重定向到文件。
- 编译失败的套件仍然留下报告。一个目标都没跑出来时，`run_tests.ps1` 会在写报告之前停下，
  留下一条 PowerShell 报错而不是一份报告——而那正是最需要报告的场合。现在文本与页面照旧写出，
  退出码仍是命令自己的那个。
- 卡住的根因找到了：套件自己发的「阶段」状态就是那个没有期限的调用。状态由 `Invoke-RestMethod` 发出，
  而 Windows PowerShell 把它实现在 `HttpWebRequest` 上，`Timeout` 管的是拿到响应，不管**读完响应体**——
  本机实测：让一个服务端把响应头写好、正文一个字节都不发，`-TimeoutSec 10` 的调用 45 秒后仍在等。
  证据也对得上：卡住的那几轮都停在阶段里的**第一条「命令还在跑」的状态**上，连「这条命令超了期限、
  停在某一行」那条都没能发出来（它走的是同一个调用），而 CI 里另一个跑很久、但从不发状态的步骤
  （`Setup End to End`）一次都没卡过。记录因此搬出了套件：套件只把「我在哪」追加进一个 crumbs 文件
  （本地写文件，写在每一件可能阻塞的事**之前**），由步骤之外的看门狗 `scripts/step_observer.ps1` 读它、
  读正在跑的那条命令的输出文件，再把两样发成提交状态。`suite phase`（这一步说了什么）、`suite output`
  （命令最后写下的那一行，也就是一直没回答的那条用例名）、`suite step`（步骤进程还在不在、用了多少
  处理器时间、安静了多久）三个上下文都留着；机器本身没了就一条也发不出来，那份沉默本身就是结论。
  看门狗自己发状态用 `HttpClient`，但真正的那道界线在它自己手里：每次最多等 10 秒（`Wait`，不是客户端
  的超时——连接被黑洞掉的请求可以让任何客户端的超时都不生效），等不到就丢掉这一次、继续下一轮，
  并把丢掉的次数写进下一份健康报告。网络没了这件事于是说得出来（`N post(s) unanswered`），而不是
  只剩沉默。本机用「收下请求、永不回答」的服务端验过：观察者在那种情况下仍按自己的期限跑完
  （216 秒），把每一步都记下来，并在最后一轮把丢掉的次数报出来。
- 套件里第一条命令（核心库单元用例）现在一次只跑一条用例。构建机上卡住的运行有六次里的五次停在
  这条命令上，且都是开始后几秒；同一提交、同一个 runner 镜像在几小时前是绿的，说明机制在构建机上
  而不是在这份提交里。这条命令里有几条用例真的动机器而不是只动临时目录——装一个服务、写一个整机
  共享的键、问「这次运行到底有没有权限这么做」——而构建 job 的这一步是**管理员权限**跑的，开发机上普通
  的运行到不了那些分支，所以本机复现不出来。实测：加 `-- --test-threads=1` 之后同一条命令跑完，
  这一次运行两个 job 全绿。这是把「别同时做那几件事」写进套件，而不是证明机制已经消失——真正的
  机制还在构建机那边，`suite_command` 那个派发入口就是留给下一次查它用的。
- 派发口说的「targets 用 `;` 分隔」以前不是真的。`run_tests.ps1` 的 `-SuiteCommand` 是数组，而工作流把
  整个输入当成一个字符串传下去，于是 `a;b` 是**一条**命令（`cmd.exe` 也不认那个分号），而不是两条——
  按它自己的说明去点名两个 target 的人，拿到的是一个谁也不认识的命令。现在工作流自己按 `;` 切开、
  去掉空白与空项再传下去，输入对自己的描述因此成了真的；只写一条命令的派发与从前逐字一样。
- 看门狗现在结束的是整棵进程树，不只是步骤自己那个进程。步骤是否结束由构建机判定，而构建机等的还有
  这一步的输出：一个继承了输出的子孙进程会让输出在步骤进程退出之后依然开着。本机实测：步骤进程立刻
  退出、一个孙进程活 25 秒，这步的输出在 25.2 秒后才关；只对步骤自己用 `Stop-Process` 时那个孙进程
  仍然活着（输出照样开着），换成 `taskkill /T /F` 它跟着没了（收树这件事本身也有期限，两分钟收不掉
  就交给这一步加入的 job）。卡死的那一步现在是花掉自己的期限、以失败结束并留下日志，而不是一直挂到
  有人强制取消。
- 每分钟那条进度只说「还没有输出」。它读的是文件最后一行，而最后一行永远是空的——文件最后那次写入
  以换行结尾。于是这条本该说出「卡在哪条用例」的记录，一路以来只会说「no output yet」。现在读的是
  最后一条**有内容**的行（与期限分支同样的读法），所以一条命令跑过一分钟之后，每一分钟都会报出它
  最后写下的那一行。
- 测试步骤的日志瘦下来了。`run_tests.ps1` 多了 `-Quiet`：CI 只打印每个 target 的结果行（失败时再补上
  它最后 40 行），整份输出仍旧写进 `target/test-report.txt` 与 `.html`，也就是作业上传的那份产物——
  报告是文件，控制台是管道，管道可能没人读。命令输出被读回时也只读末尾 256 KB：卡住的命令会一直写，
  一个必须读到结尾的读取就是又一个把步骤按住的理由。
- MSI 卸载后不再抢在卸载程序前面检查。`a_package_installs_the_product_the_setup_carries_and_removes_it_again`
  在整套用例一起跑时失败过一次（「the product is still on disk after the package was removed」），单独跑
  13.6 秒通过——因为收尾本来就是异步的：卸载程序把自己复制到临时目录，等自己退出之后才删安装目录，
  最后让一个 `cmd` 脚本删掉自己，`msiexec /x` 返回时这串动作可能还没走完。三条走 `msiexec /x` 的用例
  现在都先等目录消失（带期限，30 秒），再确认它不在，和其余几条卸载用例用的是同一个等待。
- 听窗口事件的那几条用例现在一次只跑一条。钩子和它填的那张表是进程级的，被监听的那个窗口也是——
  两条用例同时听，就会各自收到对方页面的事件：键盘那条用例因此在旁边多了一条监听用例之后，读到了
  另一个窗口的焦点事件（它期望 `[1]`，读到的却是 `[0]`）。这四条用例因此和指针那两条一样轮流拿一个
  锁（`the_listener`），谁先跑到谁先听。轮流之后它仍然失败过一次，而且这一次是单独跑的：`[0]` 不是
  别人的窗口，是 Windows 把「窗口自己拿到键盘」也报成一次焦点事件——子项 0 说的是窗口本身，不是一个
  控件。所以这条用例现在只看真正移动到的控件：子项 0 滤掉之后，`[1]` 才读作「键盘走到了第一个控件」，
  两个 Tab 读作 `[1, 2]`。
- 生产状态文档里那组用例数是旧的：它写着「58 个用例里有 17 个会开出向导窗口并驱动它」，而这一版是
  69 条、其中 25 条会开出向导窗口并驱动它。数字偏小等于把后来加进来的用例说成不存在，读这份文档的人
  会据此以为覆盖面比实际窄。两份语言现在都按实测写（69 条里 25 条开窗、44 条不开），并把此前没有被
  列进那段话的八条读屏用例补进去——它们本来就是那 25 条的一部分。
- 报告里「跳过的用例」那一节此前永远空着。用例自己打印的跳过理由落在测试框架的输出里，而框架默认把
  通过用例的输出收起来，脚本于是根本听不到。`run_tests.ps1` 与 `run_e2e_setup.ps1` 跑 e2e 那条命令时
  因此带上 `-- --nocapture`：一条用例为什么离开，是当着读报告的人说的，而不只是写在用例的代码里。
- 构建与发布那份文档此前把「停住的步骤怎么收场」写得太好听了：它写着停住的那一步会花掉看门狗的 25 分钟、
  以失败结束并留下日志，而不是一直 `in_progress`。2026-09-28 的两次复现把这句话证伪了——两次都是
  42 分 56 秒与 11 分 45 秒的 `in_progress`，最后靠下一轮运行的 `supersede` 才收掉；看门狗本身在这一步的
  job 里，step 一结束它就被系统一起收走。两份语言的文档现在写的是实测到的那件事，连同「两条状态同时停止
  说明这一步死了」这条判据。
- 两条由页面控件决定安装目录的端到端用例在 CI 上偶尔失败（`a_field_the_user_fills_in_is_what_lets_the_install_start`、
  `a_click_on_a_radio_is_the_value_the_install_waits_for`，失败信息是「安装没有写进配置的目录」）。本机反复跑整个
  套件没有复现过，它们对时序敏感——窗口里输进去的值要赶上安装开始的那一刻。这两条现在把等待从 20 秒放到
  30 秒，并且在失败信息里带上当时的证据：输入框那条说出**字段实际持有的值**，两条都打印页面此刻的描述
  （每个控件的角色、名字、取值、状态、位置）。下一次在 CI 上失败时，那条信息会直接说明是敲进去的字符
  没到、还是那一次点击没被记下、还是安装本身停在了别处，而不用再猜。
- 卡死还没有被证明已经消失，但已经有实测的处置：近期六次运行里五次停在核心库那条单元命令上，且都是
  它开始后几秒（同一提交、同一个 runner 镜像在几小时前还是绿的，所以机制在构建机上）。给那条命令
  加 `-- --test-threads=1` 之后它跑完，这一次运行两个 job 全绿；本机整套套件也是绿的（373 条、0 失败、
  1 忽略，约九分钟，核心库那条从 3 秒变成 17 秒）。构建机上到底发生了什么仍未确定，判据留在
  `suite phase` / `suite output` / `suite step` 三个提交状态里：再停住时，最后一条状态会说它停在等命令、
  读输出、还是发状态上，「命令最后写下的那一行」就是那条没回答的用例名，而「N post(s) unanswered」
  说明网络本身没了。恢复的自动化照旧：下一轮运行的 supersede 会强制取消卡住的那一轮，ci-janitor 也会
  为超过 30 分钟的运行另起一轮（实际触发频率远低于每 15 分钟一次）。
- 卡死又复现了两次，而这一次仪表是开着的，它给出的答案把「同时跑几条安装用例」重新立了起来。2026-09-28
  用 `suite_command` 派发口在构建机上做了三次探针，每次都是核心库那条单元命令，只改参数：
  默认线程数加 `--nocapture` 的两次都停住（01:53:10Z、02:36:40Z 是各自最后一条状态，分别在核心库那条
  命令开始后 11 秒与 4 秒），同一命令加 `-- --test-threads=1 --nocapture` 的那次 5 分 50 秒通过；再加上
  此前绿过多次的「一个线程、不带 `--nocapture`」，四种组合就齐了——**线程数是要紧的那个变量，
  `--nocapture` 不是**。`--test-threads=1` 因此从「试出来的处置」变成了有对照的结论。
- 那两次停住的作业都一直 in_progress（42 分 56 秒、11 分 45 秒），直到下一轮运行的 `supersede` 把它强制
  取消：外部那层恢复仍然是唯一有效的，作业内部 10 分钟的单条期限与 25 分钟的看门狗都没落地。观察者为什么
  也一起安静，现在有解释——它和这一步在同一个 job 里（`KillOnJobClose`），step 的脚本一结束，系统就把整棵树
  收掉，它连「the step's process is gone」那一条都来不及发。两条状态同时消失说明的是**这一步死了**，
  而不是「机器一定冻住了」：真正的死因还没定，整台机器冻住与 step 进程自己被结束都能解释现在的证据，
  而同一个运行的另一个 job 在另一台机器上，证明不了这台机器当时的状态。本机（普通权限、两个线程）
  11.82 秒跑完，仍然复现不出来，所以触发条件还是只有那台管理员权限的构建机。另外健康状态现在带上工作区那一卷
  的剩余空间（绿的那轮报 216.5G free），下一次停住时会顺带说出当时磁盘还剩多少。

- 迁移指南与示例由检查守着：指南里的表就是 `scripts/check_nsi_migration.ps1` 读的那张表，把老脚本逐条
  判定，示例用到的构造少一行就报 `unknown`，`-FailOnUnknown` 直接失败（CI 就是这么跑的），两份语言
  对不上也失败。另有两条用例兜住示例本身：迁移工程的配置要过一遍构建器的配置审计，两个示例工程的脚本
  要能被运行时解析——它们不会被任何用例真的跑起来。
- `PRODUCTION_STATUS`（两语）另加一节「发布」，把两道发布关口写在这里，给读这份文档的发版人。
- 摘要清单由 `scripts/release_manifest.ps1` 写出，随 release asset 一起上传。
- 两个脚本同时运行时，各自的日志不再串到对方身上。这一处修的是运行时（脚本日志按运行隔离），而走到
  这条路径的只有并行跑用例的套件：产品里一次运行只有一个脚本日志。
### 已验证

- 这一版收尾时的验证：本机整套套件 373 条全跑到（370 通过、2 失败、1 忽略；会话在锁屏状态时，按
  `docs/*/TEST_PLAN.md` 的约定，需要桌面指针的两条会如实失败——这一次就是如此，安装包级的 67 条其余
  全部通过，包括这一版新加的两条可访问性用例；上一次会话未锁屏的整轮是 0 失败。核心库那条改成一条
  用例一跑之后从 3 秒变成 17 秒），`cargo fmt --all -- --check`、
  `cargo clippy --locked --workspace --all-targets -- -D warnings` 与三个审计脚本（用例描述 373/373、
  测试目标、脚本编码）全部退出码 0。
- 看门狗/观察者（`scripts/step_observer.ps1`）本机验了三件事：对着一个记录请求的替身 API，它把每一步、
  正在跑的那条命令的最后一行、以及步骤进程的健康状况都发成了提交状态；用一个「收下请求、永不回答」
  的服务端时，它按自己的期限跑完 216 秒、一直没被卡住，并把丢掉的次数报在最后一份健康报告里；
  把期限设成 1 分钟时，它把假步骤和它的子孙进程（本来都要活 5 分钟）整棵结束了。
- CI 上的处置有两次实测：同一个 target 用默认线程数时，卡住的那一轮停在它开始后几秒、之后再无状态；
  加 `-- --test-threads=1` 的那一轮两个 job 全绿，随后推送到 main 的那一轮也全绿
  （`Native Win7+ Build` 与 `Setup End to End` 都 success）。
- 构建机卡死的定位走到了一个明确的结论（用 `suite_command` 派发口在**能复现的那台机器**上按模块二分，
  每轮约五分钟）：把 `install::`、`script::`、`service::`、`msi::` 四个模块一起跳掉那一轮是绿的（28 秒），
  只跳 `msi::`、只跳 `service`、只跳 `install::` 时都仍然卡住，而**只跑 `script::`** 也卡住——触发点在
  这 42 条用例里。继续往下切：`script::tests::a_script_*`（11 条）单独跑是绿的，另外两组候选
  （两条 cancel 用例；`a_failing_install_script_removes_what_it_wrote` 与
  `a_file_type_that_would_write_outside_the_classes_tree_is_refused`）单独跑也都是绿的，但把
  `script::tests::a_*`（15 条，也就是上面三组之和）一起跑就卡住。**所以没有哪一条用例是触发器**：
  它需要这些「真的跑一次安装」的用例**同时**在机器上跑，而 agent 只有两个 vCPU 且这一步是管理员权限的。
  本机量过核心库这条命令的峰值内存只有 112 MiB（4 线程也一样），所以不是内存；本机是普通权限运行，
  走不到管理员权限才有的那些分支，因此复现不出来。下一步要查的是这个「同时」到底撞上了什么（产品里
  `BUSY`/`TASK` 与安装日志都是进程级的单例，而测试是并行线程共享同一个进程），眼下先按
  `-- --test-threads=1` 处置：它让这些用例轮流跑，四轮 CI 与整套本机运行都是绿的。
- 发布前的检查与摘要清单都试过真的：对 `a7a227a`（最新 push 运行 success）检查放行，对 `f5b0aa2`
  （最新 push 运行 cancelled）检查拒绝并说明原因；摘要脚本对一个替身的发布目录写出 5 行并逐行核对通过。
- 检查的九种情形对着一个替身 `gh` 各跑了一遍（替身按情境回答提交、运行清单、运行里的 job 与提交上的
  工作流文件，与真 API 无关）：push 运行 success 放行；failure 拒绝；还在跑的运行拒绝并让人等它结束；
  被取消的 push 运行之后有一次**收窄的**派发（它的 job 名带 `(narrowed)`、运行本身 success）仍然拒绝
  ——这正是旧规则放行、新规则必须拦下的那一种；同样一次被取消的 push 运行之后换成**整套**的派发则放行，
  且放行理由里点名的是那一次派发；提交上的工作流文件没有这个标记时，它的派发运行一律不算（有 push 运行
  时按那条 push 运行判，只有派发运行时直接说「数不了，因为没有标记」）；只有收窄的派发运行一律拒绝；
  一条运行都没有时说这个提交背后没有套件。真 API 上的回归也照旧：`a7a227a` 放行、`f5b0aa2` 拒绝。

- MSI 在真机上走通了整条路：探针工程构建出的 15.5 MiB 包，
  `msiexec /i <包> /qn INSTALLDIR=<临时目录>` 退出码 0，产品落在指定目录（产品 exe、卸载程序、
  manifest 都在），产品自己的卸载项写着 `DisplayVersion`，MSI 的跟踪值记下了真实位置；
  `msiexec /x <包> /qn` 退出码 0，目录与卸载项都消失。
- 升级也走通：同一工程把版本改成 `1.0.1` 再构建一个包（升级码相同、产品码不同），装完卸载项报
  `1.0.1`，再用旧包 `msiexec /x` 已经什么都不做（旧产品确实被收走了），新包卸载后一切都清干净。
- 不支持静默运行的工程被拒绝出包：构建失败并点名 `advanced.silent_mode_support`，也不留下半成品包。
- `cargo test --locked --workspace --no-fail-fast`：355 条用例全部跑到，354 通过、0 失败、1 忽略
  （核心库 261 含 1 忽略、安装包级 58 都在真机上装了一遍、工程检查 5、可视化构建器 29、解压运行时 2）；
  本机桌面仍在锁屏，需要真实指针的那两条用例这次也没被选中过滤以外的失败影响到——它们与本次改动无关，
  在解锁的会话与 CI runner 上通过。`cargo fmt --all -- --check`、
  `cargo clippy --locked --workspace --all-targets -- -D warnings` 与六个审计脚本全部退出码 0，
  `audit_case_descriptions.ps1` 报 `355 of 355 case(s) described`。
- 三个端到端用例与十二条单元用例把上面这些固定下来：包的身份与自定义动作、安装包本体作为流、
  动作顺序、升级表、库能存下的产品名与摘要信息、跨重建稳定的产品码与升级码、拒绝读不出版本的工程与
  不能当目录的产品名、以及目录尾随 `.` 的规范化。

- 迁移检查器在真脚本上跑了四种情形：`check_nsi_migration.ps1 -Script examples\nsis-migration\legacy.nsi`
  把 92 条语句判成 direct 31、script 43、manual 5、none 13、unknown 0，两份指南各 183 条命令逐条一致，
  退出码 0；把英文指南删掉一行（`GetLabelAddress`）后两份语言对不上，退出码 1 并报出缺的是哪条；
  `-FailOnUnknown` 对一条含 `Frobnicate` 的脚本给出 1；脚本文件不存在时退出码 1 并说明找不到哪个文件。
- 迁移示例真的能构建：把合成的应用文件（`LegacyApp.exe`、core/docs/samples 三个组件归档、
  `vc_redist.x64.exe`）与一个手工构造的 16×16 ICO 放进示例目录的一个副本，
  `nano-installer-native-x64.exe build --project <副本> --output <安装包> --stubs target\debug`
  退出码 0，日志收下 config、7 份布局、2 份语言、2 个脚本、3 个组件与依赖，写出 VERSIONINFO 3.4.1.0、
  申请管理员权限、声明 DPI aware，产出一个真实的安装包。
- `cargo test --locked --workspace --no-fail-fast`：340 条用例全部跑到，337 通过、2 失败、1 忽略
  （核心库 249 含 1 忽略、安装包级 55、工程检查 5、可视化构建器 29、解压运行时 2）。两条失败的正是
  需要真实指针的那两条：这次跑的时候桌面停在锁屏界面（`LogonUI` 与 `LockApp` 都在跑），同一份源码在
  解锁的会话里通过，与本版无关。报告在 `target/test-report.txt` 与 `target/test-report.html`。
- 安装包级的 55 条另按一次一条（`--test-threads=1`）跑了一遍，701.88 秒，53 通过、2 失败，失败的仍是
  那两条指针用例；并行跑时还另有一条偶发失败（一次是下载那条，一次是快捷方式那条），谁单跑都通过，
  是一张真桌面被十几个窗口用例共用带来的干扰。
- 迁移那两条新用例都跑通：`the_migrated_example_matches_the_schema` 与
  `the_example_projects_scripts_parse`。六个审计、`cargo fmt --all -- --check` 与
  `cargo clippy --locked --workspace --all-targets -- -D warnings` 全部退出码 0；
  `audit_case_descriptions.ps1` 报 `340 of 340 case(s) described`。

- `cargo test --locked --workspace --no-fail-fast`：共 338 条用例，337 通过、0 失败、1 忽略，退出码 0
  （核心库 247 含 1 忽略、安装包级 55、工程检查 5、可视化构建器 29、解压运行时 2）。报告在
  `target/test-report.txt` 与 `target/test-report.html`。
- 安装包级的 55 条全部跑通，其中 17 条会打开真实的向导窗口；`run_e2e_setup.ps1 -RequireDesktop` 把
  跳过当成失败，报告在 `target/e2e-report.txt` 与 `target/e2e-report.html`。
- 高对比这一轮的两层证据都在。核心库那七条给每个角色各配一个颜色：页面与卡片的填充和描边、页面上的字
  与按钮上的字、环、展开菜单里键盘所在的一行与当前选中的一行、滚动条轨道与滑块各取自己那一色，图片
  不被换色，系统没要求时逐像素回到声明值。安装包级那条把两种答案各跑一遍，夹具把机器自己的颜色对调着
  声明，于是帧上读到的是哪一套一看便知：关掉时是声明的那些，打开时是 `COLOR_WINDOW`、`COLOR_BTNFACE`
  与 `COLOR_WINDOWFRAME`，按一次 Tab 之后环是 `COLOR_HIGHLIGHT`，复选框那张图两种情形下都没变；最后
  发一条 `WM_SETTINGCHANGE`，逐像素对比前后两帧，窗口一个像素都没动、也还在。开关本身没有被用例动过：
  它属于坐在机器前的人，用例只把答案写进这次运行的进程。

- `cargo test --locked --workspace --no-fail-fast`：共 330 条用例，327 通过、2 失败、1 忽略（核心库 240
  含 1 忽略、安装包级 54、工程检查 5、可视化构建器 29、解压运行时 2）；被忽略的
  `install::tests::registers_and_cleans_up_scoped_uninstall_key` 要在隔离环境里写 HKCU，两条失败的是需要
  真实指针的那两条：这次跑的时候桌面停在锁屏界面（会话里跑着 `LockApp`，`SetForegroundWindow`
  被系统拒绝，前台不是向导），同一份源码在未改过的 `b5bb0c2` 上单跑它们同样失败，
  与这一版无关。报告在
  `target/test-report.txt` 与 `target/test-report.html`。
- 安装包级的 54 条里 52 条跑通，其中 16 条会打开真实的向导窗口；
  `run_e2e_setup.ps1 -RequireDesktop` 那次把跳过当成失败，报告在 `target/e2e-report.txt` 与
  `target/e2e-report.html`，同一个脚本加 `-Language en` 会另留一份英文版。
- 更新包那三条安装包级用例这一次都跑通：一条用 `--delta-from` 做出一份只带两个文件的更新包，
  它比同版本的完整安装包小，装上之后新 exe 与新文件到位、上一版删掉的文件消失、两个没变的文件
  （其中一个是 512 KiB、压不动的运行库）与原样一致，日志里留下
  `update package: 2 file(s) verified in place, 2 deployed`，卸载把留在原地的文件一并收走；
  一条在机器上那份文件被人换过之后拒绝安装、机器上根本没装过时也拒绝，两次都让人改用完整安装包，
  且拒绝时新版本一个字节都没写进去；一条证明内容切成组件的工程确实做不出更新包。
- 页面钩子那两条安装包级用例这一次都跑通：一条让 `scripts/pages.rhai` 把向导从欢迎页直接送到选项页、
  再按 Back 回到欢迎页（三页的客户区各不相同，窗口尺寸就是证据），一条让钩子抛错、看向导把原因画在
  产品自己的卡片上之后照声明的页序走到许可协议页。
- 注册表类型、命令输出与服务这三条安装包级用例的答案是从机器上读回来的，不是从写下它的原语手里：
  六个值的类型由 `reg query` 报出（`REG_SZ`、`REG_EXPAND_SZ`、`REG_MULTI_SZ`、`REG_DWORD`、
  `REG_QWORD`、`REG_BINARY`），带视图后缀的键建得出、读得到、删得掉，命令留下的是退出码 5 与
  两个输出流的逐字节内容。本机装的那份 `EdgeUpdate` 只在 32 位视图里登记，因此 `HKLM32` 读得到、
  `HKLM64` 读不到，两个视图名在真机上分了岔；换成没有这种软件的机器时这条不做检查，
  用例会先向 `reg query` 问一次哪个视图有它。
- 服务这条路径在本机只跑到了没有权限的那一半：本机不是管理员权限进程，装服务、改服务、删服务都返回
  `false`，机器上也没有留下任何服务（`sc query` 问过），两次报告因此都写着「管理员权限运行 否」。
  装上再删掉的往返要有管理员权限环境才跑得到，CI 的 runner 是管理员账户时就会跑到它。装上以后服务是否
  正常运行谁也跑不到：服务程序是产品自己的。
- 依赖用例跑的是真程序：随安装包带上的依赖真被装上，而且按它自己留下的文件判断机器上有没有；按 URL
  下载的依赖先过一遍独立算出的摘要（`certutil` 算的，不是运行时自己算给自己看的那份）才跑，摘要对不
  上时那个程序一次都没有被启动，目标文件也没留下。
- 键盘那条安装包级用例这一次跑通：Tab 按页面声明控件的顺序把焦点环从复选框挪到输入框再到
  按钮，空格翻转复选框、回车让按钮走进下一页，走到最后一个再按 Tab 回到第一个，第二页没有声明
  控件时 Tab 无事可做。它踩到一个只有整批跑才看得见的坑：安装包级用例嵌的是 `target/debug` 里那份
  运行时，而用 `copy` 还原的源文件带着旧时间戳，`cargo` 因此没重建它们，于是这一条在整批里
  一直失败、单跑又“通过”（那次单跑其实是 `0 tests, 53 filtered out`，用例根本不在那个二进制里）；
  把还原回来的源文件触一下、让 cargo 重建档下那份运行时之后，同一份代码在整批里一次就过。
- 提交 2cc7fbd 推上分支后 CI 两个作业全绿（运行 35727299196，5 分 44 秒）：`Setup End to End` 54 条全过
  ——新增的键盘用例和本机因锁屏跑不通的那两条指针用例都在里面（73.67 秒）；`Native Win7+ Build` 的工作区那一跑
  329 通过、0 失败、1 忽略（那个作业没有 stub，安装包级 54 条按跳过算通过），
  五个审计、fmt 与 clippy 全 exit 0。同一次推送触发的 PR 运行里 `Setup End to End` 也是绿的，
  `Native Win7+ Build` 那个作业卡在 `Test workspace`（这个作业两三次里卡一次，取消后重派即可）。

- 需要真实鼠标指针的两条用例（悬停与按下换上的状态位图、窗口在按钮和输入框上回哪种标准光标）这一次
  跟着整批跑通了：早前几次它们失败或跳过，是因为工作站锁屏（`LogonUI` 在运行），与改动无关；
  没有指针的会话上它们打印自己的跳过理由。
- 示例工程 6 个页面的 10 张快照逐页对照布局检查通过，检查结果在 `target/setup-snapshots/manifest.json`；
  拍照要桌面会话，因此不进 CI。
- 签名实验：用 signtool 与本地签发的证书签过的安装包在 Windows 11 上装成。
- 这一版的两份报告在本地重新跑通：`run_tests.ps1` 退出码 0，报告里核心库 230 通过、1 忽略，
  安装包级 49 通过，工程检查 5，构建器 29，两个运行时各 1（合计 315 通过、0 失败、1 忽略）；
  `run_e2e_setup.ps1 -RequireDesktop` 49 通过、0 失败。两份报告都照旧写出，`管理员权限运行` 一栏如实
  写着「否」，服务那一半的结论因此仍要等管理员权限的机器（CI 的 runner 是管理员账户）。
- `scripts/verify_release_notes.ps1` 通过，生成器产出的发布正文与源码里的尾注逐字一致。
- 卸载项那两条用例这一次都跑通：一条在真的装出来的机器上读回整条卸载项——`QuietUninstallString`
  是 `REG_SZ` 且以 `--silent` 结尾；`EstimatedSize` 是 `REG_DWORD`，数值等于用例自己从 manifest 与
  卸载程序重新算出的千字节数；`NoModify`、`NoRepair` 都是 `REG_DWORD` 1；一条在单元层面钉住容量
  的算法：卸载程序算在内、同名目录不算、不足 1 KiB 报 1。
- `cargo test --locked --workspace --no-fail-fast`：318 条用例全部跑到，315 通过、2 失败、1 忽略
  （核心库 232 含 1 忽略、安装包级 50、工程检查 5、可视化构建器 29、解压运行时 2）。两条失败是光标
  那两条：这次跑的时候桌面是锁屏状态（会话里跑着 `LogonUI`），前台是锁屏界面、指针读回来是箭头，
  它们如实失败而不是跳过。加 `--no-fail-fast` 是因为 cargo 默认在一个目标失败之后就不再跑后面的目标，
  那样其余 36 条根本轮不到；被忽略的
  `install::tests::registers_and_cleans_up_scoped_uninstall_key` 要在隔离环境里写 HKCU。
  报告在 `target/test-report.txt` 与 `target/test-report.html`。
- 安装包级的 50 条里 48 条跑通，没过的两条就是上面那两条光标用例；`run_e2e_setup.ps1 -RequireDesktop`
  那次把跳过当成失败，报告在 `target/e2e-report.txt` 与 `target/e2e-report.html`。
- 这一轮还踩到了仓库记着的那条老坑：`target/debug/*-stub-native.exe` 是上一次构建留下的副本，
  `cargo test` 不刷新它们，于是安装包带着上一版的运行时装进了机器，新用例第一次跑报的是
  「没有静默卸载命令」。先 `cargo build -p nano-installer-stub-lzma -p nano-installer-stub-zlib
  -p nano-installer-uninstaller`（`run_e2e_setup.ps1` 自己就会先做这一步）之后它转绿。

### 未完成

- 发布流水线尚未接入签名；`scripts/sign.ps1` 已就绪，但构建与发布都不调用它。
- 未通过真实 Windows 7 SP1 虚拟机端到端实机测试。
- 迁移指南的判定还没人照着真成品搬过一遍：检查器只证明每条构造都被分过类，证明不了分类对不对。

## [2026.9.17-r2]

今天第二个版本：安装包可以不开窗口地装完。

### 新增

- 支持无人值守安装与卸载。项目在配置里声明后，安装包与卸载程序都可以带 `--silent` 运行，
  全程不弹任何窗口；安装目录可以用 `--dir` 指定，写法与配置里的路径一样支持环境变量。
  写错的参数会让运行直接失败，而不是装到默认目录；没有声明的项目会被拒绝，不会被无人值守地
  装上或卸掉。无人值守卸载一律保留用户数据，因为没有复选框可以取消勾选。

### 已知限制

- 安装包尚未签名，Windows SmartScreen 仍会提示「未知发布者」。
- 尚未在真实 Windows 7 SP1 虚拟机上完成端到端实机测试。

<!-- release-notes:end -->

### 技术细节

- `nano-installer-core` 新增 `SILENT_FLAG`、`silent_mode()` 与 `mark_silent()`；三个 stub 的
  `main` 把 `--silent` 交给运行时入口，而不是当作未知参数报错（否则会弹出一个没人能点的模态框，
  把无人值守安装挂死）。
- `install::run_silent_install` / `run_silent_uninstall` 读取 bundle 索引与项目配置，用
  `require_silent_support` 校验 `advanced.silent_mode_support` 与 `advanced.uninstall_mode_support`；
  `parse_silent_arguments` 只接受 `--dir <path>`，其余一律拒绝。
- `resolve_install_destination` 统一了解析规则：显式路径优先于 `install.default_path`，两者都先经
  `shell::expand_environment`。未展开的 `%LOCALAPPDATA%\Product` 不是绝对路径，会被
  `validate_destination` 拒绝，这曾是自动安装无法落地的根因。
- `update_runtime` 在静默状态下退化为 no-op，进度与状态上报不再是错误路径；`show_notice` 与
  `script/api_system.rs` 的 `message_box`/`ask_yes_no` 在静默时改写日志，后者返回 `false`，
  绝不阻塞等待点击。
- 新增 `crates/nano-installer-core/tests/e2e_setup.rs`：12 个用例，分为产物、安装、升级、卸载四组。
  应用文件由仓库内 `tools/7za.exe` 生成（同一工具产出 `-tzip` 与 `-t7z`），因此不引入归档依赖，
  `Cargo.lock` 保持不变。`Fixture` 用 `TempDir` 加唯一 id，注册到
  `HKCU\...\Uninstall\nano-installer-e2e-{id}`，`Drop` 里跑卸载并清注册表，检查失败也不留残留。
- `scripts/audit_test_targets.ps1` 读取 `cargo metadata` 得到工作区的包，若 `tests/*.rs` 不属于
  任何包则失败，同时拒绝 `autotests = false`；CI 与本地都可执行。
- `.github/workflows/ci.yml` 新增 `setup-end-to-end` job：先构建三个 stub，再以
  `NANO_INSTALLER_E2E_REQUIRE_STUBS=1` 运行 `e2e_setup`；`native-win7-build` job 增加测试目标审计。
- 删除 `tests/integration_test.rs`：它引用的 `nano_installer` crate 实际叫 `nano_installer_core`，
  且使用了 `i18n::LanguagePack`、`common::config::InstallerConfig` 等不存在的类型，5 个 `#[test]`
  从未被编译。
- `docs/{en,zh-CN}` 的 `CONFIG_REFERENCE.md` 增加「无人值守运行」章节并修正「已接受但尚未生效」
  段落（`advanced.*` 不再整体未生效）；`TEST_PLAN.md`、`BUILD_AND_RELEASE.md`、
  `PRODUCTION_STATUS.md` 同步。
- 提供一套真正的端到端测试：自造项目、构建安装包、执行安装、再执行卸载，覆盖产物结构、
  应用文件逐字节还原、manifest 与卸载项的写入、升级时清理旧文件并保留用户文件，以及卸载后
  目录与注册项的清理。用例自己生成素材，不依赖示例项目，也不会在你机器上留下任何残留。
- 「跳过」不再能伪装成通过：在专门验证安装包的流水线里，运行时缺失会让用例直接失败，
  而不是把每个用例都记为跳过却依然显示绿色。
- 新增一项检查，防止测试文件被放在永远不会被编译的位置。仓库根目录曾有一个这样的「集成测试」，
  它引用了早已不存在的类型，其中的用例一次也没有运行过。

## [2026.9.17]

本次发布把安装界面收成一个像样的 Windows 安装程序：退出确认不再是系统灰框，窗口不再乱跑，
高分屏和换屏幕也不会糊。以下内容在同一天内陆续完成，统一作为今天的版本发布。

### 新增

- 安装路径输入框支持完整的文本编辑：鼠标拖选、双击选词或 `Ctrl+A` 全选，选中部分会高亮显示；`Ctrl+C`/`Ctrl+X`/`Ctrl+V` 复制、剪切与粘贴，`Ctrl+Z` 撤销、`Ctrl+Y` 重做，`Ctrl+Backspace`/`Ctrl+Delete` 按词删除。
- 安装路径旁边的文件夹图标可以直接点击选择目录，选中的路径会写回输入框，旁边的可用空间数值同步更新。
- 卸载完成后，安装目录和卸载程序会被立即清理；用户自己放进目录里的文件仍会保留，目录也会随之保留。
- 界面布局支持 `flex-wrap`：一行放不下时元素自动折到下一行，窗口变窄也不会把内容压扁。
- 要装到 `Program Files` 的产品可以在配置里申请管理员权限：安装包启动时由 Windows 弹出管理员权限提示，
  用户不必再右键「以管理员身份运行」。默认不申请，普通双击即可运行；内嵌的卸载程序申请同一级别，
  卸载项仍然能撤销一次管理员权限安装。
- 高分屏下窗口由程序自己缩放，文字和图片保持清晰，而不是被系统整体拉伸。
- 安装路径输入框接入输入法组合窗：组合中的文字停在光标处，候选列表紧贴光标下方，中日韩输入与
  常见 Windows 输入框一致。
- 构建时检查译文：哪个语言少了页面文案（会列出具体键名）、哪个语言在配置里声明了却没有语言文件，
  都会出现在可视化构建工具的「构建警告」里。

### 改进

- 安装界面支持逐显示器 DPI：窗口在哪块屏幕上，就按哪块屏幕的缩放比例重新排版。高分辨率屏幕上
  文字与图标保持锐利，混用 100%、150%、200% 的多屏环境不再出现糊成一片的界面。
- 窗口被移到另一块屏幕后仍完整可见：新位置超出该屏幕可用范围时会被拉回屏幕内，比屏幕还大的
  布局则收缩到可用范围，不会露在屏幕外。
- 圆角在尺寸变化后依然是圆角：页面变高变宽时窗口形状会跟着重算，不再留下旧尺寸的直角缺口。

### 修复

- 确认退出安装时，弹出的是与安装界面同一套皮肤、同一套文案的确认框，不再出现系统默认的灰色
  弹窗；确认框画在窗口内部，因此不会被其它程序盖住或甩到后面。
- 提示信息（例如某个步骤出错）同样走这套皮肤，不再打断成系统弹窗。
- 安装窗口始终居中显示：按当前显示器的可用区域（已避开任务栏）计算位置，多显示器与高倍缩放下
  都停在正中间，布局比屏幕大时也会完整落在屏幕内，不会跑到左上角。
- 拖动无标题栏的窗口不再跳动：从空白处按下标题栏时按屏幕坐标发消息，窗口随鼠标平稳移动。
- 对话框里的问句文字不再丢失：一行文字按百分比宽度排版时，跨轴高度会被正确测量，文字不会再
  被压成零高度。
- 确认框不再把按钮挤到底边：卡片高度改为「至少」这个值，按钮下方留出固定间距，文案换行或
  译文更长时卡片会自己变高，按钮不会被压到边框上。

### 已知限制

- 安装包尚未签名，Windows SmartScreen 仍会提示「未知发布者」。
- 尚未在真实 Windows 7 SP1 虚拟机上完成端到端实机测试。

<!-- release-notes:end -->

### 技术细节

- 双击选词：`begin_text_selection_drag` 用 `last_press` 与 `GetDoubleClickTime()` 判断双击，命中后由 `word_range`/`same_selection_run`/`is_word_character` 选出一个词（字母数字下划线成词、空白成段、分隔符各自独立）。
- 按词操作：`word_start_before`/`word_end_after` 供 Ctrl+Backspace/Delete 与 Ctrl+Left/Right 使用，`delete_before_caret`/`delete_after_caret`/`move_caret` 因此各多一个 `whole_word` 参数。
- 文本编辑：`InteractionState` 新增 `selection_anchor` 与 `selection_range()`/`clear_selection()`/`remove_selection()`，并抽出 `text_offset_for_index` 供光标与选区共用；选区以 alpha 96 的浅蓝高亮带绘制在图片层之上、文字之下。
- 鼠标拖选：`begin_text_selection_drag`/`extend_text_selection_drag`/`end_text_selection_drag` 配合 `WM_LBUTTONDOWN` 的 `SetCapture` 与 `WM_MOUSEMOVE` 完成，原地单击不会留下选区。
- 剪贴板：`write_clipboard_text` 走 `OpenClipboard`/`EmptyClipboard`/`GlobalAlloc(GMEM_MOVEABLE)`/`SetClipboardData(CF_UNICODETEXT)`，分配失败时 `GlobalFree` 回收；`read_clipboard_text` 复用原有实现。
- 撤销栈：`TextSnapshot { id, text, caret }` 与 `UNDO_DEPTH = 64`；连续输入经 `typing_run` 合并为一步，其余编辑各占一步，`restore_snapshot` 会对光标做 clamp。
- `Delete`/`Backspace` 修正为存在选区时只删除选区，不再多吃一个字符；`key_down(VIRTUAL_KEY)` 取代原先直读 `VK_CONTROL` 的写法。
- `flex-wrap`：新增 `wraps(node)` 与 `wrap_lines(&[FlowItem], available_main, gap)`，按 `FlowItem::basis_size()` 折行，超宽元素独占一行；`render_flow` 改为逐行布局，多行时每行高度取该行最高元素，`justify-content` 与 `align-self` 仍然生效；`container_intrinsic_size` 在开启折行且声明了主轴尺寸时按「最宽行」测量。
- 卸载即时清理：`finish_uninstall` 调整为先删注册表、再删 manifest、最后启动清理副本，任一步失败都不会留下空的卸载项；`try_spawn_cleanup_helper` 把自身 exe 复制到 `%TEMP%` 后以 `CLEANUP_FLAG` 与 `CREATE_NO_WINDOW` 启动，失败时回退到 `MOVEFILE_DELAY_UNTIL_REBOOT`。
- 清理副本自身：实验确认 Windows 拒绝删除进程正在运行的镜像，也不接受对其的 delete-on-close（`ACCESS_DENIED`），因此 `self_delete_current_image` 改为把删除交给短生命周期 `cmd` 脚本，脚本等待进程结束后删除副本并自删；`cleanup_after_uninstall` 以 2400×250ms（上限 10 分钟）轮询等待卸载程序可删，随后删除卸载程序与空目录。
- `docs/en` 与 `docs/zh-CN` 的 `XML_LAYOUT_GUIDE.md`、`PRODUCTION_STATUS.md`、`ARCHITECTURE.md`、`TEST_PLAN.md`、`QUICK_START.md` 同步本次能力变更。
- 示例 `examples/TapTap/layouts/configpage.xml`：`editDir` 去掉 `readonly="true"` 并加 `cursor="text"`，`editDirIcon` 补 `action="pick_directory"`、`target` 与 `cursor="hand"`；`chkAgree` 不再声明 `flex-basis="0"`，否则协议文案会被压窄折行。

- 修复 `scripts/changelog_notes.ps1` 的发布正文尾注乱码：该文件含一行中文，而 Windows
  PowerShell 会用 ANSI 代码页解码没有 BOM 的脚本，因此开发机上看不出问题、英文 runner 上却发出
  乱码。脚本改为保存为带 UTF-8 BOM，并新增 `scripts/audit_script_encoding.ps1` 在每次构建开始时
  拦截「含非 ASCII 却无 BOM」的脚本：`scripts/build.ps1` 开头与 CI 都会执行它。
- 新增 `scripts/audit_application_manifest.ps1`：从生成的安装包与内嵌卸载程序中读回 `RT_MANIFEST`
  资源，校验 `requestedExecutionLevel` 与 `dpiAware` 是否和项目配置推导出的结果一致，由
  `scripts/build.ps1` 与 `scripts/audit_embedded_uninstaller.ps1` 调用；`install.require_admin`
  悄悄失效时会直接让构建失败。原始 stub 按设计不含清单，由构建器按项目注入。
- 配置项：`install.require_admin`（默认 `false`）决定 `requestedExecutionLevel` 是
  `requireAdministrator` 还是 `asInvoker`；`ui.dpi_aware`（默认 `true`）决定清单里的
  `<dpiAware>`；`localization.supported_locales` 参与构建期语言校验。
- 新增 `crates/nano-installer-core/src/manifest.rs`：`ManifestSettings::from_config` 读取
  `install.require_admin`（默认 `false`）与 `ui.dpi_aware`（默认 `true`），`xml()` 逐行拼接
  清单文本（不用 Rust 字符串续行，否则会吃掉缩进把两个属性粘在一起）。清单包含
  `requestedExecutionLevel`、Common-Controls 6.0 依赖与 `<dpiAware>`，并以
  `BeginUpdateResourceW`/`UpdateResourceW`/`EndUpdateResourceW` 写入 `RT_MANIFEST`(24)/ID 1，
  语言写 0（中性），这是 Windows 查找可执行文件清单的位置。
- `build` 流程在写完 `VERSIONINFO` 后写入安装包清单，内嵌卸载程序同样注入；两者都由同一份配置
  派生，进度输出会带上本次的管理员权限与 DPI 设置。
- 输入法支持：`RuntimeUi` 增加 `caret_rect`，`focus_text_input` 与 `WM_APP_REFRESH` 调用
  `place_ime_windows`（`ImmGetContext`/`ImmSetCompositionWindow`(CFS_POINT)/
  `ImmSetCandidateWindow`(CFS_CANDIDATEPOS)/`ImmReleaseContext`）。没有输入法或取不到上下文时
  静默跳过，退回系统默认位置；worker 线程移动光标后由主线程重新定位。
- `Cargo.toml` 增加 `Win32_UI_Input_Ime` feature。
- 多语言校验：新增 `locale_scale_warnings`、`required_locale_keys`、`collect_xml_paths`，只读取
  以 `@` 开头的属性，避免把 `logo@2x.png` 当成键；只报告默认语言里存在的键，`inspect_project`
  把素材告警与语言告警合并排序去重。
- `ProjectSummary` 增加 `require_admin` 与 `dpi_aware`，可视化构建接口的侧栏据此显示管理员权限
  一行；`asset_warnings` 文案改名为 `build_warnings`（中英各一条）。
- 示例 `examples/TapTap/locales/*.json`：es/id/ja/ko/pt/th/vi/zh-TW 补齐 `taskbar_checkbox` 与
  `start_install_button`，键数统一为 82。
- 文档：README、文档首页与各语言指南改为产品口吻，把管理员权限、输入法与语言校验从「未做」移到
  「已做」，技术页（架构、配置参考、构建发布、Windows 兼容性）保留实现细节。

- 结束系统 MessageBox：`confirm_close()` 原先调用 `MessageBoxW(None, ...)`，弹出的无主 `#32770`
  与安装窗口同为顶层窗口，z 序会错乱，这正是「安装界面看起来永远在最上面」的来源。改为自绘
  对话框后，运行期不再创建任何 `#32770`。
- 对话框即布局：新增 `DialogState { kind, message, accept_label, dismiss_label }`、
  `DialogKind::{CloseConfirm, Notice}`（`offers_dismiss()` 让同一份布局既能提问也能提示）、
  `DialogUi { actions, text_hits, hover_regions }`，以及 `WindowAction::{DialogOk, DialogCancel}`
  与 `dialog_ok`/`dialog_cancel` 两个 action。
- 布局新能力：`value-source="dialog:message|accept|dismiss"` 读取当次提问，`visible-with="dismiss"`
  只在对话框提供第二种答案时绘制控件。
- 渲染：从 `load_layout` 抽出 `render_layout_content`（页面与对话框共用），新增
  `render_dialog_overlay`（按 `config["ui"]["dialog_layout"]` 加载，缺省
  `DEFAULT_DIALOG_LAYOUT = "layouts/msgBox.xml"`）、`translate_layout` 与遮罩
  `DIALOG_SCRIM = "66000000"`。项目没有该布局时优雅退化：不弹确认框，点关闭直接退出。
- 模态：`window_action_at`/`hover_control_at`/`text_input_at` 在对话框打开时只认对话框区域；
  `dialog_is_open()` 让 `WM_KEYDOWN` 优先把 `VK_RETURN` 当确认、`VK_ESCAPE` 当取消，排在
  「Esc 关闭窗口」分支之前。
- 窗口居中：新增 `center_window`/`monitor_work_area`/`centered_bounds`。位置取自
  `MonitorFromWindow` + `GetMonitorInfoW(rcWork)`，尺寸夹取到工作区内，取代原先的
  `GetSystemMetrics(SM_CXSCREEN/CYSCREEN)`（主屏像素、忽略多显示器/DPI/任务栏，缩放后窗口
  达到或超过屏幕时会算出 `(1440-1440)/2=0`、`(960-900)/2=30`，也就是左上角）。
  `RuntimeState.window_size` 做守卫，只在页面尺寸变化时重新居中，用户手动移动过的窗口不会被拽回。
- 拖动标题栏：`WM_LBUTTONDOWN` 转发的 `WM_NCLBUTTONDOWN` 需要屏幕坐标，原先直接传客户区坐标，
  窗口会按指针在窗口内的位置跳走；现改用 `ClientToScreen` 转换。
- 布局引擎：`container_intrinsic_size` 在测量容器跨轴尺寸时，对子元素调用了
  `cross_size_for_node(..., axis.cross_measure(), ...)` 并沿错误的轴累加 margin，等于用宽度回答
  高度的问题，`width="100%"` 的行因此被算成零高度、整行被丢弃。现拆出
  `container_intrinsic_content`（不含自身内边距的子树尺寸）与 `outer_extent_along`（子元素沿被测量
  轴的显式尺寸 → 自身内容的固有尺寸 → 0，再加 padding/margin），跨轴测量按正确方向进行。
- 对话框高度：`render_dialog_overlay` 把 `Page` 的 `height` 当最小值，新增 `dialog_intrinsic_height`
  （跳过 `is_hidden` 与 `position="absolute"` 的子元素；子元素声明百分比高度时改测其内容，否则用
  `outer_extent_along`），内容更高时卡片自动变高并在页面上重新居中。示例 `msgBox.xml` 的按钮行
  下方因此拿到 24px 留白，两条长译文（es/pt）会把卡片从 180 撑到 199。
- 导入表：新增 `ClientToScreen`、`MonitorFromWindow`、`GetMonitorInfoW`、`MONITORINFO`、
  `MONITOR_DEFAULTTONEAREST`、`SetWindowPos`、`HWND_TOP`、`SWP_NOZORDER`/`SWP_NOACTIVATE`、
  `VK_RETURN`、`VK_ESCAPE`；移除 `GetSystemMetrics` 与 `IDYES`/`MB_YESNO`/`MB_ICONQUESTION`。
- 示例 `examples/TapTap/layouts/msgBox.xml` 重写为圆角卡片布局（信息文案 + 「继续安装」/「退出安装」），
  `examples/TapTap/installer_config.json` 的 `ui` 段显式声明 `"dialog_layout": "layouts/msgBox.xml"`。
- 文档：`XML_LAYOUT_GUIDE`（新增「对话框」一节与 `dialog_ok`/`dialog_cancel`）、
  `CONFIG_REFERENCE`（新增 `ui.dialog_layout`）、`ARCHITECTURE`（提问与提示的渲染）、
  `PRODUCTION_STATUS` 与 `QUICK_START` 同步为皮肤确认框，中英双语。

- 清单同时声明两个元素：`dpiAware`（Windows 7/8/8.1 读）与 `dpiAwareness`（Windows 10 1607 起
  优先读）。后者取值 `PerMonitorV2, PerMonitor`：1607-1703 只认 `PerMonitor`，1703 及以后取第一个
  认识的值，因此每个受支持的版本都拿到它能提供的最清晰行为。项目关闭缩放时写 `unaware`，避免
  新版 Windows 又替它缩放。
- `DpiContext::for_dpi` 由 DPI 与 `DpiSettings { aware, threshold }` 推出布局比例与 `@2x` 选择；
  `DpiSettings` 与解析结果一起存进 `RuntimeState`，因此收到 DPI 变化时可以重新推导。
- 新增 `WM_DPICHANGED` 处理：`wparam` 低字是 X 轴 DPI，据此重建 `DpiContext`，调用
  `rebuild_runtime_ui` 重新排版整页，再按 Windows 建议的矩形（`lparam` 指向的 `RECT`）或居中结果
  重新放置窗口。缩放比例未变时直接返回，不做无谓重排。
- 该消息由 Windows 同步投递，运行时的测试钩子也必须用 `SendMessageW`：`PostMessageW` 会拒绝携带
  指针的消息（`0x80070487`）。
- 新增 `clamped_bounds`（把 `left`/`top` 夹进工作区，窗口大于工作区时收缩）与 `place_window`
  （`SetWindowPos` + 重算圆角区域）。`center_window` 改为复用两者，窗口形状不再只在创建时设置一次。
- `CreateRectRgn` 加入导入表，用于项目声明直角时清掉上一块区域。
- 验证钩子 `NANO_INSTALLER_TEST_DPI_CHANGE`（配合可选的 `NANO_INSTALLER_TEST_DPI_RECT`）让单显示器
  机器也能驱动真实处理函数，与既有的 `NANO_INSTALLER_TEST_DPI` 同一风格，未设置时完全不生效。
- `scripts/audit_application_manifest.ps1` 现在校验 `dpiAwareness`：缺失、模式名非法、关闭缩放却
  仍声明、或第一个模式不是 `PerMonitorV2` 都会导致构建失败。
- 新增测试：`a_display_scales_the_layout_by_its_own_dpi`（96/120/144/192/384 的换算与 `@2x` 选择、
  关闭缩放时保持基准）、`a_placed_window_is_pulled_back_inside_its_work_area`（建议位置在范围内时
  保留、越界时拉回、负坐标副屏、大于工作区时收缩）。

### 已验证

- `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`。
- `cargo test --locked --workspace`（71 个 core 测试通过、1 个忽略，12 个 GUI 测试，2 个 stub 测试）。
- `scripts/build.ps1 -Project examples\TapTap` 全量构建、ZIP/7z backend smoke test 与 Win7 PE 导入审计。
- 手工实机测试：路径框拖选高亮、单击清除选区、输入与 Backspace 生效；清理副本端到端实验确认目标目录与副本都被删除，临时脚本无残留。

- `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`。
- `cargo test --locked --workspace`（73 个 core 测试通过、1 个忽略，12 个 GUI 测试，2 个 stub 测试）。
- 管理员权限机制实验：向测试镜像注入 `requireAdministrator` 后，未管理员权限父进程调用 `CreateProcessW`
  返回 740（`ERROR_ELEVATION_REQUIRED`）；`asInvoker` 则正常启动。
- `scripts/build.ps1 -Project examples\TapTap` 全量构建、ZIP/7z backend smoke test、Win7 PE
  导入审计（含新增的 `imm32.dll`，Windows 7 自带），以及新增的清单审计。
- 复现并验证修复：同一份脚本按 cp1252 解码时，加 BOM 前尾注变成乱码、加 BOM 后完整可读；
  该版本的 release 正文尾注已重新生成并确认正常。
- 新增 `scripts/verify_release_notes.ps1`：用发布流程相同的方式（含 `GITHUB_REPOSITORY`）跑一遍
  正文生成器，再与生成器源码里解码后的尾注逐字比对。它只在 ANSI 代码页不是 UTF-8 的机器上才能
  失败，因此接在 CI 上；本机把 BOM 去掉做负向验证时，`audit_script_encoding.ps1` 如期以非零退出
  拦截，而该端到端校验在 UTF-8 环境下不报错。
- 用 Python 直读 PE 资源复核：`TapTap_Setup.exe` 与内嵌 `uninst.exe` 均声明
  `requireAdministrator` 与 `<dpiAware>true`，原始 stub 无清单；把期望级别故意写成 `asInvoker`
  时审计如期失败。
- 文档链接检查：38 个文件、138 条相对链接、0 条失效。

- `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`。
- `cargo test --locked --workspace`（81 个 core 测试通过、1 个忽略，12 个 GUI 测试，2 个 stub 测试）；
  新增回归测试覆盖对话框居中与模态、按钮动作、提示框隐藏次按钮、无对话框布局的退化、
  `centered_bounds` 的夹取，以及跨轴容器尺寸，并以示例自带的 `msgBox.xml` 端到端检查问句与两个按钮
  都被真实排版。
- 实测窗口不再是置顶：`ex=0x40000`（仅 `WS_EX_APPWINDOW`，无 `WS_EX_TOPMOST`），z 序低于
  `Shell_TrayWnd`，普通窗口可以排到它上面。
- 实测高 DPI：`NANO_INSTALLER_TEST_DPI=384` 时窗口为 `0,12,2880,1812`（2880x1800，工作区
  `0,0,2880,1824`），旧算术在同场景下得到 `0,30` 的贴左上角结果。
- 实测皮肤对话框：点击关闭按钮后枚举窗口只剩 `NanoInstallerNativeRuntime`，没有任何 `#32770`；
  `PrintWindow` 截图确认问句与「继续安装」/「退出安装」按皮肤渲染且居中。
- 实测键盘：对话框打开时 `VK_ESCAPE` 只收起对话框（窗口仍在），`VK_RETURN` 确认后销毁窗口。
- `scripts/build.ps1 -Project examples\TapTap` 全量构建、ZIP/7z backend smoke test、Win7 PE 导入
  审计与清单审计；文档链接检查 38 个文件、140 条相对链接、0 条失效。

- `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、
  `cargo test --locked --workspace`（83 个 core 测试通过、1 个忽略，12 个 GUI 测试，2 个 stub 测试）。
- 清单审计：`examples/TapTap/dist/TapTap_Setup.exe` 与内嵌卸载程序均为
  `level=requireAdministrator, dpiAware=true, dpiAwareness=PerMonitorV2, PerMonitor`。
- 实测 DPI 切换：DPI 由 192 变为 384 时窗口从 `720,462,2160,1362`（1440x900）变为
  `0,12,2880,1812`（2880x1800，工作区 `0,0,2880,1824`），即整页按新比例重新排版；
  带建议矩形 `100,50` 时窗口落在 `0,24,2880,1824`，仍完整位于工作区内。
- `PrintWindow` 截图确认 2880x1800 下界面按 2 倍比例重排，文字与图标清晰。
- 构建审计恢复全套通过：Win7 PE 导入审计、ZIP/7z backend smoke test、脚本编码审计。

- `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、
  `cargo test --locked --workspace`（84 个 core 测试通过、1 个忽略，12 个 GUI 测试，2 个 stub 测试）。
- 新增回归测试 `every_shipped_question_keeps_its_answers_inside_the_card`：遍历示例全部 11 种语言的
  `locales/*.json`，检查答案距卡片底部 ≥16px、横向在卡片内、问句不与答案重叠、卡片 ≥180 且居中。
  把 `msgBox.xml` 还原成旧版本时该测试如期失败（打印 `the answers are flush with the card bottom
  (card ends at 315, answers end at 314)`），恢复后通过。
- 实测修复后的按钮距卡片底边 24 逻辑像素；es/pt 两行译文时卡片由 180 自动增高到 199 并保持居中。
- `scripts/build.ps1` 全量构建（ZIP/7z smoke test、Win7 PE 导入审计、清单审计）；
  `scripts/verify_release_version.ps1` 23 条用例；文档链接检查 38 个文件、140 条相对链接、0 条失效。

### 未完成

- 无代码签名；未通过真实 Windows 7 SP1 虚拟机端到端实机测试。

## [2026.9.16]

安装与卸载流程已完整可用。

### 新增

- 安装与卸载全过程显示实时进度、当前步骤和完成页；完成后可以直接启动刚装好的应用。
- 重复运行安装包会按升级处理：只替换有变化的文件并清理旧版本遗留的文件，中途出错会回到安装前的状态。
- 安装时可以勾选创建桌面快捷方式、开始菜单项和开机自启动，卸载时一并清理。
- 卸载前会先关闭正在运行的产品；用户数据默认保留，取消勾选「保留用户数据」才会删除。
- 界面文案支持 11 种语言，安装与卸载的每一步提示都会跟随所选语言。
- 项目方可以用脚本自定义安装与卸载步骤；脚本出错会回滚本次改动，清理不完整时安装器会自动兜底，不留下残留。
- 界面布局支持容器嵌套、内外边距、百分比尺寸与对齐方式，进度条可按百分比显示。

### 已知限制

- 安装包尚未签名，Windows 可能提示「未知发布者」。
- 尚未在真实 Windows 7 SP1 虚拟机上完成端到端实机测试。

<!-- release-notes:end -->

### 技术细节

- 安装改为按偏移索引读取内嵌 bundle，启动不再把整个应用文件载入内存。
- 目标目录存在同一项目的先前安装时按升级处理：替换文件、清理旧版遗留文件，注册失败时
  回滚到先前版本。
- 安装按 `shortcuts.*` 与 `chkShotcut`/`chkAutoRun` 创建桌面、开始菜单快捷方式和开机
  自启动项；`autostart.*` 会先记录原值，失败时还原。
- 卸载会终止运行中的产品进程，按 manifest 清理快捷方式，并按 `uninstall.data_paths`
  删除用户数据；`chkReserveData` 未勾选保留数据时才会删除，默认保留。
- 示例 `examples/TapTap` 重新声明 `uninstall.data_paths`，卸载页补回 `chkReserveData`。
- 安装与卸载会切换到各自的进度页，实时更新进度条和步骤文案，任务结束后切到完成页；
  完成页的 `launch_app` 启动刚部署的 EXE。
- 布局引擎支持嵌套 `VBox`/`HBox`/`Content`，新增 `padding`、`margin`（含单边写法）、
  百分比尺寸、`justify-content` 与 `align-items`；`ProgressBar` 按百分比裁剪 `bar-image`。
- `value-source="status"` 让进度页显示运行时发布的 locale 键，`action="finish"` 与
  `action="launch_app"` 分别对应关闭窗口和启动已安装应用。
- 11 个 locale 补齐 `status.extracting`、`status.deploying`、`status.finishing`。
- 接入项目 Rhai 脚本：`scripts/install.rhai` 与 `scripts/uninstall.rhai` 存在时，安装与卸载
  步骤由脚本决定，原语复用内置流程的部署、回滚与 manifest 代码。脚本失败回滚本次改动；
  卸载脚本漏调 `run_tracked_uninstall` 时由库回退清理，产品不会残留。
- `set_status_key` 让脚本步骤文案走 locale，`set_status` 仍显示字面文本；11 个 locale 补齐
  `status.checking_processes`、`status.installing_uninstaller`、`status.creating_shortcuts`、
  `status.writing_registry` 与 `uninstall.status.cleaning_game_data`。
- 仓库公开后恢复 GitHub Pages 部署：重建 `.github/workflows/docs.yml`（触发分支 `main`），
  并在 `docs/` 下补齐 docsify 站点入口 `index.html`、`_sidebar.md`、`_navbar.md` 与
  `.nojekyll`；logo 走 Git LFS，checkout 因此显式开启 `lfs: true`。
- README 页头改为 logo 与产品名水平居中、垂直居中对齐（`align="texttop"`），
  并同步 `README.zh-CN.md`、`docs/README.md`、`docs/GUI.md`。

### 已验证

- `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、
  `cargo test --locked --workspace`（53 个 core 测试、12 个 GUI 测试、2 个 stub 测试）。
- `scripts/build.ps1` 全量构建、ZIP/7z backend smoke test 与 Win7 PE 导入审计。
- CLI 与 GUI 产物内嵌 16/24/32/48/64/128/256 七种尺寸图标，逐尺寸与各自 branding PNG
  缩放结果比对；三个原始 stub 无图标和版本资源。

### 未完成

- 无代码签名；未通过真实 Windows 7 SP1 虚拟机端到端实机测试。

## [2026.9.15]

本次发布的是构建工具链本身，不包含示例安装包。

### 新增

- 新增图形化构建工具（Windows 10 及以上运行），可以可视化地配置并生成安装包，不必再走命令行。
- 安装包自带解压能力，用户机器上不再需要额外安装解压工具。

### 变更

- 运行时产物收敛为一套：64 位 Windows 7 SP1 及以上，不再单独维护 Windows 10 版本。
- 安装包与卸载程序的图标、版本信息在构建时写入。

### 已知限制

- 安装包尚未签名；未在真实 Windows 7 SP1 虚拟机上实机测试。

<!-- release-notes:end -->

### 技术细节

- 目录结构由 `installer/**` 迁移到 `crates/**`，crate 名统一为 `nano-installer-*`：
  `nano-installer-core`、`nano-installer-cli`、`nano-installer-gui`、
  `nano-installer-stub-lzma`、`nano-installer-stub-zlib`、`nano-installer-uninstaller`。
- 运行时基线收敛为单一 `x86_64-win7-windows-msvc`，最低 Windows 7 SP1 x64，不再提供
  单独的 Windows 10 产物。GUI 只作为 Windows 10+ 构建工具，不进入 setup。
- 解压由外部 `tools/7za.exe` 改为内嵌：7z/LZMA 与 ZIP/Deflate 各由独立 stub 承担，
  setup 运行时不再需要外部解压工具。
- builder 为 setup 与自包含 uninstaller 注入图标和 Unicode `VERSIONINFO`；原始 stub
  保持无产品资源，由项目 `output` 配置决定生成物的资源。
- 新增 Windows 10+ 可视化构建工具 `nano-installer-gui-x64.exe`，与 CLI 复用同一
  core build/inspection API，不启动 CLI 子进程。
- 发布流程只构建工具链，不再附带示例 setup。

### 已验证

- `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、
  `cargo test --locked --workspace`。
- 用真实 ZIP 与 7z 归档验证两个 release stub 的解压结果 SHA-256。
- builder、三个 stub 以及生成的 setup 的 Win7 PE 导入审计。

### 未完成

- runtime 启动时仍会整体读入内嵌应用文件，需要改为 offset/mmap 访问。
- 无升级、覆盖安装、取消、完整进度页与故障回滚。
- 卸载只清理 manifest 内文件；无数据保留选项、快捷方式清理与进程终止。
- 尚未实现快捷方式、开机自启动、静默安装与项目 Rhai 脚本执行。
- 无代码签名；未通过真实 Windows 7 SP1 虚拟机端到端实机测试。

详见 [当前生产状态](docs/zh-CN/PRODUCTION_STATUS.md)。

