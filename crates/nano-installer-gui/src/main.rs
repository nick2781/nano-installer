#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ui;
mod updater;

use nano_installer_core::{BuildEvent, BuildRequest, BuildResult, BuildStage, ProjectSummary};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

#[cfg(test)]
const PARAM_LABEL_WIDTH: f32 = 142.0;
#[cfg(test)]
const PARAM_BROWSE_WIDTH: f32 = 88.0;

fn main() {
    if let Some(exit_code) = updater::maybe_handle_apply_update_cli() {
        std::process::exit(exit_code);
    }
    ui::run_gui();
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorkspaceTab {
    Build,
    Parameters,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UiLanguage {
    English,
    SimplifiedChinese,
}

impl UiLanguage {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::SimplifiedChinese => "简体中文",
        }
    }
}

fn detect_language() -> UiLanguage {
    let locale = windows_ui_locale().unwrap_or_else(|| {
        std::env::var("LANG")
            .or_else(|_| std::env::var("LC_ALL"))
            .unwrap_or_default()
    });
    let locale = locale.to_ascii_lowercase();
    if locale.starts_with("zh") {
        UiLanguage::SimplifiedChinese
    } else {
        UiLanguage::English
    }
}

#[cfg(windows)]
fn windows_ui_locale() -> Option<String> {
    const LOCALE_NAME_MAX_LENGTH: usize = 85;
    let mut locale = [0u16; LOCALE_NAME_MAX_LENGTH];
    let length = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut locale) };
    if length <= 1 {
        return None;
    }
    Some(String::from_utf16_lossy(&locale[..length as usize - 1]))
}

#[cfg(not(windows))]
fn windows_ui_locale() -> Option<String> {
    None
}

fn tr(language: UiLanguage, key: &str) -> &str {
    match language {
        UiLanguage::English => match key {
            "file" => "File",
            "build" => "Build",
            "view" => "View",
            "help" => "Help",
            "open_project" => "Open project",
            "open_project_menu" => "Open project...",
            "browse" => "Browse...",
            "dialog_project" => "Select installer project",
            "dialog_output" => "Select setup output",
            "dialog_stub" => "Select native stub directory",
            "dialog_log" => "Save build log",
            "open_config" => "Open config",
            "open_output" => "Open output",
            "refresh" => "Refresh",
            "refresh_project" => "Refresh project",
            "build_setup" => "Build setup",
            "build_log" => "Build log",
            "retry" => "Retry",
            "retry_last" => "Retry last build",
            "clear" => "Clear",
            "copy_all" => "Copy all",
            "save_log" => "Save log...",
            "exit" => "Exit",
            "workspace" => "Build workspace",
            "parameters" => "Parameters",
            "project" => "Project",
            "project_name" => "Project name",
            "version" => "Version",
            "file_version" => "File version",
            "locale" => "Locale",
            "payload" => "Payload",
            "payload_size" => "Payload size",
            "runtime" => "Runtime",
            "icon" => "Icon",
            "no_warnings" => "No asset warnings",
            "warnings" => "Warnings",
            "no_project" => "Choose a project to inspect its configuration.",
            "open_config_file" => "Open installer_config.json",
            "workspace_intro" => "Inspect the project and build the setup.",
            "output" => "Output",
            "not_configured" => "Not configured",
            "custom" => "custom",
            "no_messages" => "No build messages yet.",
            "after_build" => "After build",
            "reveal_after_build" => "Open Explorer and select the generated setup",
            "command_preview" => "Command preview",
            "project_directory" => "Project directory",
            "output_executable" => "Output executable",
            "stub_directory" => "Native stub directory",
            "reset_output" => "Reset output",
            "automatic_stub" => "Use automatic stub search",
            "params_ready" => "Parameters are ready",
            "ready" => "Ready",
            "project_valid" => "Project is valid",
            "validation_failed" => "Validation failed",
            "project_not_ready" => "Project is not ready",
            "refresh_required" => "Refresh required",
            "params_attention" => "Build parameters need attention",
            "build_started" => "Build started",
            "retrying" => "Retrying last build",
            "build_complete" => "Build complete",
            "build_failed_retry" => "Build failed; Retry is available",
            "stage_validating" => "Validating project",
            "stage_stub" => "Selecting runtime stub",
            "stage_packing" => "Packing project resources",
            "stage_resources" => "Writing icon and version resources",
            "stage_packaging" => "Wrapping the setup in an installer package",
            "native_builder" => "Windows Setup Builder",
            "no_project_selected" => "No project selected",
            "language" => "Language",
            "project_prefix" => "Project",
            "build_blocked" => "Build blocked",
            "windows_executable" => "Windows executable",
            "text_file" => "Text file",
            "output_empty" => "Output executable path is empty",
            "output_extension" => "Output path must use the .exe extension",
            "installer_package" => "Installer package",
            "package_installer" => "Also write the installer package an estate deploys",
            "package_empty" => "Installer package path is empty",
            "package_extension" => "Installer package path must use the .msi extension",
            "package_size" => "package",
            "tip_package" => {
                "Wrap the finished setup in the .msi an estate deploys through Windows Installer; the project has to support a windowless run"
            }
            "stub_missing" => "Stub directory does not exist",
            "tip_open_project" => "Choose a directory containing installer_config.json",
            "tip_refresh" => "Re-read project configuration, layouts, assets, and payload metadata",
            "tip_retry" => "Run the last failed build with the same parameters",
            "tip_open_output" => "Open Explorer and select the generated setup",
            "tip_reset_output" => "Restore the output path from the project configuration",
            "setup_size" => "Setup",
            "bundle_size" => "bundle",
            "validation" => "Validation",
            "configuration_valid" => "Last inspection passed",
            "last_inspected" => "Inspected at",
            "build_warnings" => "Build warnings",
            "versions_locale" => "Versions and locale",
            "setup_locale" => "Setup locale",
            "package_inputs" => "Package inputs",
            "payload_file" => "Payload file",
            "archive_format" => "Format",
            "setup_stub" => "Setup stub",
            "setup_icon" => "Setup icon",
            "uninstaller_file" => "Uninstaller",
            "uninstaller_icon" => "Uninstall icon",
            "requires_admin" => "Administrator rights",
            "requires_admin_yes" => "Requested on start",
            "requires_admin_no" => "Not requested",
            "install_defaults" => "Installation",
            "default_install_path" => "Default folder",
            "ui_renderer" => "UI renderer",
            "layout_format" => "Layout format",
            "ui_theme" => "Theme",
            "renderer_gpui" => "GPUI Kit",
            "renderer_win32" => "Win32",
            "layout_json" => "Declarative JSON",
            "layout_xml" => "XML",
            "layout_mixed" => "JSON + XML",
            "theme_system" => "System",
            "theme_light" => "Light",
            "theme_dark" => "Dark",
            "hero_subtitle" => {
                "Inspect declarative JSON or XML projects and package standalone Windows installers."
            }
            "open_parameters" => "Parameters",
            "quick_examples" => "Quick start examples",
            "workflow_step_1_title" => "1. Open project",
            "workflow_step_1_desc" => "Pick a folder with installer_config.json.",
            "workflow_step_2_title" => "2. Inspect assets",
            "workflow_step_2_desc" => "Validate layouts, locales, icons, and payload.",
            "workflow_step_3_title" => "3. Build setup",
            "workflow_step_3_desc" => "Package a single-file .exe with icon & version info.",
            "section_runtime_ui" => "RUNTIME & UI",
            "section_package" => "PACKAGE",
            "section_paths" => "Paths & Output",
            "section_distribution" => "Distribution & Behavior",
            "ready_to_build_hint" => "Ready to build. Click Build setup to start.",
            "log_lines" => "lines",
            "copy_command" => "Copy command",
            "documentation" => "Documentation",
            "toggle_theme" => "Toggle Light / Dark theme",
            "quit_app" => "Quit Nano Installer",
            "switch_project" => "Switch project",
            "build_complete_title" => "Build succeeded",
            "output_target" => "Target output",
            "edit" => "Edit",
            "window" => "Window",
            "theme" => "Theme",
            "undo" => "Undo",
            "redo" => "Redo",
            "cut" => "Cut",
            "copy" => "Copy",
            "paste" => "Paste",
            "select_all" => "Select All",
            "close_window" => "Close Window",
            "minimize_window" => "Minimize",
            "toggle_fullscreen" => "Toggle Full Screen",
            "hide_app" => "Hide Nano Installer",
            "hide_others" => "Hide Others",
            "settings" => "Settings...",
            "section_build_control" => "BUILD CONTROL",
            "theme_midnight" => "Midnight",
            "theme_onyx" => "Onyx",
            "theme_nord" => "Nord",
            "theme_clean" => "Clean",
            "theme_paper" => "Paper",
            "theme_prefix" => "Theme",
            "about_app" => "About Nano Installer",
            "about_tagline" => "Visual desktop builder for single-file Windows installers",
            "check_for_updates" => "Check for Updates…",
            "checking_updates" => "Checking GitHub Releases…",
            "up_to_date" => "You're up to date",
            "update_available" => "Update available",
            "update_check_failed" => "Could not check for updates right now",
            "check_again" => "Check again",
            "view_releases" => "View Releases",
            "download_release" => "Download Release",
            "download_and_update" => "Download & Update",
            "downloading_update" => "Downloading update…",
            "verifying_update" => "Verifying SHA-256 & package integrity…",
            "update_ready_title" => "Update verified and ready",
            "install_and_restart" => "Install & Restart",
            "blocker_not_in_app_bundle" => {
                "Open Nano Installer.app to install updates in-app, or download from Releases."
            }
            "blocker_asset_missing" => {
                "This release does not include a matching package for this platform yet."
            }
            "blocker_target_not_writable" => {
                "The application folder is not writable; download the release manually."
            }
            "blocker_unsupported_platform" => {
                "In-app self-update is available on macOS and Windows."
            }
            "current_version" => "Version",
            "latest_version" => "Latest",
            "services" => "Services",
            "show_all" => "Show All",
            "keyboard_shortcuts" => "Keyboard Shortcuts",
            "shortcuts_project" => "Project & Build",
            "shortcuts_navigation" => "Navigation & View",
            "shortcuts_window" => "Window & App",
            "cycle_theme" => "Cycle Theme",
            _ => key,
        },
        UiLanguage::SimplifiedChinese => match key {
            "file" => "文件",
            "build" => "构建",
            "view" => "视图",
            "help" => "帮助",
            "open_project" => "打开项目",
            "open_project_menu" => "打开项目...",
            "browse" => "浏览...",
            "dialog_project" => "选择安装项目",
            "dialog_output" => "选择安装包输出位置",
            "dialog_stub" => "选择 native stub 目录",
            "dialog_log" => "保存构建日志",
            "open_config" => "打开配置",
            "open_output" => "打开产物",
            "refresh" => "刷新",
            "refresh_project" => "刷新项目",
            "build_setup" => "构建安装包",
            "build_log" => "构建日志",
            "retry" => "重试",
            "retry_last" => "重试上次构建",
            "clear" => "清空",
            "copy_all" => "复制全部",
            "save_log" => "保存日志...",
            "exit" => "退出",
            "workspace" => "构建工作区",
            "parameters" => "参数设置",
            "project" => "项目",
            "project_name" => "项目名称",
            "version" => "版本",
            "file_version" => "文件版本",
            "locale" => "语言",
            "payload" => "Payload",
            "payload_size" => "Payload 大小",
            "runtime" => "运行时",
            "icon" => "图标",
            "no_warnings" => "资源检查通过",
            "warnings" => "警告",
            "no_project" => "选择项目后查看配置检查结果。",
            "open_config_file" => "打开 installer_config.json",
            "workspace_intro" => "检查项目并构建安装包。",
            "output" => "输出",
            "not_configured" => "未配置",
            "custom" => "自定义",
            "no_messages" => "还没有构建消息。",
            "after_build" => "构建完成后",
            "reveal_after_build" => "在资源管理器中选中生成的安装包",
            "command_preview" => "命令预览",
            "project_directory" => "项目目录",
            "output_executable" => "输出程序",
            "stub_directory" => "Native stub 目录",
            "reset_output" => "恢复默认输出",
            "automatic_stub" => "使用自动 stub 搜索",
            "params_ready" => "参数已就绪",
            "ready" => "就绪",
            "project_valid" => "项目有效",
            "validation_failed" => "校验失败",
            "project_not_ready" => "项目未就绪",
            "refresh_required" => "需要刷新",
            "params_attention" => "请检查构建参数",
            "build_started" => "开始构建",
            "retrying" => "正在重试上次构建",
            "build_complete" => "构建完成",
            "build_failed_retry" => "构建失败，可重试",
            "stage_validating" => "正在校验项目",
            "stage_stub" => "正在选择运行时 stub",
            "stage_packing" => "正在打包项目资源",
            "stage_resources" => "正在写入图标和版本资源",
            "stage_packaging" => "正在把安装包封装成 MSI 安装包",
            "native_builder" => "Windows 安装包构建器",
            "no_project_selected" => "未选择项目",
            "language" => "界面语言",
            "project_prefix" => "项目",
            "build_blocked" => "构建已阻止",
            "windows_executable" => "Windows 程序",
            "text_file" => "文本文件",
            "output_empty" => "输出程序路径不能为空",
            "output_extension" => "输出路径必须使用 .exe 扩展名",
            "installer_package" => "MSI 安装包",
            "package_installer" => "同时写出企业分发用的 MSI 安装包",
            "package_empty" => "MSI 安装包路径不能为空",
            "package_extension" => "MSI 安装包路径必须使用 .msi 扩展名",
            "package_size" => "MSI 包",
            "tip_package" => {
                "把做完的安装包封成企业按 Windows Installer 分发的 .msi；工程需要支持无窗口运行"
            }
            "stub_missing" => "Stub 目录不存在",
            "tip_open_project" => "选择包含 installer_config.json 的目录",
            "tip_refresh" => "重新读取项目配置、布局、资源和 payload 信息",
            "tip_retry" => "使用与上次失败构建完全相同的参数重试",
            "tip_open_output" => "在资源管理器中选中生成的安装包",
            "tip_reset_output" => "恢复项目配置中的默认输出路径",
            "setup_size" => "安装包",
            "bundle_size" => "资源包",
            "validation" => "配置检查",
            "configuration_valid" => "上次校验通过",
            "last_inspected" => "校验时间",
            "build_warnings" => "构建警告",
            "versions_locale" => "版本与语言",
            "setup_locale" => "安装包语言",
            "package_inputs" => "打包资源",
            "payload_file" => "Payload 文件",
            "archive_format" => "归档格式",
            "setup_stub" => "安装 Stub",
            "setup_icon" => "安装图标",
            "uninstaller_file" => "卸载程序",
            "uninstaller_icon" => "卸载图标",
            "requires_admin" => "管理员权限",
            "requires_admin_yes" => "启动时申请",
            "requires_admin_no" => "不申请",
            "install_defaults" => "安装配置",
            "default_install_path" => "默认目录",
            "ui_renderer" => "界面引擎",
            "layout_format" => "布局格式",
            "ui_theme" => "主题",
            "renderer_gpui" => "GPUI Kit",
            "renderer_win32" => "Win32",
            "layout_json" => "声明式 JSON",
            "layout_xml" => "XML",
            "layout_mixed" => "JSON + XML",
            "theme_system" => "跟随系统",
            "theme_light" => "浅色",
            "theme_dark" => "深色",
            "hero_subtitle" => "检查声明式 JSON 或 XML 安装工程，一键构建单文件 Windows 安装包。",
            "open_parameters" => "构建参数",
            "quick_examples" => "快速体验示例工程",
            "workflow_step_1_title" => "1. 打开工程",
            "workflow_step_1_desc" => "选择包含 installer_config.json 的目录。",
            "workflow_step_2_title" => "2. 自动校验",
            "workflow_step_2_desc" => "自动检查布局、多语言、图标与 Payload。",
            "workflow_step_3_title" => "3. 构建安装包",
            "workflow_step_3_desc" => "打包单文件 .exe 并写入图标与版本资源。",
            "section_runtime_ui" => "运行时与界面",
            "section_package" => "打包产物",
            "section_paths" => "路径与输出",
            "section_distribution" => "分发与构建后行为",
            "ready_to_build_hint" => "已就绪，点击「构建安装包」开始打包。",
            "log_lines" => "行",
            "copy_command" => "复制命令",
            "documentation" => "在线文档",
            "toggle_theme" => "切换浅色 / 深色主题",
            "quit_app" => "退出 Nano Installer",
            "switch_project" => "切换项目",
            "build_complete_title" => "构建成功",
            "output_target" => "输出目标",
            "edit" => "编辑",
            "window" => "窗口",
            "theme" => "主题配色",
            "undo" => "撤销",
            "redo" => "重做",
            "cut" => "剪切",
            "copy" => "复制",
            "paste" => "粘贴",
            "select_all" => "全选",
            "close_window" => "关闭窗口",
            "minimize_window" => "最小化",
            "toggle_fullscreen" => "切换全屏",
            "hide_app" => "隐藏 Nano Installer",
            "hide_others" => "隐藏其他",
            "settings" => "参数设置...",
            "section_build_control" => "构建控制",
            "theme_midnight" => "深夜",
            "theme_onyx" => "曜黑",
            "theme_nord" => "北欧",
            "theme_clean" => "素白",
            "theme_paper" => "暖纸",
            "theme_prefix" => "配色",
            "about_app" => "关于 Nano Installer",
            "about_tagline" => "轻量级单文件 Windows 安装包可视化构建工具",
            "check_for_updates" => "检查更新…",
            "checking_updates" => "正在检查 GitHub Releases…",
            "up_to_date" => "已是最新版本",
            "update_available" => "发现新版本",
            "update_check_failed" => "暂时无法获取更新信息",
            "check_again" => "重新检查",
            "view_releases" => "查看发布页",
            "download_release" => "前往下载",
            "download_and_update" => "下载并更新",
            "downloading_update" => "正在下载更新包…",
            "verifying_update" => "正在校验 SHA-256 与安装包完整性…",
            "update_ready_title" => "校验通过，已准备就绪",
            "install_and_restart" => "安装并重启",
            "blocker_not_in_app_bundle" => {
                "请从 Nano Installer.app 启动以支持应用内更新，或前往发布页手动下载。"
            }
            "blocker_asset_missing" => "该版本尚未附带适配当前平台的安装包。",
            "blocker_target_not_writable" => "当前安装目录不可写，请前往发布页手动更新。",
            "blocker_unsupported_platform" => "应用内自更新目前支持 macOS 与 Windows。",
            "current_version" => "当前版本",
            "latest_version" => "最新版本",
            "services" => "服务",
            "show_all" => "全部显示",
            "keyboard_shortcuts" => "快捷键列表",
            "shortcuts_project" => "项目与构建",
            "shortcuts_navigation" => "视图与主题",
            "shortcuts_window" => "窗口与应用",
            "cycle_theme" => "切换主题配色",
            _ => key,
        },
    }
}

fn log_text(key: &str) -> &str {
    tr(UiLanguage::English, key)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StatusTone {
    Neutral,
    Working,
    Success,
    Warning,
    Error,
}

pub(crate) struct BuilderApp {
    pub(crate) project_dir: String,
    pub(crate) output_path: String,
    pub(crate) stub_directory: String,
    pub(crate) output_custom: bool,
    /// Whether this build also writes the installer package an estate deploys.
    pub(crate) package_wanted: bool,
    /// Where that package goes, which follows the setup until it is typed over.
    pub(crate) package_path: String,
    pub(crate) package_custom: bool,
    pub(crate) project_dirty: bool,
    pub(crate) reveal_after_build: bool,
    pub(crate) tab: WorkspaceTab,
    pub(crate) language: UiLanguage,
    pub(crate) summary: Option<ProjectSummary>,
    pub(crate) last_inspected: Option<String>,
    pub(crate) validation_error: Option<String>,
    pub(crate) building: bool,
    pub(crate) progress: f32,
    pub(crate) status: String,
    pub(crate) status_tone: StatusTone,
    pub(crate) logs: Vec<String>,
    pub(crate) result: Option<BuildResult>,
    last_request: Option<BuildRequest>,
    pub(crate) last_build_failed: bool,
    receiver: Option<Receiver<WorkerMessage>>,
}

enum WorkerMessage {
    Progress(BuildEvent),
    Finished(Box<Result<BuildResult, String>>),
}

impl BuilderApp {
    pub(crate) fn new() -> Self {
        let stub_directory = std::env::var("NANO_INSTALLER_NATIVE_STUB_DIR").unwrap_or_default();
        let language = detect_language();
        Self {
            project_dir: String::new(),
            output_path: String::new(),
            stub_directory,
            output_custom: false,
            package_wanted: false,
            package_path: String::new(),
            package_custom: false,
            project_dirty: false,
            reveal_after_build: true,
            tab: WorkspaceTab::Build,
            language,
            summary: None,
            last_inspected: None,
            validation_error: None,
            building: false,
            progress: 0.0,
            status: tr(language, "ready").to_string(),
            status_tone: StatusTone::Neutral,
            logs: Vec::new(),
            result: None,
            last_request: None,
            last_build_failed: false,
            receiver: None,
        }
    }

    pub(crate) fn text<'a>(&self, key: &'a str) -> &'a str {
        tr(self.language, key)
    }

    pub(crate) fn sync_language_status(&mut self) {
        let key = if self.building {
            if self.progress >= stage_progress(BuildStage::WritingResources) {
                "stage_resources"
            } else if self.progress >= stage_progress(BuildStage::Packing) {
                "stage_packing"
            } else if self.progress >= stage_progress(BuildStage::SelectingStub) {
                "stage_stub"
            } else {
                "stage_validating"
            }
        } else if self.last_build_failed {
            "build_failed_retry"
        } else if self.project_dirty {
            "refresh_required"
        } else if self.result.is_some() {
            "build_complete"
        } else if self.validation_error.is_some() {
            "validation_failed"
        } else if self.summary.is_some() {
            "project_valid"
        } else {
            "ready"
        };
        self.status = self.text(key).to_string();
    }

    /// Keeps the package path beside the setup path while it is the setup's own.
    ///
    /// An estate deploys the package, and it is usually written next to the
    /// setup it wraps with the same name, so the field follows the setup until
    /// the user names a package of their own.
    pub(crate) fn follow_package_path(&mut self) {
        if !self.package_custom {
            self.package_path = package_path_for(&self.output_path);
        }
    }

    pub(crate) fn validate_project(&mut self) {
        if self.building {
            return;
        }
        self.result = None;
        self.last_build_failed = false;
        let project = PathBuf::from(self.project_dir.trim());
        let replace_output = should_replace_output(
            self.summary
                .as_ref()
                .map(|summary| summary.project_dir.as_path()),
            &project,
            &self.output_path,
        );
        match nano_installer_core::inspect_project(&project) {
            Ok(summary) => {
                if replace_output {
                    self.output_path = summary.output_path.display().to_string();
                    self.output_custom = false;
                    // A package named for the project that was open is not a
                    // package for this one, so the field follows the new setup.
                    self.package_custom = false;
                    self.follow_package_path();
                }
                self.summary = Some(summary.clone());
                self.last_inspected = Some(inspection_time());
                self.validation_error = None;
                self.project_dirty = false;
                self.set_status(self.text("project_valid"), StatusTone::Success);
                self.append_log(format!("Project inspection passed: {}", project.display()));
                for warning in summary.warnings {
                    self.append_log(format!("Warning: {warning}"));
                }
            }
            Err(error) => {
                self.summary = None;
                self.last_inspected = None;
                self.validation_error = Some(format!("{error:#}"));
                self.set_status(self.text("validation_failed"), StatusTone::Error);
                self.append_log(format!("Validation failed: {error:#}"));
            }
        }
    }

    fn make_request(&self) -> Result<BuildRequest, String> {
        if self.summary.is_none() || self.project_dirty {
            return Err(self.text("refresh_required").to_string());
        }
        if let Some(error) = self.parameter_error() {
            return Err(error);
        }
        let mut request = BuildRequest::new(PathBuf::from(self.project_dir.trim()));
        if !self.output_path.trim().is_empty() {
            request.output = Some(PathBuf::from(self.output_path.trim()));
        }
        if self.package_wanted && !self.package_path.trim().is_empty() {
            request.msi = Some(PathBuf::from(self.package_path.trim()));
        }
        if !self.stub_directory.trim().is_empty() {
            request.stub_directory = Some(PathBuf::from(self.stub_directory.trim()));
        }
        Ok(request)
    }

    pub(crate) fn start_build(&mut self) {
        if self.summary.is_none() || self.project_dirty {
            self.validate_project();
        }
        if self.summary.is_none() || self.building {
            return;
        }
        let request = match self.make_request() {
            Ok(request) => request,
            Err(error) => {
                self.validation_error = Some(error.clone());
                self.set_status(self.text("params_attention"), StatusTone::Error);
                let log_error = if self.summary.is_none() || self.project_dirty {
                    log_text("refresh_required").to_string()
                } else {
                    self.parameter_error_for(UiLanguage::English)
                        .unwrap_or(error)
                };
                self.append_log(format!("{}: {log_error}", log_text("build_blocked")));
                return;
            }
        };
        self.launch_build(request, "build_started");
    }

    pub(crate) fn retry_build(&mut self) {
        let Some(request) = self.last_request.clone() else {
            return;
        };
        if !self.last_build_failed || self.building {
            return;
        }
        self.launch_build(request, "retrying");
    }

    fn launch_build(&mut self, request: BuildRequest, status_key: &str) {
        let (sender, receiver) = mpsc::channel();
        let worker_request = request.clone();
        std::thread::spawn(move || {
            let progress_sender = sender.clone();
            let result =
                nano_installer_core::build_project_with_progress(worker_request, |event| {
                    let _ = progress_sender.send(WorkerMessage::Progress(event));
                })
                .map_err(|error| format!("{error:#}"));
            let _ = sender.send(WorkerMessage::Finished(Box::new(result)));
        });
        self.last_request = Some(request);
        self.receiver = Some(receiver);
        self.building = true;
        self.progress = 0.05;
        self.result = None;
        self.validation_error = None;
        self.last_build_failed = false;
        self.set_status(self.text(status_key), StatusTone::Working);
        self.append_log(log_text(status_key).to_string());
    }

    pub(crate) fn poll_worker(&mut self) {
        let messages = self
            .receiver
            .as_ref()
            .map(|receiver| receiver.try_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for message in messages {
            match message {
                WorkerMessage::Progress(event) => {
                    self.progress = self.progress.max(stage_progress(event.stage));
                    self.set_status(
                        stage_status(self.language, event.stage),
                        StatusTone::Working,
                    );
                    self.append_log(event.message);
                }
                WorkerMessage::Finished(result) => {
                    self.building = false;
                    self.receiver = None;
                    match *result {
                        Ok(result) => {
                            self.progress = 1.0;
                            self.set_status(self.text("build_complete"), StatusTone::Success);
                            self.append_log(format!(
                                "Output: {} ({})",
                                result.summary.output_path.display(),
                                format_bytes(result.output_size)
                            ));
                            if let Some(package) = &result.msi {
                                self.append_log(format!(
                                    "Installer package: {} ({})",
                                    package.output_path.display(),
                                    format_bytes(package.output_size)
                                ));
                            }
                            self.result = Some(result);
                            if self.reveal_after_build {
                                self.reveal_output();
                            }
                        }
                        Err(error) => {
                            self.progress = 0.0;
                            self.last_build_failed = true;
                            self.validation_error = Some(error.clone());
                            self.set_status(self.text("build_failed_retry"), StatusTone::Error);
                            self.append_log(format!("Error: {error}"));
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn apply_project_path(&mut self, path: &Path) {
        self.project_dir = path.display().to_string();
        self.project_dirty = true;
        self.validate_project();
    }

    pub(crate) fn apply_output_path(&mut self, path: &Path) {
        self.output_path = path.display().to_string();
        self.output_custom = true;
        self.result = None;
        self.follow_package_path();
    }

    pub(crate) fn apply_stub_directory(&mut self, path: &Path) {
        self.stub_directory = path.display().to_string();
        self.result = None;
    }

    pub(crate) fn reveal_output(&mut self) {
        let Some(result) = &self.result else {
            return;
        };
        let output = &result.summary.output_path;
        let launched = reveal_in_file_manager(output);
        match launched {
            Ok(_) => self.append_log("Opened output location".to_string()),
            Err(error) => self.append_log(format!("Failed to open output location: {error}")),
        }
    }

    pub(crate) fn open_project_config(&mut self) {
        let config = PathBuf::from(self.project_dir.trim()).join("installer_config.json");
        match open_in_default_app(&config) {
            Ok(_) => self.append_log("Opened installer_config.json".to_string()),
            Err(error) => self.append_log(format!("Failed to open project config: {error}")),
        }
    }

    pub(crate) fn write_log_to_path(&mut self, path: &Path) {
        match std::fs::write(path, self.logs.join("\r\n")) {
            Ok(()) => self.append_log(format!("Saved build log to {}", path.display())),
            Err(error) => self.append_log(format!("Failed to save build log: {error}")),
        }
    }

    fn append_log(&mut self, line: String) {
        const MAX_LOG_LINES: usize = 2_000;
        self.logs.push(format!("{} {line}", log_timestamp()));
        if self.logs.len() > MAX_LOG_LINES {
            let remove = self.logs.len() - MAX_LOG_LINES;
            self.logs.drain(0..remove);
        }
    }

    pub(crate) fn parameter_error(&self) -> Option<String> {
        self.parameter_error_for(self.language)
    }

    fn parameter_error_for(&self, language: UiLanguage) -> Option<String> {
        if self.output_path.trim().is_empty() {
            return Some(tr(language, "output_empty").to_string());
        }
        if Path::new(self.output_path.trim())
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| !extension.eq_ignore_ascii_case("exe"))
            .unwrap_or(true)
        {
            return Some(tr(language, "output_extension").to_string());
        }
        if self.package_wanted {
            if self.package_path.trim().is_empty() {
                return Some(tr(language, "package_empty").to_string());
            }
            if Path::new(self.package_path.trim())
                .extension()
                .and_then(|extension| extension.to_str())
                .map(|extension| !extension.eq_ignore_ascii_case("msi"))
                .unwrap_or(true)
            {
                return Some(tr(language, "package_extension").to_string());
            }
        }
        if !self.stub_directory.trim().is_empty() && !Path::new(self.stub_directory.trim()).is_dir()
        {
            return Some(tr(language, "stub_missing").to_string());
        }
        None
    }

    pub(crate) fn command_preview(&self) -> String {
        let mut command = format!(
            "nano-installer-native-x64.exe build --project {} --output {}",
            quote_arg(self.project_dir.trim()),
            quote_arg(self.output_path.trim())
        );
        if self.package_wanted && !self.package_path.trim().is_empty() {
            command.push_str(" --msi ");
            command.push_str(&quote_arg(self.package_path.trim()));
        }
        if !self.stub_directory.trim().is_empty() {
            command.push_str(" --stubs ");
            command.push_str(&quote_arg(self.stub_directory.trim()));
        }
        command
    }

    pub(crate) fn set_status(&mut self, status: impl Into<String>, tone: StatusTone) {
        self.status = status.into();
        self.status_tone = tone;
    }
}

fn reveal_in_file_manager(path: &Path) -> std::io::Result<std::process::Child> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(format!("/select,{}", path.display()))
            .spawn()
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn()
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let dir = path.parent().unwrap_or(path);
        std::process::Command::new("xdg-open").arg(dir).spawn()
    }
}

fn open_in_default_app(path: &Path) -> std::io::Result<std::process::Child> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe").arg(path).spawn()
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn()
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open").arg(path).spawn()
    }
}

fn local_time_parts() -> (u16, u16, u16, u16, u16, u16, u16) {
    #[cfg(windows)]
    {
        let time = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        (
            time.wYear,
            time.wMonth,
            time.wDay,
            time.wHour,
            time.wMinute,
            time.wSecond,
            time.wMilliseconds,
        )
    }
    #[cfg(unix)]
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let secs = now.as_secs() as libc::time_t;
        let millis = (now.subsec_millis()) as u16;
        let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
        let ok = unsafe { !libc::localtime_r(&secs, tm.as_mut_ptr()).is_null() };
        if ok {
            let tm = unsafe { tm.assume_init() };
            (
                (tm.tm_year + 1900) as u16,
                (tm.tm_mon + 1) as u16,
                tm.tm_mday as u16,
                tm.tm_hour as u16,
                tm.tm_min as u16,
                tm.tm_sec as u16,
                millis,
            )
        } else {
            (1970, 1, 1, 0, 0, 0, millis)
        }
    }
}

fn log_timestamp() -> String {
    let (year, month, day, hour, minute, second, millisecond) = local_time_parts();
    format_log_timestamp(year, month, day, hour, minute, second, millisecond)
}

fn inspection_time() -> String {
    let (year, month, day, hour, minute, _, _) = local_time_parts();
    format_inspection_time(year, month, day, hour, minute)
}

fn format_inspection_time(year: u16, month: u16, day: u16, hour: u16, minute: u16) -> String {
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

fn format_log_timestamp(
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    millisecond: u16,
) -> String {
    format!("[{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{millisecond:03}]")
}

#[cfg(test)]
fn parameter_field_width(available: f32, item_spacing: f32) -> f32 {
    (available - PARAM_LABEL_WIDTH - PARAM_BROWSE_WIDTH - 2.0 * item_spacing).max(120.0)
}

pub(crate) fn file_label<'a>(path: &'a Path, fallback: &'a str) -> &'a str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(fallback)
}

pub(crate) fn compact_path(path: &Path, tail_components: usize) -> String {
    let full = path.display().to_string();
    if full.chars().count() <= 24 {
        return full;
    }

    // Handle Windows drive paths (e.g. `D:\a\b\c`) on all host platforms.
    let bytes = full.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        let prefix = &full[..2];
        let names = full[3..]
            .split(['\\', '/'])
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        if names.is_empty() {
            return full;
        }
        let tail = names
            .iter()
            .rev()
            .take(tail_components)
            .rev()
            .copied()
            .collect::<Vec<_>>()
            .join("\\");
        return format!("{prefix}\\...\\{tail}");
    }

    // Handle POSIX absolute paths (e.g. `/Users/nick/work/project`).
    if let Some(rest) = full.strip_prefix('/') {
        let names = rest
            .split('/')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        if names.len() <= tail_components {
            return full;
        }
        let tail = names
            .iter()
            .rev()
            .take(tail_components)
            .rev()
            .copied()
            .collect::<Vec<_>>()
            .join("/");
        return format!("/.../{tail}");
    }

    full
}

/// The package path that belongs to a setup path.
///
/// The installer's own extension on the setup's own name, in the same directory:
/// a project that writes `dist\PrismStudio_Setup.exe` writes `dist\PrismStudio_Setup.msi`
/// beside it until the user names another file.
pub(crate) fn package_path_for(output: &str) -> String {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    Path::new(trimmed)
        .with_extension("msi")
        .display()
        .to_string()
}

fn stage_progress(stage: BuildStage) -> f32 {
    match stage {
        BuildStage::Validating => 0.12,
        BuildStage::SelectingStub => 0.28,
        BuildStage::Packing => 0.52,
        BuildStage::WritingResources => 0.82,
        BuildStage::Packaging => 0.92,
        BuildStage::Complete => 1.0,
    }
}

fn stage_status(language: UiLanguage, stage: BuildStage) -> &'static str {
    match stage {
        BuildStage::Validating => tr(language, "stage_validating"),
        BuildStage::SelectingStub => tr(language, "stage_stub"),
        BuildStage::Packing => tr(language, "stage_packing"),
        BuildStage::WritingResources => tr(language, "stage_resources"),
        BuildStage::Packaging => tr(language, "stage_packaging"),
        BuildStage::Complete => tr(language, "build_complete"),
    }
}

fn should_replace_output(validated: Option<&Path>, project: &Path, output: &str) -> bool {
    validated.is_none_or(|validated| validated != project) || output.trim().is_empty()
}

fn quote_arg(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\\\""))
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * KIB;
    const GIB: f64 = 1024.0 * MIB;
    let bytes = bytes as f64;
    if bytes >= GIB {
        format!("{:.2} GiB", bytes / GIB)
    } else if bytes >= MIB {
        format!("{:.2} MiB", bytes / MIB)
    } else if bytes >= KIB {
        format!("{:.1} KiB", bytes / KIB)
    } else {
        format!("{bytes:.0} B")
    }
}

#[cfg(test)]
mod tests {
    use super::ui::{
        app_key_bindings, build_ui_snapshot, configure_menu, highlight_log, tool_icon,
    };
    use super::{
        BuilderApp, StatusTone, UiLanguage, WorkerMessage, WorkspaceTab, compact_path,
        format_bytes, format_inspection_time, format_log_timestamp, log_text,
        parameter_field_width, quote_arg, should_replace_output, stage_progress, tr,
    };
    use nano_installer_core::{BuildEvent, BuildRequest, BuildResult, BuildStage};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn formats_gui_sizes() {
        assert_eq!(format_bytes(1024), "1.0 KiB");
        assert_eq!(format_bytes(1024 * 1024), "1.00 MiB");
    }

    #[test]
    fn build_progress_is_monotonic() {
        let stages = [
            BuildStage::Validating,
            BuildStage::SelectingStub,
            BuildStage::Packing,
            BuildStage::WritingResources,
            BuildStage::Packaging,
            BuildStage::Complete,
        ];
        assert!(
            stages
                .windows(2)
                .all(|pair| stage_progress(pair[0]) < stage_progress(pair[1]))
        );
    }

    #[test]
    fn validation_preserves_custom_output_for_same_project() {
        let project = std::path::Path::new("C:\\project");
        assert!(!should_replace_output(
            Some(project),
            project,
            "C:\\custom\\setup.exe"
        ));
        assert!(should_replace_output(Some(project), project, ""));
        assert!(should_replace_output(
            Some(project),
            std::path::Path::new("C:\\other"),
            "C:\\custom\\setup.exe"
        ));
    }

    #[test]
    fn command_arguments_are_quoted() {
        assert_eq!(
            quote_arg("C:\\Program Files\\PrismStudio"),
            "\"C:\\Program Files\\PrismStudio\""
        );
        assert_eq!(quote_arg("a\"b"), "\"a\\\"b\"");
    }

    #[test]
    fn log_timestamp_has_fixed_width() {
        assert_eq!(
            format_log_timestamp(2026, 9, 15, 7, 5, 9, 42),
            "[2026-09-15 07:05:09.042]"
        );
    }

    #[test]
    fn log_severity_colors_preserve_selectable_text() {
        let log =
            "[2026-09-15 11:00:00.000] Warning: check\n[2026-09-15 11:00:01.000] Error: failed\n";
        let doc = highlight_log(log);
        assert_eq!(doc.text, log);
        assert_eq!(doc.sections.len(), 2);
        assert_ne!(doc.sections[0].color, doc.sections[1].color);
    }

    #[test]
    fn log_commands_are_english_when_interface_is_chinese() {
        assert_eq!(
            tr(UiLanguage::SimplifiedChinese, "build_started"),
            "开始构建"
        );
        assert_eq!(log_text("build_started"), "Build started");
        assert_eq!(log_text("retrying"), "Retrying last build");
        assert_eq!(log_text("refresh_required"), "Refresh required");
    }

    #[test]
    fn sidebar_paths_keep_drive_and_relevant_tail() {
        assert_eq!(
            compact_path(
                std::path::Path::new("D:\\projects\\nano-installer\\examples\\custom-skin"),
                2
            ),
            "D:\\...\\examples\\custom-skin"
        );
        assert_eq!(
            compact_path(std::path::Path::new("C:\\Program Files\\PrismStudio"), 1),
            "C:\\...\\PrismStudio"
        );
        assert_eq!(
            compact_path(std::path::Path::new("C:\\projects\\App"), 2),
            "C:\\projects\\App"
        );
    }

    #[test]
    fn inspection_time_is_explicit_and_stable() {
        assert_eq!(
            format_inspection_time(2026, 9, 15, 13, 4),
            "2026-09-15 13:04"
        );
    }

    #[test]
    fn parameter_fields_use_the_available_work_area() {
        assert_eq!(parameter_field_width(900.0, 8.0), 654.0);
        assert_eq!(parameter_field_width(400.0, 8.0), 154.0);
    }

    #[test]
    fn startup_waits_for_project_selection() {
        let app = BuilderApp::new();
        assert!(app.project_dir.is_empty());
        assert!(app.output_path.is_empty());
        assert!(app.summary.is_none());
        assert!(app.logs.is_empty());
        assert!(app.result.is_none());
    }

    /// Builds the window state without a desktop session.
    ///
    /// The app state is decoupled from the GPUI window host, so a case drives
    /// the state the window holds and never opens a window.
    fn headless_app() -> BuilderApp {
        BuilderApp::new()
    }

    /// A project folder on disk, removed when the case ends.
    ///
    /// The window reads a project rather than writing one, so a case needs the
    /// tree the inspection walks: `installer_config.json` beside the resource
    /// directories, a first-page layout, a default locale file, and a payload
    /// whose signature names the archive format.
    struct TestProject {
        path: PathBuf,
    }

    impl TestProject {
        fn create(label: &str) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "nano-installer-gui-{}-{}-{label}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&path);
            for directory in ["layouts", "assets", "locales", "payload", "stubs"] {
                std::fs::create_dir_all(path.join(directory)).expect("project directory tree");
            }
            std::fs::write(path.join("locales/en-US.json"), "{}").expect("default locale file");
            std::fs::write(
                path.join("layouts/configpage.xml"),
                r#"<Page width="720" height="450"><Label text="Probe" /></Page>"#,
            )
            .expect("first page layout");
            // Six bytes is the shortest payload the inspection accepts: it
            // reads the signature and stops there, so no case needs an archive.
            std::fs::write(path.join("payload/app.zip"), b"PK\x03\x04\x00\x00").expect("payload");
            let project = Self { path };
            project.write_config("Probe", "Probe_Setup.exe", &["en-US"]);
            project
        }

        /// Writes the project file, which is where every name and default the
        /// window shows afterwards comes from.
        fn write_config(&self, name: &str, installer_name: &str, supported_locales: &[&str]) {
            let locales = supported_locales
                .iter()
                .map(|locale| format!("\"{locale}\""))
                .collect::<Vec<_>>()
                .join(", ");
            let config = format!(
                r#"{{
  "project": {{ "name": "{name}", "version": "1.0.0", "file_version": "1.0.0.0" }},
  "output": {{ "installer_name": "{installer_name}", "uninstaller_name": "uninst.exe" }},
  "localization": {{ "default_locale": "en-US", "supported_locales": [{locales}] }},
  "resources": {{ "layouts_dir": "layouts", "assets_dir": "assets", "locales_dir": "locales", "payload_file": "payload/app.zip" }},
  "wizard": {{ "pages": [{{ "id": "config", "layout": "layouts/configpage.xml" }}] }}
}}
"#
            );
            std::fs::write(self.config_path(), config).expect("project file");
        }

        fn config_path(&self) -> PathBuf {
            self.path.join("installer_config.json")
        }

        /// Where the inspection resolves the setup this project builds.
        fn output_path(&self, installer_name: &str) -> PathBuf {
            self.path.join("dist").join(installer_name)
        }

        fn display(&self) -> String {
            self.path.display().to_string()
        }
    }

    impl Drop for TestProject {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    /// Waits for the build the app started in its worker thread.
    ///
    /// A case that reads the outcome has to let the thread reach it, and a
    /// thread that never finishes fails the case rather than leaving it to read
    /// a state no build produced.
    fn wait_for_build(app: &mut BuilderApp) {
        for _ in 0..600 {
            app.poll_worker();
            if !app.building {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the build worker did not finish");
    }

    /// Builds a headless UI snapshot of every panel without mutating app state.
    ///
    /// Laying the panels out is not allowed to change what they show, so the
    /// log and the status line are compared around every draw.
    fn draw_panels(app: &mut BuilderApp) {
        let logs = app.logs.clone();
        let status = app.status.clone();
        let snapshot = build_ui_snapshot(app);
        assert_eq!(snapshot.tab, app.tab);
        assert_eq!(snapshot.language, app.language);
        assert_eq!(snapshot.has_result, app.result.is_some());
        assert_eq!(snapshot.command_preview, app.command_preview());
        if let Some(summary) = &app.summary {
            assert!(snapshot.sidebar_rows > 0);
            assert_eq!(snapshot.warning_count, summary.warnings.len());
        } else {
            assert_eq!(snapshot.warning_count, 0);
        }
        assert_eq!(snapshot.log_sections, app.logs.len());
        assert_eq!(app.logs, logs, "drawing changed the log");
        assert_eq!(app.status, status, "drawing changed the status line");
    }

    /// Opening a project reads the folder the user picked.
    ///
    /// Every name, path, and default the window shows afterwards comes out of
    /// that folder, so the case points the app at one and expects the summary
    /// to be filled from the file on disk.
    #[test]
    fn open_project_reads_the_folder_that_holds_installer_config_json() {
        let project = TestProject::create("open");
        let mut app = headless_app();
        app.language = UiLanguage::English;
        app.project_dir = project.display();

        app.validate_project();

        let summary = app.summary.as_ref().expect("project summary");
        assert_eq!(summary.project_name, "Probe");
        assert_eq!(summary.output_path, project.output_path("Probe_Setup.exe"));
        assert!(summary.warnings.is_empty(), "{:?}", summary.warnings);
        assert!(app.validation_error.is_none());
        assert!(app.last_inspected.is_some());
        assert!(!app.project_dirty);
        assert_eq!(app.status_tone, StatusTone::Success);
        assert!(app.logs.iter().any(|line| {
            line.ends_with(&format!("Project inspection passed: {}", project.display()))
        }));
    }

    /// A folder that holds no project file is refused by name.
    ///
    /// Picking the wrong folder is the common mistake, and a window that
    /// reported nothing would leave the user guessing which file it wanted.
    #[test]
    fn open_project_names_the_missing_project_file() {
        let project = TestProject::create("no-config");
        std::fs::remove_file(project.config_path()).expect("remove the project file");
        let mut app = headless_app();
        app.language = UiLanguage::English;
        app.project_dir = project.display();

        app.validate_project();

        assert!(app.summary.is_none());
        assert!(app.last_inspected.is_none());
        assert_eq!(app.status_tone, StatusTone::Error);
        let error = app.validation_error.as_ref().expect("validation error");
        assert!(error.contains("installer_config.json"), "{error}");
        assert!(error.contains(&project.display()), "{error}");
        assert!(app.logs.iter().any(
            |line| line.contains("Validation failed") && line.contains("installer_config.json")
        ));
    }

    /// Refreshing keeps an output path chosen for this project.
    ///
    /// The field may point anywhere, and a refresh that reset it would move the
    /// next setup back into the project tree without saying so.
    #[test]
    fn refresh_keeps_a_custom_output_path_for_the_same_project() {
        let project = TestProject::create("refresh-same");
        let mut app = headless_app();
        app.project_dir = project.display();
        app.validate_project();
        app.output_path = "C:\\builds\\Probe_Setup.exe".to_string();
        app.output_custom = true;

        app.validate_project();

        assert_eq!(app.output_path, "C:\\builds\\Probe_Setup.exe");
        assert!(app.output_custom);
    }

    /// A custom output path belongs to the project it was chosen for.
    ///
    /// Switching projects makes that path meaningless, and keeping it would
    /// write the new project's setup into a folder the new project never
    /// configured.
    #[test]
    fn refresh_replaces_a_custom_output_path_when_the_project_changes() {
        let first = TestProject::create("refresh-first");
        let second = TestProject::create("refresh-second");
        second.write_config("Second", "Second_Setup.exe", &["en-US"]);
        let mut app = headless_app();
        app.project_dir = first.display();
        app.validate_project();
        app.output_path = "C:\\builds\\Probe_Setup.exe".to_string();
        app.output_custom = true;

        app.project_dir = second.display();
        app.validate_project();

        assert_eq!(
            app.output_path,
            second.output_path("Second_Setup.exe").display().to_string()
        );
        assert!(!app.output_custom);
    }

    /// Reset output puts the project's own output path back in the field.
    ///
    /// The button restores the summary's output path, so that path has to be
    /// the project's `dist/<output.installer_name>` and nothing else; a case
    /// that let it drift would hide a reset pointing the next build at the
    /// wrong file.
    #[test]
    fn reset_output_restores_the_dist_path_named_by_the_project() {
        let project = TestProject::create("reset-output");
        project.write_config("Probe", "Custom_Setup.exe", &["en-US"]);
        let mut app = headless_app();
        app.project_dir = project.display();
        app.validate_project();
        app.output_path = "C:\\builds\\elsewhere.exe".to_string();
        app.output_custom = true;

        let restored = app
            .summary
            .as_ref()
            .expect("project summary")
            .output_path
            .clone();

        assert_eq!(restored, project.output_path("Custom_Setup.exe"));
        assert_eq!(restored.parent(), Some(project.path.join("dist").as_path()));
    }

    /// Parameters carry the three paths into the build request.
    ///
    /// The request is all the worker thread sees, so every field has to be
    /// trimmed into it: a path that stayed on screen would send the build to
    /// the builder's own defaults instead.
    #[test]
    fn parameters_carry_the_project_output_and_runtime_directory_into_the_request() {
        let project = TestProject::create("request");
        let mut app = headless_app();
        app.project_dir = format!("  {}  ", project.display());
        app.output_path = format!(" {} ", project.output_path("Probe_Setup.exe").display());
        app.stub_directory = project.path.join("stubs").display().to_string();
        app.validate_project();

        let request = app.make_request().expect("build request");

        assert_eq!(request.project_dir, project.path);
        assert_eq!(request.output, Some(project.output_path("Probe_Setup.exe")));
        assert_eq!(request.stub_directory, Some(project.path.join("stubs")));
        assert_eq!(
            app.command_preview(),
            format!(
                "nano-installer-native-x64.exe build --project \"{}\" --output \"{}\" --stubs \"{}\"",
                project.display(),
                project.output_path("Probe_Setup.exe").display(),
                project.path.join("stubs").display()
            )
        );
    }

    /// The package the user asks for reaches the request and the preview.
    ///
    /// It is a second output of the same build, so it travels the way the setup
    /// path does: a path that stayed on screen would leave the release without
    /// the package the operator asked for, and nobody would see why.
    #[test]
    fn parameters_carry_the_package_the_user_asked_for_into_the_request() {
        let project = TestProject::create("package-request");
        let mut app = headless_app();
        app.language = UiLanguage::English;
        app.project_dir = project.display();
        app.output_path = project.output_path("Probe_Setup.exe").display().to_string();
        app.validate_project();

        // Untouched, the package stays out of the request and the preview.
        assert!(app.make_request().expect("request").msi.is_none());
        assert!(!app.command_preview().contains("--msi"));

        app.package_wanted = true;
        app.package_path = format!(" {} ", app.package_path);
        let request = app.make_request().expect("request with a package");
        assert_eq!(request.msi, Some(project.output_path("Probe_Setup.msi")));
        assert!(
            app.command_preview().contains("--msi"),
            "the preview does not offer the package: {}",
            app.command_preview()
        );
    }

    /// The package path follows the setup path until the user names one.
    ///
    /// The two outputs usually sit side by side under one name, so the field
    /// tracks the setup; a path the operator typed is theirs to keep.
    #[test]
    fn the_package_path_follows_the_setup_until_it_is_named() {
        let project = TestProject::create("package-follow");
        let mut app = headless_app();
        app.language = UiLanguage::English;
        app.project_dir = project.display();
        app.validate_project();
        assert_eq!(
            app.package_path,
            project.output_path("Probe_Setup.msi").display().to_string()
        );

        app.output_path = project.output_path("Other_Setup.exe").display().to_string();
        app.follow_package_path();
        assert_eq!(
            app.package_path,
            project.output_path("Other_Setup.msi").display().to_string()
        );

        app.package_path = "C:\\builds\\Named.msi".to_string();
        app.package_custom = true;
        app.output_path = project.output_path("Third_Setup.exe").display().to_string();
        app.follow_package_path();
        assert_eq!(
            app.package_path, "C:\\builds\\Named.msi",
            "a path the user named was overwritten"
        );

        // Another project is another build: the name that was typed belonged to
        // the project that is no longer open, so the field follows the new one.
        let other = TestProject::create("package-follow-other");
        app.project_dir = other.display();
        app.validate_project();
        assert_eq!(
            app.package_path,
            other.output_path("Probe_Setup.msi").display().to_string(),
            "a package named for the previous project followed the user over"
        );
    }

    /// A package path that is not a package is refused before the build starts.
    ///
    /// The builder writes what it is given, so the window is where a `.zip` or an
    /// empty field has to be caught.
    #[test]
    fn a_package_path_that_is_not_an_msi_is_refused() {
        let project = TestProject::create("package-extension");
        let mut app = headless_app();
        app.language = UiLanguage::English;
        app.project_dir = project.display();
        app.output_path = project.output_path("Probe_Setup.exe").display().to_string();
        app.validate_project();
        app.package_wanted = true;
        app.package_path = project.output_path("Probe.zip").display().to_string();
        let error = app
            .make_request()
            .expect_err("a package that is not an MSI");
        assert!(error.contains(".msi"), "{error}");

        app.package_path.clear();
        let error = app.make_request().expect_err("an empty package path");
        assert!(error.to_lowercase().contains("empty"), "{error}");
    }

    /// An empty runtime directory leaves the stub search automatic.
    ///
    /// "Use automatic stub search" clears the field, and an empty path sent as
    /// a directory would be searched first and fail there, so the request has
    /// to carry no override at all and the preview has to offer none.
    #[test]
    fn an_empty_runtime_directory_leaves_the_stub_search_automatic() {
        let project = TestProject::create("auto-stub");
        let mut app = headless_app();
        app.project_dir = project.display();
        app.output_path = project.output_path("Probe_Setup.exe").display().to_string();
        app.validate_project();
        app.stub_directory = project.path.join("stubs").display().to_string();
        assert_eq!(
            app.make_request()
                .expect("request with an override")
                .stub_directory,
            Some(project.path.join("stubs"))
        );

        app.stub_directory.clear();
        let request = app.make_request().expect("request without an override");

        assert!(request.stub_directory.is_none());
        assert!(request.output.is_some());
        assert!(!app.command_preview().contains("--stubs"));
        assert!(app.command_preview().contains("--project"));
    }

    /// A build in flight refuses a second packaging task.
    ///
    /// The buttons are disabled while one runs, and this is the check behind
    /// them: two launches at once would write the same output file.
    #[test]
    fn a_running_build_refuses_a_second_one() {
        let project = TestProject::create("busy");
        let mut app = headless_app();
        app.language = UiLanguage::English;
        app.project_dir = project.display();
        app.output_path = project.output_path("Probe_Setup.exe").display().to_string();
        app.validate_project();
        app.building = true;
        app.last_build_failed = true;
        app.last_request = Some(BuildRequest::new(project.path.clone()));
        let logs = app.logs.clone();

        app.start_build();
        app.retry_build();

        assert!(app.building);
        assert!(app.receiver.is_none());
        assert_eq!(
            app.last_request
                .as_ref()
                .map(|request| request.project_dir.clone()),
            Some(project.path.clone())
        );
        assert_eq!(app.logs, logs);
    }

    /// Retry repeats the failed build with the parameters it stored.
    ///
    /// The point of a retry is that only a file on disk changed, so the case
    /// edits the on-screen fields after the failure and expects the worker to
    /// receive the stored request rather than the form.
    #[test]
    fn retry_repeats_a_failed_build_with_the_parameters_it_stored() {
        let project = TestProject::create("retry");
        let missing = project.path.join("gone");
        let mut app = headless_app();
        app.language = UiLanguage::English;
        app.project_dir = project.display();
        app.output_path = project.output_path("Probe_Setup.exe").display().to_string();
        app.validate_project();
        app.last_request = Some(BuildRequest::new(missing.clone()));
        app.last_build_failed = true;
        app.project_dir = project.path.join("elsewhere").display().to_string();
        app.output_path = "C:\\builds\\other.exe".to_string();

        app.retry_build();
        wait_for_build(&mut app);

        assert_eq!(
            app.last_request
                .as_ref()
                .map(|request| request.project_dir.clone()),
            Some(missing.clone())
        );
        assert!(
            app.logs
                .iter()
                .any(|line| line.ends_with("Retrying last build"))
        );
        let failure = app
            .logs
            .iter()
            .find(|line| line.contains("Error:"))
            .expect("the retried build failed");
        assert!(
            failure.contains(&missing.display().to_string()),
            "{failure}"
        );
        assert!(app.last_build_failed);
    }

    /// Build setup re-reads a project that changed on screen.
    ///
    /// Editing the project directory marks the summary as out of date, so the
    /// build has to inspect the folder again before it starts and refuse when
    /// the file no longer reads, rather than package what the sidebar still
    /// describes.
    #[test]
    fn build_setup_rechecks_a_project_marked_dirty_before_it_starts() {
        let project = TestProject::create("dirty");
        let mut app = headless_app();
        app.language = UiLanguage::English;
        app.project_dir = project.display();
        app.output_path = project.output_path("Probe_Setup.exe").display().to_string();
        app.validate_project();
        std::fs::write(project.config_path(), "{ \"project\": ").expect("break the project file");
        app.project_dirty = true;

        app.start_build();

        assert!(!app.building);
        assert!(app.last_request.is_none());
        assert!(app.summary.is_none());
        let error = app.validation_error.as_ref().expect("validation error");
        assert!(error.contains("invalid project config"), "{error}");
        assert!(
            app.logs
                .iter()
                .any(|line| line.contains("Validation failed"))
        );
    }

    /// A build reads the project from disk in its worker thread.
    ///
    /// The sidebar summary is a snapshot of the last inspection. Deleting the
    /// project file behind that snapshot has to fail the build naming the file,
    /// because the worker inspects the folder again rather than trusting what
    /// the window still shows.
    #[test]
    fn a_build_reads_the_project_from_disk_in_its_worker_thread() {
        let project = TestProject::create("worker");
        let mut app = headless_app();
        app.language = UiLanguage::English;
        app.project_dir = project.display();
        app.output_path = project.output_path("Probe_Setup.exe").display().to_string();
        app.validate_project();
        std::fs::remove_file(project.config_path()).expect("remove the project file");

        app.start_build();
        wait_for_build(&mut app);

        assert!(app.summary.is_some(), "the screen kept its summary");
        assert!(app.logs.iter().any(|line| line.ends_with("Build started")));
        let failure = app
            .logs
            .iter()
            .find(|line| line.contains("Error:"))
            .expect("the build failed");
        assert!(failure.contains("installer_config.json"), "{failure}");
        assert!(failure.contains(&project.display()), "{failure}");
        let error = app.validation_error.as_ref().expect("build error");
        assert!(error.contains("installer_config.json"), "{error}");
        assert!(app.last_build_failed);
    }

    /// The log keeps the lines the view has scrolled past.
    ///
    /// Save log writes the stored lines and Copy all copies the same text, so
    /// what those export is the log itself rather than the handful of lines the
    /// panel can show at once: the case fills it well past that and checks
    /// every line is still there, in its original wording, under its own
    /// timestamp.
    #[test]
    fn the_log_keeps_the_lines_the_view_scrolled_past() {
        let mut app = headless_app();
        let timestamp_width = format_log_timestamp(2026, 9, 15, 7, 5, 9, 42).len() - 1;

        for index in 0..400 {
            app.append_log(format!("step {index} 中文 C:\\builds\\输出.exe"));
        }

        assert_eq!(app.logs.len(), 400);
        for (index, line) in app.logs.iter().enumerate() {
            let (timestamp, message) = line.split_once("] ").expect("a timestamped line");
            assert!(timestamp.starts_with('['), "{line}");
            assert_eq!(timestamp.len(), timestamp_width, "{line}");
            assert_eq!(message, format!("step {index} 中文 C:\\builds\\输出.exe"));
        }
        assert!(
            app.logs
                .first()
                .expect("first line")
                .ends_with("step 0 中文 C:\\builds\\输出.exe")
        );
        assert!(
            app.logs
                .last()
                .expect("last line")
                .ends_with("step 399 中文 C:\\builds\\输出.exe")
        );
    }

    /// Build messages reach the log in the order the worker sent them.
    ///
    /// The wording of these lines is the builder's, including the first pass
    /// under the `Uninstaller bundle:` heading and the repeated directory names
    /// of the second one. The window is a pass-through, so the case feeds that
    /// sequence and checks nothing is merged or dropped on the way, that the
    /// payload is named once, and that both passes stay visible.
    #[test]
    fn build_messages_reach_the_log_in_the_order_the_worker_sent_them() {
        let sent = [
            "Uninstaller bundle: Collected layouts/: 8 files (12.0 KiB)",
            "Uninstaller bundle: Collected assets/: 30 files (1.20 MiB)",
            "Uninstaller bundle: Collected locales/: 11 files (48.0 KiB)",
            "Uninstaller bundle: Collected scripts/: 2 files (9.0 KiB)",
            "Collected layouts/: 8 files (12.0 KiB)",
            "Collected assets/: 30 files (1.20 MiB)",
            "Collected locales/: 11 files (48.0 KiB)",
            "Collected scripts/: 2 files (9.0 KiB)",
            "Added payload payload/app.7z (150.00 MiB, already compressed)",
        ];
        let closing = "Created C:\\builds\\Probe_Setup.exe";
        let (sender, receiver) = mpsc::channel();
        for message in sent {
            sender
                .send(WorkerMessage::Progress(BuildEvent {
                    stage: BuildStage::Packing,
                    message: message.to_string(),
                }))
                .expect("send a build event");
        }
        sender
            .send(WorkerMessage::Progress(BuildEvent {
                stage: BuildStage::Complete,
                message: closing.to_string(),
            }))
            .expect("send the closing event");
        let mut app = headless_app();
        app.language = UiLanguage::English;
        app.receiver = Some(receiver);

        app.poll_worker();

        let logged: Vec<&str> = app
            .logs
            .iter()
            .map(|line| {
                line.split_once("] ")
                    .map(|(_, message)| message)
                    .unwrap_or(line.as_str())
            })
            .collect();
        let mut expected = sent.to_vec();
        expected.push(closing);
        assert_eq!(logged, expected);
        assert_eq!(app.progress, 1.0);
        assert_eq!(app.status, tr(UiLanguage::English, "build_complete"));
        assert_eq!(
            app.logs
                .iter()
                .filter(|line| line.contains("Added payload"))
                .count(),
            1
        );
        assert_eq!(
            app.logs
                .iter()
                .filter(|line| line.ends_with("Collected assets/: 30 files (1.20 MiB)"))
                .count(),
            2
        );
    }

    /// Menus keep their width and their labels on one line.
    ///
    /// The menu bar is laid out once and then re-read after the interface
    /// language is switched, so a label that wrapped onto a second line would
    /// move the menus beside it every time the user changes the language.
    #[test]
    fn menu_labels_stay_on_one_line_in_both_languages() {
        const MENU_KEYS: [&str; 15] = [
            "file",
            "open_project_menu",
            "open_config",
            "open_output",
            "exit",
            "build",
            "refresh_project",
            "build_setup",
            "retry_last",
            "view",
            "workspace",
            "parameters",
            "clear",
            "language",
            "help",
        ];
        for key in MENU_KEYS {
            for language in [UiLanguage::English, UiLanguage::SimplifiedChinese] {
                let label = tr(language, key);
                assert!(!label.is_empty(), "{key} has no label");
                assert!(
                    !label.contains('\n') && !label.contains('\r'),
                    "{key} is not a single line"
                );
            }
        }
        for language in [UiLanguage::English, UiLanguage::SimplifiedChinese] {
            let label = language.label();
            assert!(!label.contains('\n') && !label.contains('\r'));
        }

        let menu = configure_menu(220.0);
        assert!(menu.min_width >= 220.0);
        assert!(menu.single_line);
    }

    /// The panels draw in every state the guide describes.
    ///
    /// No case here can open a window, so the states are checked against a
    /// headless presentation snapshot instead: nothing open, a project
    /// inspected, a build running, a build that failed, and a finished one, in
    /// both interface languages. A state that cannot be drawn at all would
    /// leave the user with a blank window, and a draw that changed the state it
    /// shows would be worse.
    #[test]
    fn the_panels_draw_in_every_state_they_can_be_in() {
        let project = TestProject::create("draw");
        let mut app = headless_app();

        draw_panels(&mut app);
        app.tab = WorkspaceTab::Parameters;
        draw_panels(&mut app);
        app.tab = WorkspaceTab::Build;

        app.project_dir = project.display();
        app.output_path = project.output_path("Probe_Setup.exe").display().to_string();
        app.validate_project();
        draw_panels(&mut app);

        app.building = true;
        app.progress = 0.52;
        draw_panels(&mut app);
        app.building = false;

        app.last_build_failed = true;
        app.validation_error = Some("packing failed".to_string());
        draw_panels(&mut app);

        app.result = Some(BuildResult {
            summary: app.summary.clone().expect("project summary"),
            stub_path: PathBuf::from("lzma-stub-native.exe"),
            bundle_size: 1_024,
            output_size: 4_096,
            update: None,
            msi: None,
        });
        draw_panels(&mut app);

        app.language = UiLanguage::SimplifiedChinese;
        app.tab = WorkspaceTab::Parameters;
        draw_panels(&mut app);
        app.tab = WorkspaceTab::Build;
        draw_panels(&mut app);

        assert!(app.summary.is_some());
        assert!(app.result.is_some());
    }

    /// What the inspection found reaches the sidebar and the log.
    ///
    /// The guide lists a 1x PNG without its 2x pair, a locale missing page text
    /// the default locale defines, and a language listed with no file behind
    /// it, so the case builds all three and expects the one inspection to fill
    /// the count the sidebar shows and the lines the log carries.
    #[test]
    fn inspection_findings_reach_the_sidebar_and_the_log() {
        let project = TestProject::create("warnings");
        project.write_config("Probe", "Probe_Setup.exe", &["en-US", "ja-JP", "ru-RU"]);
        std::fs::write(
            project.path.join("layouts/configpage.xml"),
            r#"<Page width="720" height="450"><Label text="@title" /></Page>"#,
        )
        .expect("first page layout");
        std::fs::write(
            project.path.join("locales/en-US.json"),
            r#"{"title":"Probe"}"#,
        )
        .expect("default locale file");
        std::fs::write(project.path.join("locales/ja-JP.json"), "{}").expect("locale file");
        std::fs::write(project.path.join("assets/logo.png"), b"png").expect("1x asset");
        let mut app = headless_app();
        app.language = UiLanguage::English;
        app.project_dir = project.display();

        app.validate_project();

        let warnings = app
            .summary
            .as_ref()
            .expect("project summary")
            .warnings
            .clone();
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert!(warnings.contains(&"missing DPI pair for assets/logo.png".to_string()));
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("locales/ja-JP.json is missing 1 page text(s)"))
        );
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("localization.supported_locales lists ru-RU"))
        );
        for warning in &warnings {
            assert!(
                app.logs
                    .iter()
                    .any(|line| line.ends_with(&format!("Warning: {warning}"))),
                "{warning} is not in the log"
            );
        }
    }

    /// A project file that cannot be read is reported, not fatal.
    ///
    /// These files are edited by hand, so the window has to survive one that
    /// went wrong: the case breaks the JSON and then a layout and expects the
    /// reason in the sidebar and in the log instead of a panic.
    #[test]
    fn a_broken_project_file_is_reported_to_the_user() {
        let project = TestProject::create("broken-json");
        let mut app = headless_app();
        app.language = UiLanguage::English;
        app.project_dir = project.display();
        std::fs::write(project.config_path(), "{ \"project\": ").expect("break the project file");

        app.validate_project();

        assert!(app.summary.is_none());
        assert_eq!(app.status_tone, StatusTone::Error);
        let error = app.validation_error.as_ref().expect("validation error");
        assert!(error.contains("invalid project config"), "{error}");
        assert!(error.contains("installer_config.json"), "{error}");

        project.write_config("Probe", "Probe_Setup.exe", &["en-US"]);
        std::fs::write(
            project.path.join("layouts/configpage.xml"),
            r#"<Page><Label text="@title">"#,
        )
        .expect("break the first page layout");

        app.validate_project();

        assert!(app.summary.is_none());
        let error = app.validation_error.as_ref().expect("validation error");
        assert!(error.contains("invalid layout"), "{error}");
        assert!(error.contains("configpage.xml"), "{error}");
    }

    #[test]
    fn window_icon_uses_the_brand_asset() {
        let icon = tool_icon();
        assert_eq!((icon.width, icon.height), (512, 512));
        assert_eq!(icon.rgba.len(), 512 * 512 * 4);
        assert_eq!(icon.rgba[3], 0);
    }

    /// Inspecting a declarative JSON project reports its GPUI renderer, layout
    /// format, theme mode, and custom accent color in the visual builder summary.
    #[test]
    fn the_summary_reports_declarative_json_and_gpui_theme() {
        let project = TestProject::create("gpui-json-summary");
        std::fs::write(
            project.path.join("layouts/welcome.json"),
            r#"{
                "title": "@title",
                "width": 680,
                "height": 440,
                "body": [
                    { "type": "heading", "text": "@title" },
                    { "type": "button", "id": "start", "label": "@install", "variant": "primary", "action": "install" }
                ]
            }"#,
        )
        .expect("write JSON layout");
        std::fs::write(
            project.path.join("locales/en-US.json"),
            r#"{ "title": "Modern App", "install": "Install" }"#,
        )
        .expect("write locale");
        let config = r##"{
            "project": {
                "name": "ModernApp",
                "version": "2026.10.10"
            },
            "output": {
                "installer_name": "ModernApp_Setup.exe"
            },
            "resources": {
                "payload_file": "payload/app.zip",
                "layouts_dir": "layouts",
                "assets_dir": "assets",
                "locales_dir": "locales"
            },
            "localization": {
                "default_locale": "en-US",
                "supported_locales": ["en-US"]
            },
            "ui": {
                "renderer": "gpui",
                "theme": "dark",
                "accent": "#0ea5e9"
            },
            "wizard": {
                "pages": [
                    { "id": "welcome", "layout": "layouts/welcome.json" }
                ]
            }
        }"##;
        std::fs::write(project.config_path(), config).expect("write config");

        let mut app = headless_app();
        app.language = UiLanguage::English;
        app.project_dir = project.display();
        app.validate_project();

        let summary = app.summary.as_ref().unwrap_or_else(|| {
            panic!(
                "JSON project summary missing; validation_error={:?}",
                app.validation_error
            )
        });
        assert_eq!(summary.ui_renderer, "gpui");
        assert_eq!(summary.layout_format, "json");
        assert_eq!(summary.ui_theme, "dark");
        assert_eq!(summary.ui_accent.as_deref(), Some("#0EA5E9"));
        let snapshot = build_ui_snapshot(&app);
        assert!(snapshot.sidebar_rows >= 16);
    }

    #[test]
    fn menu_keybindings_parse_cleanly() {
        let bindings = app_key_bindings();
        assert!(bindings.len() >= 15);
    }
}
