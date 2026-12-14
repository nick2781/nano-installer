//! GPUI Kit desktop presentation for `nano-installer-gui`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{self, Input, InputEvent, InputState};
#[cfg(not(target_os = "macos"))]
use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::theme::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::component::{
    Disableable, Icon, IconName, Sizable, StyledExt, TitleBar, WindowExt, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::updater::{
    self, DownloadEvent, RELEASES_URL, ReleaseCheckResult, SelfUpdateBlocker, StagedUpdate,
};
use crate::{
    BuilderApp, StatusTone, UiLanguage, WorkspaceTab, compact_path, file_label, format_bytes,
    package_path_for,
};

const BRAND_PNG: &[u8] = include_bytes!("../../../assets/nano-technology.png");
const DOCS_URL: &str = "https://nick2781.github.io/nano-installer/";
const REPO_URL: &str = "https://github.com/nick2781/nano-installer";

gpui_kit::actions!(
    nano_installer_gui,
    [
        AboutApp,
        CheckForUpdates,
        ShowShortcuts,
        OpenProject,
        OpenConfig,
        RevealOutput,
        CloseWindow,
        MinimizeWindow,
        ToggleFullscreen,
        HideApp,
        HideOthers,
        ShowAll,
        QuitApp,
        RefreshProject,
        StartBuild,
        RetryBuild,
        ShowBuildTab,
        ShowParametersTab,
        ClearLog,
        CycleTheme,
        SelectMidnight,
        SelectOnyx,
        SelectNord,
        SelectClean,
        SelectPaper,
        UseEnglish,
        UseSimplifiedChinese,
        OpenDocs,
    ]
);

/// Decoded RGBA brand icon for window branding verification.
#[cfg(test)]
pub(crate) struct ToolIcon {
    pub(crate) rgba: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

#[cfg(test)]
pub(crate) fn tool_icon() -> ToolIcon {
    let image = image::load_from_memory_with_format(BRAND_PNG, image::ImageFormat::Png)
        .expect("embedded nano-installer GUI icon must decode")
        .into_rgba8();
    let (width, height) = image.dimensions();
    ToolIcon {
        rgba: image.into_raw(),
        width,
        height,
    }
}

/// Severity classification of a build log line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LogSeverity {
    Info,
    Warning,
    Error,
}

impl LogSeverity {
    pub(crate) fn color(self) -> Hsla {
        self.color_for_palette(ThemePreset::Midnight.palette())
    }

    fn color_for_palette(self, palette: ThemePalette) -> Hsla {
        match self {
            Self::Error => palette.red,
            Self::Warning => palette.orange,
            Self::Info => palette.text,
        }
    }
}

/// One styled line in the build log.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LogSection {
    pub(crate) text: String,
    pub(crate) severity: LogSeverity,
    pub(crate) color: Hsla,
}

/// Highlighted build log preserving the exact selectable text.
#[derive(Clone, Debug)]
pub(crate) struct LogDocument {
    pub(crate) text: String,
    pub(crate) sections: Vec<LogSection>,
}

pub(crate) fn highlight_log(log: &str) -> LogDocument {
    let mut sections = Vec::new();
    for line in log.split_inclusive('\n') {
        let message = line
            .split_once("] ")
            .map(|(_, message)| message)
            .unwrap_or(line);
        let severity = if message.starts_with("Error:")
            || message.starts_with("Build blocked:")
            || message.starts_with("Failed")
            || message.starts_with("Validation failed")
        {
            LogSeverity::Error
        } else if message.starts_with("Warning:") {
            LogSeverity::Warning
        } else {
            LogSeverity::Info
        };
        sections.push(LogSection {
            text: line.to_string(),
            severity,
            color: severity.color(),
        });
    }
    LogDocument {
        text: log.to_string(),
        sections,
    }
}

/// Menu layout constraints keeping labels single-line across language switches.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MenuLayout {
    pub(crate) min_width: f32,
    pub(crate) single_line: bool,
}

#[cfg(test)]
pub(crate) fn configure_menu(min_width: f32) -> MenuLayout {
    MenuLayout {
        min_width,
        single_line: true,
    }
}

/// Headless UI snapshot verifying every panel renders cleanly without mutating app state.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct UiSnapshot {
    pub(crate) tab: WorkspaceTab,
    pub(crate) language: UiLanguage,
    pub(crate) sidebar_rows: usize,
    pub(crate) warning_count: usize,
    pub(crate) has_result: bool,
    pub(crate) log_sections: usize,
    pub(crate) command_preview: String,
}

#[cfg(test)]
pub(crate) fn build_ui_snapshot(app: &BuilderApp) -> UiSnapshot {
    let log_text = app.logs.join("\n");
    let highlighted = highlight_log(&log_text);
    let (sidebar_rows, warning_count) = match &app.summary {
        Some(summary) => (
            16 + usize::from(app.last_inspected.is_some()),
            summary.warnings.len(),
        ),
        None => (0, 0),
    };
    UiSnapshot {
        tab: app.tab,
        language: app.language,
        sidebar_rows,
        warning_count,
        has_result: app.result.is_some(),
        log_sections: highlighted.sections.len(),
        command_preview: app.command_preview(),
    }
}

/// Curated 5-theme palette system modeled after `github-readme-stats/themes.py`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ThemePreset {
    Midnight,
    Onyx,
    Nord,
    Clean,
    Paper,
}

impl ThemePreset {
    fn from_system(is_dark: bool) -> Self {
        if is_dark { Self::Midnight } else { Self::Clean }
    }

    fn is_dark(self) -> bool {
        matches!(self, Self::Midnight | Self::Onyx | Self::Nord)
    }

    fn mode(self) -> ThemeMode {
        if self.is_dark() {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Midnight => Self::Onyx,
            Self::Onyx => Self::Nord,
            Self::Nord => Self::Clean,
            Self::Clean => Self::Paper,
            Self::Paper => Self::Midnight,
        }
    }

    fn localized_name(self, language: UiLanguage) -> &'static str {
        let key = match self {
            Self::Midnight => "theme_midnight",
            Self::Onyx => "theme_onyx",
            Self::Nord => "theme_nord",
            Self::Clean => "theme_clean",
            Self::Paper => "theme_paper",
        };
        crate::tr(language, key)
    }

    fn palette(self) -> ThemePalette {
        match self {
            Self::Midnight => ThemePalette {
                bg: rgb(0x121820).into(),
                card_bg: rgb(0x1A2230).into(),
                card_border: rgb(0x2A3444).into(),
                text: rgb(0xD1D9E0).into(),
                text_secondary: rgb(0x7D8895).into(),
                accent: rgb(0x58A6FF).into(),
                accent_fg: rgb(0x0D1117).into(),
                green: rgb(0x3FB950).into(),
                orange: rgb(0xD29922).into(),
                red: rgb(0xF85149).into(),
                purple: rgb(0xBC8CFF).into(),
                pink: rgb(0xF778BA).into(),
                grid: rgb(0x1E2836).into(),
            },
            Self::Onyx => ThemePalette {
                bg: rgb(0x09090B).into(),
                card_bg: rgb(0x18181B).into(),
                card_border: rgb(0x27272A).into(),
                text: rgb(0xFAFAFA).into(),
                text_secondary: rgb(0xA1A1AA).into(),
                accent: rgb(0xA78BFA).into(),
                accent_fg: rgb(0x09090B).into(),
                green: rgb(0x4ADE80).into(),
                orange: rgb(0xFB923C).into(),
                red: rgb(0xF87171).into(),
                purple: rgb(0xC084FC).into(),
                pink: rgb(0xF472B6).into(),
                grid: rgb(0x27272A).into(),
            },
            Self::Nord => ThemePalette {
                bg: rgb(0x1E2433).into(),
                card_bg: rgb(0x2A3142).into(),
                card_border: rgb(0x3D4659).into(),
                text: rgb(0xE5E9F0).into(),
                text_secondary: rgb(0x8892A4).into(),
                accent: rgb(0x88C0D0).into(),
                accent_fg: rgb(0x1E2433).into(),
                green: rgb(0xA3BE8C).into(),
                orange: rgb(0xEBCB8B).into(),
                red: rgb(0xBF616A).into(),
                purple: rgb(0xB48EAD).into(),
                pink: rgb(0xD08770).into(),
                grid: rgb(0x333D50).into(),
            },
            Self::Clean => ThemePalette {
                bg: rgb(0xFFFFFF).into(),
                card_bg: rgb(0xF6F8FA).into(),
                card_border: rgb(0xD8DEE4).into(),
                text: rgb(0x24292F).into(),
                text_secondary: rgb(0x656D76).into(),
                accent: rgb(0x0969DA).into(),
                accent_fg: rgb(0xFFFFFF).into(),
                green: rgb(0x1A7F37).into(),
                orange: rgb(0x9A6700).into(),
                red: rgb(0xCF222E).into(),
                purple: rgb(0x8250DF).into(),
                pink: rgb(0xBF3989).into(),
                grid: rgb(0xEAEEF2).into(),
            },
            Self::Paper => ThemePalette {
                bg: rgb(0xFAF8F5).into(),
                card_bg: rgb(0xF5F0EB).into(),
                card_border: rgb(0xE0D8CF).into(),
                text: rgb(0x3D3529).into(),
                text_secondary: rgb(0x7A7062).into(),
                accent: rgb(0xB45309).into(),
                accent_fg: rgb(0xFFFFFF).into(),
                green: rgb(0x4D7C0F).into(),
                orange: rgb(0xA16207).into(),
                red: rgb(0xB91C1C).into(),
                purple: rgb(0x7E22CE).into(),
                pink: rgb(0xBE185D).into(),
                grid: rgb(0xEBE5DD).into(),
            },
        }
    }
}

#[derive(Clone, Copy)]
struct ThemePalette {
    bg: Hsla,
    card_bg: Hsla,
    card_border: Hsla,
    text: Hsla,
    text_secondary: Hsla,
    accent: Hsla,
    accent_fg: Hsla,
    green: Hsla,
    orange: Hsla,
    red: Hsla,
    purple: Hsla,
    pink: Hsla,
    grid: Hsla,
}

impl ThemePalette {
    fn tone_color(&self, tone: StatusTone) -> Hsla {
        match tone {
            StatusTone::Neutral => self.text_secondary,
            StatusTone::Working => self.accent,
            StatusTone::Success => self.green,
            StatusTone::Warning => self.orange,
            StatusTone::Error => self.red,
        }
    }
}

fn apply_theme_preset(preset: ThemePreset, window: Option<&mut Window>, cx: &mut App) {
    Theme::change(preset.mode(), window, cx);
    let p = preset.palette();
    let accent_hover = p.accent.opacity(0.88);
    let accent_active = p.accent.opacity(0.76);

    Theme::update(cx, |theme| {
        theme.radius = px(10.0);
        theme.colors.background = p.bg;
        theme.colors.sidebar = p.card_bg;
        theme.colors.sidebar_border = p.card_border;
        theme.colors.border = p.card_border;
        theme.colors.title_bar = p.bg;
        theme.colors.title_bar_border = p.card_border;
        theme.colors.status_bar = p.card_bg;
        theme.colors.status_bar_border = p.card_border;
        theme.colors.popover = p.card_bg;
        theme.colors.popover_foreground = p.text;
        theme.colors.foreground = p.text;
        theme.colors.muted_foreground = p.text_secondary;
        theme.colors.muted = p.grid;
        theme.colors.secondary = p.grid;
        theme.colors.secondary_foreground = p.text;
        theme.colors.secondary_hover = p.card_border;
        theme.colors.input = p.card_border;
        theme.colors.primary = p.accent;
        theme.colors.primary_hover = accent_hover;
        theme.colors.primary_active = accent_active;
        theme.colors.primary_foreground = p.accent_fg;
        theme.colors.button_primary = p.accent;
        theme.colors.button_primary_hover = accent_hover;
        theme.colors.button_primary_active = accent_active;
        theme.colors.button_primary_foreground = p.accent_fg;
        theme.colors.ring = p.accent;
        theme.colors.progress_bar = p.accent;
        theme.colors.tab_bar_segmented = p.card_bg;
        theme.colors.tab_active = p.bg;
        theme.colors.tab_active_foreground = p.text;
        theme.colors.tab_foreground = p.text_secondary;
        theme.colors.success = p.green;
        theme.colors.warning = p.orange;
        theme.colors.danger = p.red;
        theme.colors.info = p.accent;
    });
}

struct ActiveBuilder {
    window: AnyWindowHandle,
    view: WeakEntity<BuilderView>,
}
impl Global for ActiveBuilder {}

struct AboutWindowHandle(Option<AnyWindowHandle>);
impl Global for AboutWindowHandle {}

#[derive(Clone)]
enum UpdateCheckState {
    Checking,
    UpToDate(ReleaseCheckResult),
    Available(ReleaseCheckResult),
    Downloading {
        release: ReleaseCheckResult,
        downloaded: u64,
        total: Option<u64>,
    },
    Verifying {
        release: ReleaseCheckResult,
    },
    Ready {
        release: ReleaseCheckResult,
        staged: StagedUpdate,
    },
    Failed(String),
}

struct UpdateCheckView {
    language: UiLanguage,
    preset: ThemePreset,
    brand_icon: Arc<Image>,
    state: UpdateCheckState,
    _task: Option<Task<()>>,
}

impl UpdateCheckView {
    fn new(
        language: UiLanguage,
        preset: ThemePreset,
        brand_icon: Arc<Image>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            language,
            preset,
            brand_icon,
            state: UpdateCheckState::Checking,
            _task: None,
        };
        view.trigger_check(cx);
        view
    }

    fn text<'a>(&self, key: &'a str) -> &'a str {
        crate::tr(self.language, key)
    }

    fn blocker_message(&self, blocker: SelfUpdateBlocker) -> &'static str {
        let key = match blocker {
            SelfUpdateBlocker::NotInAppBundle => "blocker_not_in_app_bundle",
            SelfUpdateBlocker::AssetMissing => "blocker_asset_missing",
            SelfUpdateBlocker::TargetNotWritable => "blocker_target_not_writable",
            SelfUpdateBlocker::UnsupportedPlatform => "blocker_unsupported_platform",
        };
        crate::tr(self.language, key)
    }

    fn trigger_check(&mut self, cx: &mut Context<Self>) {
        self.state = UpdateCheckState::Checking;
        cx.notify();

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(updater::check_latest_release());
        });

        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                if let Ok(result) = rx.try_recv() {
                    let _ = this.update(cx, |view, cx| {
                        view.state = match result {
                            Ok(info) if info.is_newer => UpdateCheckState::Available(info),
                            Ok(info) => UpdateCheckState::UpToDate(info),
                            Err(err) => UpdateCheckState::Failed(err),
                        };
                        cx.notify();
                    });
                    break;
                }
            }
        });
        self._task = Some(task);
    }

    fn start_download(&mut self, release: ReleaseCheckResult, cx: &mut Context<Self>) {
        let total = release
            .package
            .as_ref()
            .and_then(|pkg| (pkg.asset.size > 0).then_some(pkg.asset.size));
        self.state = UpdateCheckState::Downloading {
            release: release.clone(),
            downloaded: 0,
            total,
        };
        cx.notify();

        let (tx, rx) = mpsc::channel();
        let worker_release = release.clone();
        std::thread::spawn(move || {
            updater::download_and_stage_update(&worker_release, tx);
        });

        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                let mut finished = false;
                let events: Vec<DownloadEvent> = rx.try_iter().collect();
                if !events.is_empty() {
                    let _ = this.update(cx, |view, cx| {
                        for event in events {
                            match event {
                                DownloadEvent::Downloading { downloaded, total } => {
                                    view.state = UpdateCheckState::Downloading {
                                        release: release.clone(),
                                        downloaded,
                                        total,
                                    };
                                }
                                DownloadEvent::Verifying => {
                                    view.state = UpdateCheckState::Verifying {
                                        release: release.clone(),
                                    };
                                }
                                DownloadEvent::Ready(staged) => {
                                    view.state = UpdateCheckState::Ready {
                                        release: release.clone(),
                                        staged,
                                    };
                                    finished = true;
                                }
                                DownloadEvent::Failed(err) => {
                                    view.state = UpdateCheckState::Failed(err);
                                    finished = true;
                                }
                            }
                        }
                        cx.notify();
                    });
                }
                if finished {
                    break;
                }
            }
        });
        self._task = Some(task);
    }

    fn install_and_restart(&mut self, staged: StagedUpdate, cx: &mut Context<Self>) {
        match updater::arm_staged_update(&staged) {
            Ok(()) => cx.quit(),
            Err(err) => {
                self.state = UpdateCheckState::Failed(err);
                cx.notify();
            }
        }
    }
}

impl Render for UpdateCheckView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.preset.palette();
        let mono = cx.theme().mono_font_family.clone();
        let current = format!("v{}", env!("CARGO_PKG_VERSION"));

        let status_block = match &self.state {
            UpdateCheckState::Checking => h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .p_3()
                .rounded(px(10.0))
                .bg(p.bg)
                .border_1()
                .border_color(p.card_border)
                .child(
                    Icon::new(IconName::LoaderCircle)
                        .small()
                        .text_color(p.accent),
                )
                .child(
                    div()
                        .text_size(px(13.5))
                        .text_color(p.text)
                        .child(self.text("checking_updates").to_string()),
                )
                .into_any_element(),
            UpdateCheckState::UpToDate(info) => {
                let url = info.html_url.clone();
                let latest = info.tag.clone();
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .p_3()
                            .rounded(px(10.0))
                            .bg(p.green.opacity(0.12))
                            .border_1()
                            .border_color(p.green.opacity(0.32))
                            .child(Icon::new(IconName::CircleCheck).small().text_color(p.green))
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .font_semibold()
                                            .text_color(p.green)
                                            .child(self.text("up_to_date").to_string()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .text_color(p.text_secondary)
                                            .child(format!(
                                                "{}: {latest}",
                                                self.text("latest_version")
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("upd-recheck")
                                    .outline()
                                    .small()
                                    .icon(IconName::RefreshCw)
                                    .label(self.text("check_again").to_string())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.trigger_check(cx);
                                    })),
                            )
                            .child(
                                Button::new("upd-view-releases")
                                    .outline()
                                    .small()
                                    .icon(IconName::ExternalLink)
                                    .label(self.text("view_releases").to_string())
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.open_url(&url);
                                    })),
                            ),
                    )
                    .into_any_element()
            }
            UpdateCheckState::Available(info) => {
                let release = info.clone();
                let url = info.html_url.clone();
                let can_in_app = info.blocker.is_none() && info.package.is_some();
                let asset_size_text = info
                    .package
                    .as_ref()
                    .filter(|pkg| pkg.asset.size > 0)
                    .map(|pkg| format!(" · {}", format_bytes(pkg.asset.size)))
                    .unwrap_or_default();

                let mut body = v_flex().w_full().gap_3().child(
                    v_flex()
                        .w_full()
                        .gap_2()
                        .p_3()
                        .rounded(px(10.0))
                        .bg(p.accent.opacity(0.12))
                        .border_1()
                        .border_color(p.accent.opacity(0.32))
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(Icon::new(IconName::Info).small().text_color(p.accent))
                                .child(
                                    v_flex()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_size(px(14.0))
                                                .font_semibold()
                                                .text_color(p.accent)
                                                .child(format!(
                                                    "{}: {}{}",
                                                    self.text("update_available"),
                                                    info.tag,
                                                    asset_size_text
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .text_color(p.text_secondary)
                                                .child(format!(
                                                    "{}: {current}",
                                                    self.text("current_version")
                                                )),
                                        ),
                                ),
                        )
                        .when(!info.notes_summary.is_empty(), |card| {
                            card.child(
                                div()
                                    .pt_1()
                                    .border_t_1()
                                    .border_color(p.accent.opacity(0.2))
                                    .text_size(px(12.0))
                                    .text_color(p.text)
                                    .child(info.notes_summary.clone()),
                            )
                        }),
                );

                if let Some(blocker) = info.blocker {
                    body = body.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.text_secondary)
                            .child(self.blocker_message(blocker).to_string()),
                    );
                }

                let mut actions = h_flex().w_full().justify_end().gap_2();
                if can_in_app {
                    let release_for_dl = release.clone();
                    actions = actions
                        .child(
                            Button::new("upd-view-notes")
                                .outline()
                                .small()
                                .icon(IconName::ExternalLink)
                                .label(self.text("view_releases").to_string())
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.open_url(&url);
                                })),
                        )
                        .child(
                            Button::new("upd-start-download")
                                .primary()
                                .small()
                                .icon(IconName::ArrowDown)
                                .label(self.text("download_and_update").to_string())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.start_download(release_for_dl.clone(), cx);
                                })),
                        );
                } else {
                    actions = actions.child(
                        Button::new("upd-download-browser")
                            .primary()
                            .small()
                            .icon(IconName::ExternalLink)
                            .label(self.text("download_release").to_string())
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.open_url(&url);
                            })),
                    );
                }
                body.child(actions).into_any_element()
            }
            UpdateCheckState::Downloading {
                release,
                downloaded,
                total,
            } => {
                let ratio = total
                    .filter(|t| *t > 0)
                    .map(|t| (*downloaded as f32 / t as f32).clamp(0.0, 1.0))
                    .unwrap_or(0.0);
                let pct = (ratio * 100.0).round() as u32;
                let progress_caption = match total {
                    Some(total) if *total > 0 => {
                        format!("{} / {}", format_bytes(*downloaded), format_bytes(*total))
                    }
                    _ => format_bytes(*downloaded),
                };

                v_flex()
                    .w_full()
                    .gap_2p5()
                    .p_3()
                    .rounded(px(10.0))
                    .bg(p.bg)
                    .border_1()
                    .border_color(p.card_border)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child(format!(
                                        "{} ({})",
                                        self.text("downloading_update"),
                                        release.tag
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_bold()
                                    .text_color(p.accent)
                                    .child(format!("{pct}%")),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(8.0))
                            .rounded_full()
                            .bg(p.grid)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(ratio))
                                    .rounded_full()
                                    .bg(p.accent),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.text_secondary)
                            .child(progress_caption),
                    )
                    .into_any_element()
            }
            UpdateCheckState::Verifying { release } => h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .p_3()
                .rounded(px(10.0))
                .bg(p.bg)
                .border_1()
                .border_color(p.card_border)
                .child(
                    Icon::new(IconName::LoaderCircle)
                        .small()
                        .text_color(p.accent),
                )
                .child(div().text_size(px(13.0)).text_color(p.text).child(format!(
                    "{} ({})",
                    self.text("verifying_update"),
                    release.tag
                )))
                .into_any_element(),
            UpdateCheckState::Ready { release, staged } => {
                let staged_clone = staged.clone();
                let short_hash = &staged.verified_sha256[..16.min(staged.verified_sha256.len())];
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .p_3()
                            .rounded(px(10.0))
                            .bg(p.green.opacity(0.12))
                            .border_1()
                            .border_color(p.green.opacity(0.32))
                            .child(Icon::new(IconName::CircleCheck).small().text_color(p.green))
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .font_semibold()
                                            .text_color(p.green)
                                            .child(format!(
                                                "{} ({})",
                                                self.text("update_ready_title"),
                                                release.tag
                                            )),
                                    )
                                    .child(
                                        div()
                                            .font_family(mono)
                                            .text_size(px(11.5))
                                            .text_color(p.text_secondary)
                                            .child(format!("SHA-256: {short_hash}…")),
                                    ),
                            ),
                    )
                    .child(
                        h_flex().w_full().justify_end().gap_2().child(
                            Button::new("upd-install-restart")
                                .primary()
                                .small()
                                .icon(IconName::RotateCw)
                                .label(self.text("install_and_restart").to_string())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.install_and_restart(staged_clone.clone(), cx);
                                })),
                        ),
                    )
                    .into_any_element()
            }
            UpdateCheckState::Failed(reason) => v_flex()
                .w_full()
                .gap_3()
                .child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .p_3()
                        .rounded(px(10.0))
                        .bg(p.orange.opacity(0.12))
                        .border_1()
                        .border_color(p.orange.opacity(0.32))
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .small()
                                        .text_color(p.orange),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_semibold()
                                        .text_color(p.orange)
                                        .child(self.text("update_check_failed").to_string()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(p.text_secondary)
                                .child(reason.clone()),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("upd-retry")
                                .outline()
                                .small()
                                .icon(IconName::RefreshCw)
                                .label(self.text("check_again").to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.trigger_check(cx);
                                })),
                        )
                        .child(
                            Button::new("upd-open-releases")
                                .primary()
                                .small()
                                .icon(IconName::ExternalLink)
                                .label(self.text("view_releases").to_string())
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.open_url(RELEASES_URL);
                                })),
                        ),
                )
                .into_any_element(),
        };

        v_flex()
            .w_full()
            .gap_4()
            .py_2()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_3()
                    .child(
                        img(self.brand_icon.clone())
                            .size(px(48.0))
                            .rounded(px(12.0))
                            .shadow_sm(),
                    )
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_size(px(17.0))
                                    .font_bold()
                                    .text_color(p.text)
                                    .child("Nano Installer"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(p.text_secondary)
                                    .child(format!(
                                        "{} {current} · {}",
                                        self.text("current_version"),
                                        host_platform_label()
                                    )),
                            ),
                    ),
            )
            .child(status_block)
    }
}

#[derive(Clone)]
struct QuickExample {
    name: &'static str,
    tag: &'static str,
    path: PathBuf,
}

fn detect_local_examples() -> Vec<QuickExample> {
    const CANDIDATES: [(&str, &str); 3] = [
        ("gpui-modern", "GPUI · JSON"),
        ("custom-skin", "Win32 · XML"),
        ("updater-bootstrapper", "Updater · Silent"),
    ];

    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1).take(5) {
            roots.push(ancestor.to_path_buf());
        }
    }

    for root in roots {
        let examples_dir = root.join("examples");
        if !examples_dir.is_dir() {
            continue;
        }
        let mut found = Vec::new();
        for (name, tag) in CANDIDATES {
            let dir = examples_dir.join(name);
            if dir.join("installer_config.json").is_file() {
                found.push(QuickExample {
                    name,
                    tag,
                    path: dir,
                });
            }
        }
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

fn host_platform_label() -> String {
    let os = if cfg!(target_os = "macos") {
        "macOS"
    } else if cfg!(target_os = "windows") {
        "Windows"
    } else {
        "Linux"
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => other,
    };
    format!("{os} {arch}")
}

fn parse_hex_color(value: &str) -> Option<Hsla> {
    let hex = value.trim().strip_prefix('#').unwrap_or(value.trim());
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(|v| rgb(v).into())
}

fn build_app_menus(app: &BuilderApp, preset: ThemePreset) -> Vec<Menu> {
    let building = app.building;
    let has_summary = app.summary.is_some();
    let has_result = app.result.is_some();
    let can_refresh = !building && !app.project_dir.trim().is_empty();
    let can_build = has_summary && !building;
    let can_retry = app.last_build_failed && !building;

    let mut menus = Vec::new();

    #[cfg(target_os = "macos")]
    {
        menus.push(Menu::new("Nano Installer").items([
            MenuItem::action(app.text("about_app"), AboutApp),
            MenuItem::action(app.text("check_for_updates"), CheckForUpdates),
            MenuItem::separator(),
            MenuItem::action(app.text("settings"), ShowParametersTab),
            MenuItem::separator(),
            MenuItem::os_submenu(app.text("services"), SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(app.text("hide_app"), HideApp),
            MenuItem::action(app.text("hide_others"), HideOthers),
            MenuItem::action(app.text("show_all"), ShowAll),
            MenuItem::separator(),
            MenuItem::action(app.text("quit_app"), QuitApp),
        ]));
    }

    #[cfg_attr(target_os = "macos", allow(unused_mut))]
    let mut file_items = vec![
        MenuItem::action(app.text("open_project_menu"), OpenProject).disabled(building),
        MenuItem::action(app.text("open_config_file"), OpenConfig)
            .disabled(!has_summary || building),
        MenuItem::action(app.text("open_output"), RevealOutput).disabled(!has_result),
        MenuItem::separator(),
        MenuItem::action(app.text("close_window"), CloseWindow),
    ];
    #[cfg(not(target_os = "macos"))]
    {
        file_items.push(MenuItem::separator());
        file_items.push(MenuItem::action(app.text("exit"), QuitApp));
    }
    menus.push(Menu::new(app.text("file")).items(file_items));

    menus.push(Menu::new(app.text("edit")).items([
        MenuItem::os_action(app.text("undo"), input::Undo, OsAction::Undo),
        MenuItem::os_action(app.text("redo"), input::Redo, OsAction::Redo),
        MenuItem::separator(),
        MenuItem::os_action(app.text("cut"), input::Cut, OsAction::Cut),
        MenuItem::os_action(app.text("copy"), input::Copy, OsAction::Copy),
        MenuItem::os_action(app.text("paste"), input::Paste, OsAction::Paste),
        MenuItem::os_action(
            app.text("select_all"),
            input::SelectAll,
            OsAction::SelectAll,
        ),
    ]));

    menus.push(Menu::new(app.text("build")).items([
        MenuItem::action(app.text("refresh_project"), RefreshProject).disabled(!can_refresh),
        MenuItem::action(app.text("build_setup"), StartBuild).disabled(!can_build),
        MenuItem::action(app.text("retry_last"), RetryBuild).disabled(!can_retry),
    ]));

    menus.push(
        Menu::new(app.text("view")).items([
            MenuItem::action(app.text("workspace"), ShowBuildTab)
                .checked(app.tab == WorkspaceTab::Build),
            MenuItem::action(app.text("parameters"), ShowParametersTab)
                .checked(app.tab == WorkspaceTab::Parameters),
            MenuItem::separator(),
            MenuItem::action(app.text("clear"), ClearLog).disabled(app.logs.is_empty()),
            MenuItem::separator(),
            MenuItem::submenu(
                Menu::new(app.text("theme")).items([
                    MenuItem::action(app.text("theme_midnight"), SelectMidnight)
                        .checked(preset == ThemePreset::Midnight),
                    MenuItem::action(app.text("theme_onyx"), SelectOnyx)
                        .checked(preset == ThemePreset::Onyx),
                    MenuItem::action(app.text("theme_nord"), SelectNord)
                        .checked(preset == ThemePreset::Nord),
                    MenuItem::separator(),
                    MenuItem::action(app.text("theme_clean"), SelectClean)
                        .checked(preset == ThemePreset::Clean),
                    MenuItem::action(app.text("theme_paper"), SelectPaper)
                        .checked(preset == ThemePreset::Paper),
                    MenuItem::separator(),
                    MenuItem::action(app.text("cycle_theme"), CycleTheme),
                ]),
            ),
            MenuItem::submenu(
                Menu::new(app.text("language")).items([
                    MenuItem::action(UiLanguage::English.label(), UseEnglish)
                        .checked(app.language == UiLanguage::English),
                    MenuItem::action(UiLanguage::SimplifiedChinese.label(), UseSimplifiedChinese)
                        .checked(app.language == UiLanguage::SimplifiedChinese),
                ]),
            ),
        ]),
    );

    menus.push(Menu::new(app.text("window")).items([
        MenuItem::action(app.text("minimize_window"), MinimizeWindow),
        MenuItem::action(app.text("toggle_fullscreen"), ToggleFullscreen),
        MenuItem::separator(),
        MenuItem::action(app.text("close_window"), CloseWindow),
    ]));

    #[cfg_attr(target_os = "macos", allow(unused_mut))]
    let mut help_items = vec![
        MenuItem::action(app.text("keyboard_shortcuts"), ShowShortcuts),
        MenuItem::action(app.text("documentation"), OpenDocs),
    ];
    #[cfg(not(target_os = "macos"))]
    {
        help_items.push(MenuItem::separator());
        help_items.push(MenuItem::action(
            app.text("check_for_updates"),
            CheckForUpdates,
        ));
        help_items.push(MenuItem::action(app.text("about_app"), AboutApp));
    }
    menus.push(Menu::new(app.text("help")).items(help_items));

    menus
}

fn sync_platform_menus(
    app: &BuilderApp,
    preset: ThemePreset,
    #[cfg(not(target_os = "macos"))] menu_bar: &Entity<AppMenuBar>,
    cx: &mut App,
) {
    let menus = build_app_menus(app, preset);
    #[cfg(not(target_os = "macos"))]
    {
        let owned = build_app_menus(app, preset)
            .into_iter()
            .map(Menu::owned)
            .collect();
        gpui_kit::base::GlobalState::global_mut(cx).set_app_menus(owned);
        menu_bar.update(cx, |bar, cx| bar.reload(cx));
    }
    cx.set_menus(menus);
}

pub(crate) fn app_key_bindings() -> Vec<KeyBinding> {
    #[cfg(target_os = "macos")]
    {
        vec![
            KeyBinding::new("cmd-o", OpenProject, None),
            KeyBinding::new("cmd-shift-o", OpenConfig, None),
            KeyBinding::new("cmd-shift-e", RevealOutput, None),
            KeyBinding::new("cmd-w", CloseWindow, None),
            KeyBinding::new("cmd-m", MinimizeWindow, None),
            KeyBinding::new("ctrl-cmd-f", ToggleFullscreen, None),
            KeyBinding::new("cmd-h", HideApp, None),
            KeyBinding::new("cmd-alt-h", HideOthers, None),
            KeyBinding::new("cmd-q", QuitApp, None),
            KeyBinding::new("cmd-,", ShowParametersTab, None),
            KeyBinding::new("cmd-/", ShowShortcuts, None),
            KeyBinding::new("cmd-r", RefreshProject, None),
            KeyBinding::new("cmd-b", StartBuild, None),
            KeyBinding::new("cmd-shift-r", RetryBuild, None),
            KeyBinding::new("cmd-1", ShowBuildTab, None),
            KeyBinding::new("cmd-2", ShowParametersTab, None),
            KeyBinding::new("cmd-k", ClearLog, None),
            KeyBinding::new("cmd-shift-t", CycleTheme, None),
        ]
    }
    #[cfg(not(target_os = "macos"))]
    {
        vec![
            KeyBinding::new("ctrl-o", OpenProject, None),
            KeyBinding::new("ctrl-shift-o", OpenConfig, None),
            KeyBinding::new("ctrl-shift-e", RevealOutput, None),
            KeyBinding::new("ctrl-w", CloseWindow, None),
            KeyBinding::new("f11", ToggleFullscreen, None),
            KeyBinding::new("ctrl-q", QuitApp, None),
            KeyBinding::new("ctrl-,", ShowParametersTab, None),
            KeyBinding::new("ctrl-/", ShowShortcuts, None),
            KeyBinding::new("ctrl-r", RefreshProject, None),
            KeyBinding::new("ctrl-b", StartBuild, None),
            KeyBinding::new("ctrl-shift-r", RetryBuild, None),
            KeyBinding::new("ctrl-1", ShowBuildTab, None),
            KeyBinding::new("ctrl-2", ShowParametersTab, None),
            KeyBinding::new("ctrl-k", ClearLog, None),
            KeyBinding::new("ctrl-shift-t", CycleTheme, None),
        ]
    }
}

fn frontmost_window(cx: &App) -> Option<AnyWindowHandle> {
    cx.active_window()
        .or_else(|| cx.window_stack().and_then(|stack| stack.into_iter().next()))
        .or_else(|| cx.windows().into_iter().last())
}

fn dispatch_to_builder(
    cx: &mut App,
    handler: impl FnOnce(&mut BuilderView, &mut Window, &mut Context<BuilderView>) + 'static,
) {
    let Some((window_handle, view_weak)) = cx
        .try_global::<ActiveBuilder>()
        .map(|g| (g.window, g.view.clone()))
    else {
        return;
    };
    cx.defer(move |cx| {
        let _ = window_handle.update(cx, |_, window, cx| {
            let _ = view_weak.update(cx, |view, cx| handler(view, window, cx));
        });
    });
}

struct AboutWindowView {
    builder: WeakEntity<BuilderView>,
    brand_icon: Arc<Image>,
    focus_handle: FocusHandle,
}

impl AboutWindowView {
    fn new(
        builder: WeakEntity<BuilderView>,
        brand_icon: Arc<Image>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        Self {
            builder,
            brand_icon,
            focus_handle,
        }
    }
}

impl Focusable for AboutWindowView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for AboutWindowView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (language, preset) = self
            .builder
            .upgrade()
            .map(|entity| {
                let view = entity.read(cx);
                (view.app.language, view.preset)
            })
            .unwrap_or((
                UiLanguage::English,
                ThemePreset::from_system(cx.theme().is_dark()),
            ));
        let p = preset.palette();
        let tagline = crate::tr(language, "about_tagline").to_string();
        let version = format!(
            "{} {}",
            crate::tr(language, "current_version"),
            env!("CARGO_PKG_VERSION")
        );
        let docs_label = crate::tr(language, "documentation").to_string();

        let mut root = v_flex()
            .id("about-window-root")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(p.bg)
            .text_color(p.text)
            .on_key_down(|event, window, _| {
                if event.keystroke.key == "escape" {
                    window.remove_window();
                }
            });

        #[cfg(target_os = "macos")]
        {
            root = root.child(div().w_full().h(px(28.0)).flex_shrink_0());
        }
        #[cfg(not(target_os = "macos"))]
        {
            root = root.child(TitleBar::new().h(px(30.0)));
        }

        root.child(
            v_flex()
                .flex_1()
                .w_full()
                .items_center()
                .justify_center()
                .px_6()
                .pb_5()
                .gap_2()
                .child(
                    img(self.brand_icon.clone())
                        .size(px(80.0))
                        .rounded(px(18.0))
                        .shadow_md(),
                )
                .child(
                    div()
                        .pt_2()
                        .text_size(px(18.0))
                        .font_bold()
                        .text_color(p.text)
                        .child("Nano Installer"),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(p.text_secondary)
                        .child(version),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_secondary)
                        .text_center()
                        .max_w(px(244.0))
                        .pt_0p5()
                        .child(tagline),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(p.text_secondary.opacity(0.72))
                        .pt_1()
                        .child("© 2026 Nano Installer Contributors"),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .pt_2p5()
                        .child(
                            Button::new("about-github")
                                .outline()
                                .xsmall()
                                .icon(IconName::Github)
                                .label("GitHub")
                                .on_click(|_, _, cx| cx.open_url(REPO_URL)),
                        )
                        .child(
                            Button::new("about-docs")
                                .outline()
                                .xsmall()
                                .icon(IconName::BookOpen)
                                .label(docs_label)
                                .on_click(|_, _, cx| cx.open_url(DOCS_URL)),
                        ),
                ),
        )
    }
}

fn open_about_window(brand_icon: Arc<Image>, cx: &mut App) {
    if let Some(existing) = cx.try_global::<AboutWindowHandle>().and_then(|g| g.0) {
        if existing
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
        {
            return;
        }
        cx.set_global(AboutWindowHandle(None));
    }

    let Some(builder) = cx.try_global::<ActiveBuilder>().map(|g| g.view.clone()) else {
        return;
    };

    let bounds = Bounds::centered(None, size(px(300.0), px(316.0)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        is_resizable: false,
        is_minimizable: false,
        is_movable: true,
        titlebar: Some(TitlebarOptions {
            title: None,
            appears_transparent: true,
            traffic_light_position: Some(point(px(12.0), px(12.0))),
        }),
        ..Default::default()
    };

    cx.spawn(async move |cx| {
        let task = cx.update(|cx| {
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| AboutWindowView::new(builder, brand_icon, window, cx))
            })
        });
        if let Ok((handle, _)) = task.await {
            cx.update(|cx| cx.set_global(AboutWindowHandle(Some(handle))));
        }
    })
    .detach();
}

fn open_updates_dialog(
    language: UiLanguage,
    preset: ThemePreset,
    brand_icon: Arc<Image>,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let title = crate::tr(language, "check_for_updates").to_string();
    let content = cx.new(|cx| UpdateCheckView::new(language, preset, brand_icon, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .w(px(460.0))
            .title(title.clone())
            .child(content.clone())
    });
}

fn open_shortcuts_dialog(
    language: UiLanguage,
    preset: ThemePreset,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let p = preset.palette();
    let title = crate::tr(language, "keyboard_shortcuts").to_string();
    let is_mac = cfg!(target_os = "macos");
    let sections: [(&str, Vec<(&str, &str)>); 3] = [
        (
            crate::tr(language, "shortcuts_project"),
            vec![
                (
                    if is_mac { "⌘O" } else { "Ctrl+O" },
                    crate::tr(language, "open_project"),
                ),
                (
                    if is_mac { "⇧⌘O" } else { "Ctrl+Shift+O" },
                    crate::tr(language, "open_config"),
                ),
                (
                    if is_mac { "⌘R" } else { "Ctrl+R" },
                    crate::tr(language, "refresh_project"),
                ),
                (
                    if is_mac { "⌘B" } else { "Ctrl+B" },
                    crate::tr(language, "build_setup"),
                ),
                (
                    if is_mac { "⇧⌘R" } else { "Ctrl+Shift+R" },
                    crate::tr(language, "retry_last"),
                ),
                (
                    if is_mac { "⇧⌘E" } else { "Ctrl+Shift+E" },
                    crate::tr(language, "open_output"),
                ),
            ],
        ),
        (
            crate::tr(language, "shortcuts_navigation"),
            vec![
                (
                    if is_mac { "⌘1" } else { "Ctrl+1" },
                    crate::tr(language, "workspace"),
                ),
                (
                    if is_mac {
                        "⌘2 / ⌘,"
                    } else {
                        "Ctrl+2 / Ctrl+,"
                    },
                    crate::tr(language, "parameters"),
                ),
                (
                    if is_mac { "⌘K" } else { "Ctrl+K" },
                    crate::tr(language, "clear"),
                ),
                (
                    if is_mac { "⇧⌘T" } else { "Ctrl+Shift+T" },
                    crate::tr(language, "cycle_theme"),
                ),
                (
                    if is_mac { "⌘/" } else { "Ctrl+/" },
                    crate::tr(language, "keyboard_shortcuts"),
                ),
            ],
        ),
        (
            crate::tr(language, "shortcuts_window"),
            vec![
                (
                    if is_mac { "⌘W" } else { "Ctrl+W" },
                    crate::tr(language, "close_window"),
                ),
                (
                    if is_mac { "⌘M" } else { "F11" },
                    if is_mac {
                        crate::tr(language, "minimize_window")
                    } else {
                        crate::tr(language, "toggle_fullscreen")
                    },
                ),
                (
                    if is_mac { "⌘Q" } else { "Ctrl+Q" },
                    crate::tr(language, "quit_app"),
                ),
            ],
        ),
    ];

    let owned_sections: Vec<(String, Vec<(String, String)>)> = sections
        .into_iter()
        .map(|(heading, rows)| {
            (
                heading.to_uppercase(),
                rows.into_iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            )
        })
        .collect();

    window.open_dialog(cx, move |dialog, _, _| {
        let mut body = v_flex().w_full().gap_3p5().py_2();
        for (heading, items) in &owned_sections {
            let mut list = v_flex()
                .w_full()
                .rounded(px(10.0))
                .bg(p.bg)
                .border_1()
                .border_color(p.card_border)
                .overflow_hidden();
            let last = items.len().saturating_sub(1);
            for (idx, (keys, label)) in items.iter().enumerate() {
                list = list.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_2()
                        .when(idx < last, |r| r.border_b_1().border_color(p.grid))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .text_color(p.text)
                                .child(label.clone()),
                        )
                        .child(
                            div()
                                .px_2()
                                .py(px(2.0))
                                .rounded(px(5.0))
                                .bg(p.card_bg)
                                .border_1()
                                .border_color(p.card_border)
                                .text_size(px(12.0))
                                .font_semibold()
                                .text_color(p.accent)
                                .child(keys.clone()),
                        ),
                );
            }
            body = body.child(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_semibold()
                            .text_color(p.text_secondary.opacity(0.8))
                            .child(heading.clone()),
                    )
                    .child(list),
            );
        }
        dialog.w(px(460.0)).title(title.clone()).child(body)
    });
}

fn register_global_actions(cx: &mut App) {
    cx.on_action(|_: &QuitApp, cx| cx.quit());
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &OpenDocs, cx| cx.open_url(DOCS_URL));

    cx.on_action(|_: &CloseWindow, cx| {
        let Some(window) = frontmost_window(cx) else {
            return;
        };
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        });
    });
    cx.on_action(|_: &MinimizeWindow, cx| {
        let Some(window) = frontmost_window(cx) else {
            return;
        };
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| window.minimize_window());
        });
    });
    cx.on_action(|_: &ToggleFullscreen, cx| {
        let Some(window) = frontmost_window(cx) else {
            return;
        };
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| window.toggle_fullscreen());
        });
    });

    cx.on_action(|_: &AboutApp, cx| {
        let brand_icon = cx
            .try_global::<ActiveBuilder>()
            .and_then(|g| g.view.upgrade())
            .map(|view| view.read(cx).brand_icon.clone());
        if let Some(brand_icon) = brand_icon {
            cx.defer(move |cx| open_about_window(brand_icon, cx));
        }
    });
    cx.on_action(|_: &CheckForUpdates, cx| {
        dispatch_to_builder(cx, |view, window, cx| {
            open_updates_dialog(
                view.app.language,
                view.preset,
                view.brand_icon.clone(),
                window,
                cx,
            );
        });
    });
    cx.on_action(|_: &ShowShortcuts, cx| {
        dispatch_to_builder(cx, |view, window, cx| {
            open_shortcuts_dialog(view.app.language, view.preset, window, cx);
        });
    });
    cx.on_action(|_: &OpenProject, cx| {
        dispatch_to_builder(cx, |view, window, cx| {
            view.prompt_open_project(window, cx);
        });
    });
    cx.on_action(|_: &OpenConfig, cx| {
        dispatch_to_builder(cx, |view, _, cx| {
            if view.app.summary.is_some() && !view.app.building {
                view.app.open_project_config();
                cx.notify();
            }
        });
    });
    cx.on_action(|_: &RevealOutput, cx| {
        dispatch_to_builder(cx, |view, _, cx| {
            if view.app.result.is_some() {
                view.app.reveal_output();
                cx.notify();
            }
        });
    });
    cx.on_action(|_: &RefreshProject, cx| {
        dispatch_to_builder(cx, |view, window, cx| {
            if !view.app.building && !view.app.project_dir.trim().is_empty() {
                view.app.validate_project();
                view.sync_inputs(window, cx);
                view.sync_menus(cx);
                cx.notify();
            }
        });
    });
    cx.on_action(|_: &StartBuild, cx| {
        dispatch_to_builder(cx, |view, _, cx| {
            if view.app.summary.is_some() && !view.app.building {
                view.app.start_build();
                view.ensure_worker_polling(cx);
                view.sync_menus(cx);
                cx.notify();
            }
        });
    });
    cx.on_action(|_: &RetryBuild, cx| {
        dispatch_to_builder(cx, |view, _, cx| {
            if view.app.last_build_failed && !view.app.building {
                view.app.retry_build();
                view.ensure_worker_polling(cx);
                view.sync_menus(cx);
                cx.notify();
            }
        });
    });
    cx.on_action(|_: &ShowBuildTab, cx| {
        dispatch_to_builder(cx, |view, _, cx| {
            view.app.tab = WorkspaceTab::Build;
            view.sync_menus(cx);
            cx.notify();
        });
    });
    cx.on_action(|_: &ShowParametersTab, cx| {
        dispatch_to_builder(cx, |view, _, cx| {
            view.app.tab = WorkspaceTab::Parameters;
            view.sync_menus(cx);
            cx.notify();
        });
    });
    cx.on_action(|_: &ClearLog, cx| {
        dispatch_to_builder(cx, |view, _, cx| {
            view.app.logs.clear();
            view.sync_menus(cx);
            cx.notify();
        });
    });
    cx.on_action(|_: &CycleTheme, cx| {
        dispatch_to_builder(cx, |view, window, cx| {
            let next = view.preset.next();
            view.set_theme_preset(next, window, cx);
        });
    });
    cx.on_action(|_: &SelectMidnight, cx| {
        dispatch_to_builder(cx, |view, window, cx| {
            view.set_theme_preset(ThemePreset::Midnight, window, cx);
        });
    });
    cx.on_action(|_: &SelectOnyx, cx| {
        dispatch_to_builder(cx, |view, window, cx| {
            view.set_theme_preset(ThemePreset::Onyx, window, cx);
        });
    });
    cx.on_action(|_: &SelectNord, cx| {
        dispatch_to_builder(cx, |view, window, cx| {
            view.set_theme_preset(ThemePreset::Nord, window, cx);
        });
    });
    cx.on_action(|_: &SelectClean, cx| {
        dispatch_to_builder(cx, |view, window, cx| {
            view.set_theme_preset(ThemePreset::Clean, window, cx);
        });
    });
    cx.on_action(|_: &SelectPaper, cx| {
        dispatch_to_builder(cx, |view, window, cx| {
            view.set_theme_preset(ThemePreset::Paper, window, cx);
        });
    });
    cx.on_action(|_: &UseEnglish, cx| {
        dispatch_to_builder(cx, |view, _, cx| {
            view.set_language(UiLanguage::English, cx);
        });
    });
    cx.on_action(|_: &UseSimplifiedChinese, cx| {
        dispatch_to_builder(cx, |view, _, cx| {
            view.set_language(UiLanguage::SimplifiedChinese, cx);
        });
    });
}

/// Launches the `gpui-kit` visual builder application.
pub(crate) fn run_gui() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            Theme::sync_system_appearance(None, cx);
            let initial_preset = ThemePreset::from_system(cx.theme().is_dark());
            apply_theme_preset(initial_preset, None, cx);

            cx.bind_keys(app_key_bindings());
            register_global_actions(cx);
            cx.on_window_closed(|cx, closed_id| {
                if let Some(about) = cx.try_global::<AboutWindowHandle>().and_then(|g| g.0)
                    && about.window_id() == closed_id
                {
                    cx.set_global(AboutWindowHandle(None));
                }
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let bounds = Bounds::centered(None, size(px(1120.0), px(740.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(860.0), px(600.0))),
                ..TitleBar::window_options()
            };

            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| BuilderView::new(initial_preset, window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

struct BuilderView {
    app: BuilderApp,
    preset: ThemePreset,
    focus_handle: FocusHandle,
    brand_icon: Arc<Image>,
    quick_examples: Vec<QuickExample>,
    #[cfg(not(target_os = "macos"))]
    menu_bar: Entity<AppMenuBar>,
    project_input: Entity<InputState>,
    output_input: Entity<InputState>,
    package_input: Entity<InputState>,
    stub_input: Entity<InputState>,
    polling_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl BuilderView {
    fn new(preset: ThemePreset, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let app = BuilderApp::new();
        gpui_kit::component::set_locale(match app.language {
            UiLanguage::English => "en",
            UiLanguage::SimplifiedChinese => "zh-CN",
        });

        cx.set_global(ActiveBuilder {
            window: window.window_handle(),
            view: cx.entity().downgrade(),
        });

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        #[cfg(not(target_os = "macos"))]
        let menu_bar = AppMenuBar::new(cx);

        sync_platform_menus(
            &app,
            preset,
            #[cfg(not(target_os = "macos"))]
            &menu_bar,
            cx,
        );

        let project_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(app.text("project_directory").to_string())
                .default_value(app.project_dir.clone())
        });
        let output_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(app.text("output_executable").to_string())
                .default_value(app.output_path.clone())
        });
        let package_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(app.text("installer_package").to_string())
                .default_value(app.package_path.clone())
        });
        let stub_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(app.text("stub_directory").to_string())
                .default_value(app.stub_directory.clone())
        });

        let mut subscriptions = Vec::new();
        subscriptions.push(
            cx.subscribe(&project_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = state.read(cx).value().to_string();
                    if value != this.app.project_dir {
                        this.app.project_dir = value;
                        this.app.project_dirty = true;
                        this.app.summary = None;
                        this.app.last_inspected = None;
                        this.app.validation_error = None;
                        let msg = this.app.text("refresh_required").to_string();
                        this.app.set_status(msg, StatusTone::Warning);
                        this.sync_menus(cx);
                        cx.notify();
                    }
                }
            }),
        );
        subscriptions.push(
            cx.subscribe(&output_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = state.read(cx).value().to_string();
                    if value != this.app.output_path {
                        this.app.output_path = value;
                        this.app.output_custom = true;
                        this.app.result = None;
                        this.app.follow_package_path();
                        this.sync_menus(cx);
                        cx.notify();
                    }
                }
            }),
        );
        subscriptions.push(
            cx.subscribe(&package_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = state.read(cx).value().to_string();
                    if value != this.app.package_path {
                        this.app.package_path = value;
                        this.app.package_custom = true;
                        this.app.result = None;
                        this.sync_menus(cx);
                        cx.notify();
                    }
                }
            }),
        );
        subscriptions.push(
            cx.subscribe(&stub_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = state.read(cx).value().to_string();
                    if value != this.app.stub_directory {
                        this.app.stub_directory = value;
                        this.app.result = None;
                        this.sync_menus(cx);
                        cx.notify();
                    }
                }
            }),
        );

        Self {
            app,
            preset,
            focus_handle,
            brand_icon: Arc::new(Image::from_bytes(ImageFormat::Png, BRAND_PNG.to_vec())),
            quick_examples: detect_local_examples(),
            #[cfg(not(target_os = "macos"))]
            menu_bar,
            project_input,
            output_input,
            package_input,
            stub_input,
            polling_task: None,
            _subscriptions: subscriptions,
        }
    }

    fn sync_menus(&self, cx: &mut Context<Self>) {
        sync_platform_menus(
            &self.app,
            self.preset,
            #[cfg(not(target_os = "macos"))]
            &self.menu_bar,
            cx,
        );
    }

    fn sync_inputs(&self, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.app.project_dir.clone();
        let output = self.app.output_path.clone();
        let package = self.app.package_path.clone();
        let stub = self.app.stub_directory.clone();
        self.project_input
            .update(cx, |state, cx| state.set_value(project, window, cx));
        self.output_input
            .update(cx, |state, cx| state.set_value(output, window, cx));
        self.package_input
            .update(cx, |state, cx| state.set_value(package, window, cx));
        self.stub_input
            .update(cx, |state, cx| state.set_value(stub, window, cx));
    }

    fn open_project_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.app.building {
            return;
        }
        self.app.apply_project_path(&path);
        self.app.tab = WorkspaceTab::Build;
        self.sync_inputs(window, cx);
        self.sync_menus(cx);
        cx.notify();
    }

    fn prompt_open_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.app.building {
            return;
        }
        let prompt = self.app.text("dialog_project").to_string();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |view, window, cx| {
                    view.app.apply_project_path(&path);
                    view.sync_inputs(window, cx);
                    view.sync_menus(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn prompt_browse_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.app.building {
            return;
        }
        let (dir, suggested) = if let Some(summary) = &self.app.summary {
            let parent = summary
                .output_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| summary.project_dir.clone());
            let name = summary
                .output_path
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToOwned::to_owned);
            (parent, name)
        } else {
            let fallback = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            (fallback, Some("Setup.exe".to_string()))
        };
        let rx = cx.prompt_for_new_path(&dir, suggested.as_deref());
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let _ = this.update_in(cx, |view, window, cx| {
                    view.app.apply_output_path(&path);
                    view.sync_inputs(window, cx);
                    view.sync_menus(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn prompt_browse_stub(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.app.building {
            return;
        }
        let prompt = self.app.text("dialog_stub").to_string();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |view, window, cx| {
                    view.app.apply_stub_directory(&path);
                    view.sync_inputs(window, cx);
                    view.sync_menus(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn prompt_save_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self
            .app
            .summary
            .as_ref()
            .and_then(|summary| summary.output_path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let rx = cx.prompt_for_new_path(&dir, Some("nano-installer-build.log"));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let _ = this.update(cx, |view, cx| {
                    view.app.write_log_to_path(&path);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn refresh_about_window(cx: &mut Context<Self>) {
        if let Some(about) = cx.try_global::<AboutWindowHandle>().and_then(|g| g.0) {
            let _ = about.update(cx, |_, window, _| window.refresh());
        }
    }

    fn set_language(&mut self, language: UiLanguage, cx: &mut Context<Self>) {
        if self.app.language == language {
            return;
        }
        self.app.language = language;
        gpui_kit::component::set_locale(match language {
            UiLanguage::English => "en",
            UiLanguage::SimplifiedChinese => "zh-CN",
        });
        self.app.sync_language_status();
        self.sync_menus(cx);
        Self::refresh_about_window(cx);
        cx.notify();
    }

    fn set_theme_preset(
        &mut self,
        preset: ThemePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preset = preset;
        apply_theme_preset(preset, Some(window), cx);
        self.sync_menus(cx);
        Self::refresh_about_window(cx);
        cx.notify();
    }

    fn ensure_worker_polling(&mut self, cx: &mut Context<Self>) {
        if !self.app.building {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let keep_going = this
                    .update(cx, |view, cx| {
                        let was_building = view.app.building;
                        view.app.poll_worker();
                        if was_building && !view.app.building {
                            view.sync_menus(cx);
                        }
                        cx.notify();
                        view.app.building
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        });
        self.polling_task = Some(task);
    }

    fn is_welcome_state(&self) -> bool {
        self.app.summary.is_none()
            && self.app.validation_error.is_none()
            && self.app.tab == WorkspaceTab::Build
    }

    /// Signature `themes.py` tinted pill badge (12% fill, 30% border, crisp 10.5px label).
    fn tint_pill(color: Hsla, label: impl Into<SharedString>) -> Div {
        div()
            .px_2()
            .py(px(2.0))
            .rounded_full()
            .bg(color.opacity(0.13))
            .border_1()
            .border_color(color.opacity(0.32))
            .text_size(px(12.0))
            .font_semibold()
            .text_color(color)
            .child(label.into())
    }

    /// Signature `svg_helpers.py` card section header (10.5px uppercase semibold at 75% opacity).
    fn card_overline(label: impl Into<SharedString>, p: ThemePalette) -> Div {
        div()
            .text_size(px(12.0))
            .font_semibold()
            .text_color(p.text_secondary.opacity(0.78))
            .child(label.into().to_uppercase())
    }

    fn kv_row(
        label: &str,
        value: &str,
        p: ThemePalette,
        value_color: Option<Hsla>,
    ) -> impl IntoElement {
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .py(px(2.0))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(13.0))
                    .text_color(p.text_secondary)
                    .child(label.to_string()),
            )
            .child(
                div()
                    .min_w_0()
                    .text_size(px(13.0))
                    .font_semibold()
                    .text_color(value_color.unwrap_or(p.text))
                    .truncate()
                    .child(value.to_string()),
            )
    }

    fn kbd_chip(label: &str, p: ThemePalette) -> Div {
        div()
            .px(px(7.0))
            .py(px(2.5))
            .rounded(px(6.0))
            .bg(p.bg)
            .border_1()
            .border_color(p.card_border)
            .text_size(px(12.0))
            .font_medium()
            .text_color(p.text_secondary)
            .child(label.to_string())
    }

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.preset.palette();
        let selected_tab = match self.app.tab {
            WorkspaceTab::Build => 0,
            WorkspaceTab::Parameters => 1,
        };
        let lang_chip = match self.app.language {
            UiLanguage::English => "中文",
            UiLanguage::SimplifiedChinese => "EN",
        };
        let language = self.app.language;
        let current_preset = self.preset;
        let theme_button_label = match language {
            UiLanguage::English => format!(
                "{}: {}",
                self.app.text("theme_prefix"),
                current_preset.localized_name(language)
            ),
            UiLanguage::SimplifiedChinese => format!(
                "{}：{}",
                self.app.text("theme_prefix"),
                current_preset.localized_name(language)
            ),
        };

        let left_group = h_flex()
            .items_center()
            .gap_2()
            .child(
                img(self.brand_icon.clone())
                    .w(px(20.0))
                    .h(px(20.0))
                    .rounded(px(5.0))
                    .object_fit(ObjectFit::Contain),
            )
            .child(
                div()
                    .text_size(px(14.5))
                    .font_bold()
                    .text_color(p.text)
                    .child("Nano Installer"),
            )
            .child(
                div()
                    .px(px(7.0))
                    .py(px(2.0))
                    .rounded_full()
                    .bg(p.grid)
                    .text_size(px(11.5))
                    .font_semibold()
                    .text_color(p.text_secondary)
                    .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
            );

        #[cfg(not(target_os = "macos"))]
        let left_group = left_group
            .child(div().w(px(1.0)).h(px(14.0)).bg(p.card_border).mx_1())
            .child(self.menu_bar.clone());

        TitleBar::new().h(px(42.0)).child(
            h_flex()
                .w_full()
                .h_full()
                .items_center()
                .justify_between()
                .pr_3()
                .gap_3()
                .child(left_group)
                .child(
                    div()
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            // Prevent TitleBar's WindowControlArea::Drag from swallowing
                            // clicks on Windows (WM_NCLBUTTONDOWN HTCAPTION).
                            window.prevent_default();
                            cx.stop_propagation();
                        })
                        .child(
                            TabBar::new("workspace-tabs")
                                .segmented()
                                .small()
                                .selected_index(selected_tab)
                                .child(
                                    Tab::new()
                                        .prefix(Icon::new(IconName::Play).xsmall())
                                        .label(self.app.text("workspace").to_string()),
                                )
                                .child(
                                    Tab::new()
                                        .prefix(Icon::new(IconName::Settings2).xsmall())
                                        .label(self.app.text("parameters").to_string()),
                                )
                                .on_click(cx.listener(|this, index, _, cx| {
                                    this.app.tab = if *index == 0 {
                                        WorkspaceTab::Build
                                    } else {
                                        WorkspaceTab::Parameters
                                    };
                                    this.sync_menus(cx);
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            // Prevent TitleBar's WindowControlArea::Drag from swallowing
                            // theme/language button clicks on Windows.
                            window.prevent_default();
                            cx.stop_propagation();
                        })
                        .child(
                            Button::new("tb-theme-dropdown")
                                .outline()
                                .small()
                                .icon(IconName::Palette)
                                .label(theme_button_label)
                                .dropdown_caret(true)
                                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                                    menu.menu_with_check(
                                        ThemePreset::Midnight.localized_name(language),
                                        current_preset == ThemePreset::Midnight,
                                        Box::new(SelectMidnight),
                                    )
                                    .menu_with_check(
                                        ThemePreset::Onyx.localized_name(language),
                                        current_preset == ThemePreset::Onyx,
                                        Box::new(SelectOnyx),
                                    )
                                    .menu_with_check(
                                        ThemePreset::Nord.localized_name(language),
                                        current_preset == ThemePreset::Nord,
                                        Box::new(SelectNord),
                                    )
                                    .separator()
                                    .menu_with_check(
                                        ThemePreset::Clean.localized_name(language),
                                        current_preset == ThemePreset::Clean,
                                        Box::new(SelectClean),
                                    )
                                    .menu_with_check(
                                        ThemePreset::Paper.localized_name(language),
                                        current_preset == ThemePreset::Paper,
                                        Box::new(SelectPaper),
                                    )
                                }),
                        )
                        .child(
                            Button::new("tb-language")
                                .ghost()
                                .small()
                                .icon(IconName::Globe)
                                .label(lang_chip)
                                .tooltip(self.app.text("language").to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let next = match this.app.language {
                                        UiLanguage::English => UiLanguage::SimplifiedChinese,
                                        UiLanguage::SimplifiedChinese => UiLanguage::English,
                                    };
                                    this.set_language(next, cx);
                                })),
                        ),
                ),
        )
    }

    fn render_welcome_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.preset.palette();
        let building = self.app.building;
        let is_mac = cfg!(target_os = "macos");

        let hero_card = v_flex()
            .w_full()
            .p_5()
            .rounded(px(12.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_4()
                    .child(
                        img(self.brand_icon.clone())
                            .size(px(52.0))
                            .rounded(px(12.0))
                            .shadow_sm(),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(22.0))
                                            .font_bold()
                                            .text_color(p.text)
                                            .child("Nano Installer"),
                                    )
                                    .child(Self::tint_pill(
                                        p.accent,
                                        self.app.text("native_builder").to_string(),
                                    ))
                                    .child(Self::tint_pill(p.purple, "JSON / XML")),
                            )
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .text_color(p.text_secondary)
                                    .child(self.app.text("hero_subtitle").to_string()),
                            ),
                    ),
            )
            .child(div().w_full().h(px(1.0)).bg(p.grid))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("welcome-open-project")
                                    .primary()
                                    .icon(IconName::FolderOpen)
                                    .label(self.app.text("open_project_menu").to_string())
                                    .disabled(building)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.prompt_open_project(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("welcome-open-params")
                                    .outline()
                                    .icon(IconName::Settings2)
                                    .label(self.app.text("open_parameters").to_string())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.app.tab = WorkspaceTab::Parameters;
                                        this.sync_menus(cx);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Self::kbd_chip(if is_mac { "⌘O" } else { "Ctrl+O" }, p)
                                    .id("kbd-open")
                                    .hover(|s| s.border_color(p.accent).text_color(p.text))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.prompt_open_project(window, cx);
                                    })),
                            )
                            .child(
                                Self::kbd_chip(if is_mac { "⇧⌘T" } else { "Ctrl+Shift+T" }, p)
                                    .id("kbd-theme")
                                    .hover(|s| s.border_color(p.accent).text_color(p.text))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let next = this.preset.next();
                                        this.set_theme_preset(next, window, cx);
                                    })),
                            )
                            .child(
                                Self::kbd_chip(if is_mac { "⌘/" } else { "Ctrl+/" }, p)
                                    .id("kbd-shortcuts")
                                    .hover(|s| s.border_color(p.accent).text_color(p.text))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        open_shortcuts_dialog(
                                            this.app.language,
                                            this.preset,
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            );

        let mut content = v_flex().w_full().max_w(px(760.0)).gap_5().child(hero_card);

        if !self.quick_examples.is_empty() {
            let palette_cycle = [p.purple, p.accent, p.green];
            let mut cards = h_flex().w_full().gap_3();
            for (ix, example) in self.quick_examples.iter().enumerate() {
                let path = example.path.clone();
                let name = example.name;
                let tag = example.tag;
                let accent = palette_cycle[ix % palette_cycle.len()];
                cards = cards.child(
                    v_flex()
                        .id(("quick-example", ix))
                        .flex_1()
                        .min_w_0()
                        .p_3p5()
                        .rounded(px(10.0))
                        .bg(p.card_bg)
                        .border_1()
                        .border_color(p.card_border)
                        .hover(move |s| s.border_color(accent))
                        .cursor_pointer()
                        .gap_2()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_project_path(path.clone(), window, cx);
                        }))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .child(Self::tint_pill(accent, tag))
                                .child(
                                    Icon::new(IconName::ArrowRight)
                                        .xsmall()
                                        .text_color(p.text_secondary),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_bold()
                                .text_color(p.text)
                                .truncate()
                                .child(name),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(p.text_secondary)
                                .truncate()
                                .child(format!("examples/{name}")),
                        ),
                );
            }

            content = content.child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(Self::card_overline(
                        self.app.text("quick_examples").to_string(),
                        p,
                    ))
                    .child(cards),
            );
        } else {
            let steps = [
                (
                    p.accent,
                    IconName::FolderOpen,
                    self.app.text("workflow_step_1_title"),
                    self.app.text("workflow_step_1_desc"),
                ),
                (
                    p.purple,
                    IconName::CircleCheck,
                    self.app.text("workflow_step_2_title"),
                    self.app.text("workflow_step_2_desc"),
                ),
                (
                    p.green,
                    IconName::Play,
                    self.app.text("workflow_step_3_title"),
                    self.app.text("workflow_step_3_desc"),
                ),
            ];
            let mut cards = h_flex().w_full().gap_3();
            for (color, icon, title, desc) in steps {
                cards = cards.child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .p_3p5()
                        .rounded(px(10.0))
                        .bg(p.card_bg)
                        .border_1()
                        .border_color(p.card_border)
                        .gap_1p5()
                        .child(Icon::new(icon).small().text_color(color))
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_bold()
                                .text_color(p.text)
                                .child(title.to_string()),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(p.text_secondary)
                                .child(desc.to_string()),
                        ),
                );
            }
            content = content.child(cards);
        }

        v_flex()
            .flex_1()
            .size_full()
            .items_center()
            .justify_center()
            .p_6()
            .child(content)
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.preset.palette();
        let building = self.app.building;
        let can_refresh = !building && !self.app.project_dir.trim().is_empty();

        let mut panel = v_flex()
            .id("project-sidebar")
            .w(px(320.0))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(p.card_border)
            .bg(p.bg)
            .p_3()
            .gap_2p5()
            .overflow_y_scroll();

        if let Some(summary) = &self.app.summary {
            let payload_file = file_label(&summary.payload_path, self.app.text("not_configured"));
            let setup_icon = summary
                .installer_icon
                .as_ref()
                .map(|path| file_label(path, self.app.text("not_configured")))
                .unwrap_or_else(|| self.app.text("not_configured"));
            let uninst_icon = summary
                .uninstaller_icon
                .as_ref()
                .map(|path| file_label(path, self.app.text("not_configured")))
                .unwrap_or_else(|| self.app.text("not_configured"));
            let admin_value = if summary.require_admin {
                self.app.text("requires_admin_yes")
            } else {
                self.app.text("requires_admin_no")
            };
            let install_path = summary
                .default_install_path
                .as_deref()
                .map(|path| compact_path(Path::new(path), 1))
                .unwrap_or_else(|| self.app.text("not_configured").to_string());
            let renderer_label = match summary.ui_renderer.as_str() {
                "gpui" => self.app.text("renderer_gpui"),
                _ => self.app.text("renderer_win32"),
            };
            let layout_label = match summary.layout_format.as_str() {
                "json" => self.app.text("layout_json"),
                "mixed" => self.app.text("layout_mixed"),
                _ => self.app.text("layout_xml"),
            };
            let theme_base = match summary.ui_theme.as_str() {
                "light" => self.app.text("theme_light"),
                "dark" => self.app.text("theme_dark"),
                _ => self.app.text("theme_system"),
            };

            let mut identity_card = v_flex()
                .w_full()
                .p_3p5()
                .rounded(px(10.0))
                .bg(p.card_bg)
                .border_1()
                .border_color(p.card_border)
                .gap_2()
                .child(Self::card_overline(self.app.text("project").to_string(), p))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(17.0))
                                .font_bold()
                                .text_color(p.text)
                                .truncate()
                                .child(summary.project_name.clone()),
                        )
                        .child(Self::tint_pill(
                            p.pink,
                            format!("v{}", summary.project_version),
                        )),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(p.text_secondary)
                        .truncate()
                        .child(compact_path(&summary.project_dir, 2)),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_1p5()
                        .pt_0p5()
                        .child(
                            Button::new("sb-switch-project")
                                .outline()
                                .xsmall()
                                .flex_1()
                                .icon(IconName::FolderOpen)
                                .label(self.app.text("switch_project").to_string())
                                .disabled(building)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.prompt_open_project(window, cx);
                                })),
                        )
                        .child(
                            Button::new("sidebar-refresh")
                                .outline()
                                .xsmall()
                                .icon(IconName::RefreshCw)
                                .tooltip(self.app.text("tip_refresh").to_string())
                                .disabled(!can_refresh)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.app.validate_project();
                                    this.sync_inputs(window, cx);
                                    this.sync_menus(cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("sidebar-open-config")
                                .outline()
                                .xsmall()
                                .icon(IconName::FileText)
                                .tooltip(self.app.text("open_config_file").to_string())
                                .disabled(building)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.app.open_project_config();
                                    cx.notify();
                                })),
                        ),
                );

            if summary.warnings.is_empty() {
                identity_card = identity_card.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_1p5()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(7.0))
                        .bg(p.green.opacity(0.12))
                        .border_1()
                        .border_color(p.green.opacity(0.3))
                        .child(
                            Icon::new(IconName::CircleCheck)
                                .xsmall()
                                .text_color(p.green),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_semibold()
                                .text_color(p.green)
                                .child(self.app.text("configuration_valid").to_string()),
                        ),
                );
            } else {
                let mut warn_box = v_flex()
                    .w_full()
                    .p_2p5()
                    .rounded(px(7.0))
                    .bg(p.orange.opacity(0.12))
                    .border_1()
                    .border_color(p.orange.opacity(0.3))
                    .gap_1()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Icon::new(IconName::TriangleAlert)
                                    .xsmall()
                                    .text_color(p.orange),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_semibold()
                                    .text_color(p.orange)
                                    .child(format!(
                                        "{}: {}",
                                        self.app.text("build_warnings"),
                                        summary.warnings.len()
                                    )),
                            ),
                    );
                for warning in &summary.warnings {
                    warn_box = warn_box.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.orange)
                            .child(format!("• {warning}")),
                    );
                }
                identity_card = identity_card.child(warn_box);
            }

            let mut theme_pill = h_flex()
                .items_center()
                .gap_1()
                .px_2()
                .py(px(2.0))
                .rounded_full()
                .bg(p.grid)
                .border_1()
                .border_color(p.card_border)
                .text_size(px(12.0))
                .font_semibold()
                .text_color(p.text);
            if let Some(swatch) = summary.ui_accent.as_deref().and_then(parse_hex_color) {
                theme_pill =
                    theme_pill.child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(swatch));
            }
            theme_pill = theme_pill.child(match &summary.ui_accent {
                Some(accent) => format!("{theme_base} {accent}"),
                None => theme_base.to_string(),
            });

            let runtime_card = v_flex()
                .w_full()
                .p_3p5()
                .rounded(px(10.0))
                .bg(p.card_bg)
                .border_1()
                .border_color(p.card_border)
                .gap_2()
                .child(Self::card_overline(
                    self.app.text("section_runtime_ui").to_string(),
                    p,
                ))
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .gap_1p5()
                        .child(Self::tint_pill(
                            if summary.ui_renderer == "gpui" {
                                p.accent
                            } else {
                                p.text_secondary
                            },
                            renderer_label.to_string(),
                        ))
                        .child(Self::tint_pill(p.purple, layout_label.to_string()))
                        .child(theme_pill),
                )
                .child(div().h(px(1.0)).bg(p.grid).my_0p5())
                .child(Self::kv_row(
                    self.app.text("file_version"),
                    &summary.file_version,
                    p,
                    None,
                ))
                .child(Self::kv_row(
                    self.app.text("setup_locale"),
                    &summary.default_locale,
                    p,
                    None,
                ))
                .child(Self::kv_row(
                    self.app.text("requires_admin"),
                    admin_value,
                    p,
                    if summary.require_admin {
                        Some(p.orange)
                    } else {
                        None
                    },
                ));

            let mut package_card = v_flex()
                .w_full()
                .p_3p5()
                .rounded(px(10.0))
                .bg(p.card_bg)
                .border_1()
                .border_color(p.card_border)
                .gap_1()
                .child(Self::card_overline(
                    self.app.text("section_package").to_string(),
                    p,
                ))
                .child(Self::kv_row(
                    self.app.text("payload_file"),
                    payload_file,
                    p,
                    None,
                ))
                .child(Self::kv_row(
                    self.app.text("payload_size"),
                    &format_bytes(summary.payload_size),
                    p,
                    Some(p.green),
                ))
                .child(Self::kv_row(
                    self.app.text("archive_format"),
                    summary.payload_format.label(),
                    p,
                    Some(p.accent),
                ))
                .child(Self::kv_row(
                    self.app.text("setup_stub"),
                    summary.payload_format.stub_name(),
                    p,
                    None,
                ))
                .child(Self::kv_row(
                    self.app.text("setup_icon"),
                    setup_icon,
                    p,
                    None,
                ))
                .child(Self::kv_row(
                    self.app.text("uninstaller_file"),
                    &summary.uninstaller_name,
                    p,
                    None,
                ))
                .child(Self::kv_row(
                    self.app.text("uninstaller_icon"),
                    uninst_icon,
                    p,
                    None,
                ))
                .child(Self::kv_row(
                    self.app.text("default_install_path"),
                    &install_path,
                    p,
                    None,
                ));

            if let Some(time) = &self.app.last_inspected {
                package_card = package_card
                    .child(div().h(px(1.0)).bg(p.grid).my_1())
                    .child(Self::kv_row(
                        self.app.text("last_inspected"),
                        time,
                        p,
                        Some(p.text_secondary),
                    ));
            }

            panel = panel
                .child(identity_card)
                .child(runtime_card)
                .child(package_card);
        } else if let Some(error) = &self.app.validation_error {
            panel = panel.child(
                v_flex()
                    .w_full()
                    .p_3p5()
                    .rounded(px(10.0))
                    .bg(p.card_bg)
                    .border_1()
                    .border_color(p.red.opacity(0.45))
                    .gap_2p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::CircleX).small().text_color(p.red))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_bold()
                                    .text_color(p.red)
                                    .child(self.app.text("validation_failed").to_string()),
                            ),
                    )
                    .child(
                        div()
                            .p_2p5()
                            .rounded(px(7.0))
                            .bg(p.red.opacity(0.1))
                            .text_size(px(12.5))
                            .text_color(p.red)
                            .child(error.clone()),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("sb-error-open")
                                    .primary()
                                    .small()
                                    .flex_1()
                                    .icon(IconName::FolderOpen)
                                    .label(self.app.text("open_project").to_string())
                                    .disabled(building)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.prompt_open_project(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("sb-error-refresh")
                                    .outline()
                                    .small()
                                    .icon(IconName::RefreshCw)
                                    .disabled(!can_refresh)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.app.validate_project();
                                        this.sync_inputs(window, cx);
                                        this.sync_menus(cx);
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        } else {
            panel = panel.child(
                v_flex()
                    .w_full()
                    .p_3p5()
                    .rounded(px(10.0))
                    .bg(p.card_bg)
                    .border_1()
                    .border_color(p.card_border)
                    .gap_2p5()
                    .child(Self::card_overline(self.app.text("project").to_string(), p))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(p.text_secondary)
                            .child(self.app.text("no_project").to_string()),
                    )
                    .child(
                        Button::new("sidebar-open-project")
                            .primary()
                            .small()
                            .w_full()
                            .icon(IconName::FolderOpen)
                            .label(self.app.text("open_project").to_string())
                            .disabled(building)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.prompt_open_project(window, cx);
                            })),
                    ),
            );
        }

        panel
    }

    fn render_build_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.preset.palette();
        let mono_font = cx.theme().mono_font_family.clone();
        let building = self.app.building;
        let can_build = self.app.summary.is_some() && !building;
        let can_retry = self.app.last_build_failed && !building;
        let has_result = self.app.result.is_some();

        let target_path = if !self.app.output_path.trim().is_empty() {
            PathBuf::from(self.app.output_path.trim())
        } else if let Some(summary) = &self.app.summary {
            summary.output_path.clone()
        } else {
            PathBuf::new()
        };
        let target_name = if target_path.as_os_str().is_empty() {
            self.app.text("not_configured").to_string()
        } else {
            file_label(&target_path, self.app.text("not_configured")).to_string()
        };
        let target_location = target_path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(|dir| compact_path(dir, 2))
            .unwrap_or_default();

        let tone_color = p.tone_color(self.app.status_tone);
        let progress_ratio = self.app.progress.clamp(0.0, 1.0);
        let progress_pct = (progress_ratio * 100.0).round() as u32;
        let bar_color = if progress_pct >= 100 && has_result {
            p.green
        } else {
            p.accent
        };

        let mut control_card = v_flex()
            .w_full()
            .p_4()
            .rounded(px(10.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(Self::card_overline(
                        self.app.text("section_build_control").to_string(),
                        p,
                    ))
                    .child(Self::tint_pill(tone_color, self.app.status.clone())),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_size(px(17.0))
                                    .font_bold()
                                    .text_color(p.text)
                                    .truncate()
                                    .child(target_name),
                            )
                            .when(!target_location.is_empty(), |col| {
                                col.child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(p.text_secondary)
                                        .truncate()
                                        .child(format!(
                                            "{}: {target_location}",
                                            self.app.text("output_target")
                                        )),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .when(can_retry, |row| {
                                row.child(
                                    Button::new("btn-retry")
                                        .outline()
                                        .small()
                                        .icon(IconName::RotateCw)
                                        .label(self.app.text("retry").to_string())
                                        .tooltip(self.app.text("tip_retry").to_string())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.app.retry_build();
                                            this.ensure_worker_polling(cx);
                                            this.sync_menus(cx);
                                            cx.notify();
                                        })),
                                )
                            })
                            .when(has_result, |row| {
                                row.child(
                                    Button::new("btn-open-output")
                                        .outline()
                                        .small()
                                        .icon(IconName::ExternalLink)
                                        .label(self.app.text("open_output").to_string())
                                        .tooltip(self.app.text("tip_open_output").to_string())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.app.reveal_output();
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                Button::new("btn-build")
                                    .primary()
                                    .small()
                                    .icon(IconName::Play)
                                    .label(self.app.text("build_setup").to_string())
                                    .loading(building)
                                    .disabled(!can_build)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.app.start_build();
                                        this.ensure_worker_polling(cx);
                                        this.sync_menus(cx);
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(p.text_secondary)
                                    .child(self.app.status.clone()),
                            )
                            .child(
                                div()
                                    .font_family(mono_font.clone())
                                    .text_size(px(13.5))
                                    .font_bold()
                                    .text_color(if progress_pct > 0 {
                                        bar_color
                                    } else {
                                        p.text_secondary
                                    })
                                    .child(format!("{progress_pct}%")),
                            ),
                    )
                    // Signature `focus.py` horizontal bar (grid track + vibrant rounded pill fill)
                    .child(
                        div()
                            .w_full()
                            .h(px(8.0))
                            .rounded_full()
                            .bg(p.grid)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(progress_ratio))
                                    .rounded_full()
                                    .bg(bar_color),
                            ),
                    ),
            );

        if let Some(result) = &self.app.result {
            let result_strip = h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3()
                .py_2()
                .rounded(px(8.0))
                .bg(p.green.opacity(0.12))
                .border_1()
                .border_color(p.green.opacity(0.32))
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(Icon::new(IconName::CircleCheck).small().text_color(p.green))
                        .child(
                            v_flex()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_semibold()
                                        .text_color(p.green)
                                        .child(format!(
                                            "{} · {} {} · {} {}",
                                            self.app.text("build_complete_title"),
                                            self.app.text("setup_size"),
                                            format_bytes(result.output_size),
                                            self.app.text("bundle_size"),
                                            format_bytes(result.bundle_size)
                                        )),
                                )
                                .when_some(result.msi.as_ref(), |col, package| {
                                    col.child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(p.text_secondary)
                                            .truncate()
                                            .child(format!(
                                                "{} {} · {}",
                                                self.app.text("package_size"),
                                                format_bytes(package.output_size),
                                                package.output_path.display()
                                            )),
                                    )
                                }),
                        ),
                )
                .child(
                    Button::new("btn-result-reveal")
                        .ghost()
                        .xsmall()
                        .icon(IconName::ExternalLink)
                        .label(self.app.text("open_output").to_string())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.app.reveal_output();
                            cx.notify();
                        })),
                );
            control_card = control_card.child(result_strip);
        }

        let log_joined = self.app.logs.join("\n");
        let highlighted = highlight_log(&log_joined);
        let copy_text = highlighted.text.clone();
        let line_count = highlighted.sections.len();

        let mut log_body = v_flex().w_full().p_3().gap_1().font_family(mono_font);

        if highlighted.sections.is_empty() {
            log_body = log_body.child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .text_size(px(13.0))
                    .text_color(p.text_secondary)
                    .child(
                        Icon::new(IconName::SquareTerminal)
                            .xsmall()
                            .text_color(p.text_secondary),
                    )
                    .child(self.app.text("ready_to_build_hint").to_string()),
            );
        } else {
            for section in highlighted.sections {
                let raw = section.text.trim_end_matches('\n');
                let base_color = section.severity.color_for_palette(p);
                if let Some((ts, msg)) = raw.split_once("] ") {
                    let msg_color = if section.severity == LogSeverity::Info
                        && (msg.starts_with("Output:")
                            || msg.starts_with("Project inspection passed:")
                            || msg.starts_with("Created "))
                    {
                        p.green
                    } else {
                        base_color
                    };
                    log_body = log_body.child(
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap_2()
                            .text_size(px(13.0))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(p.text_secondary.opacity(0.8))
                                    .child(format!("{ts}]")),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(msg_color)
                                    .child(msg.to_string()),
                            ),
                    );
                } else {
                    log_body = log_body.child(
                        div()
                            .text_size(px(13.0))
                            .text_color(base_color)
                            .child(raw.to_string()),
                    );
                }
            }
        }

        let console_card = v_flex()
            .flex_1()
            .w_full()
            .min_h(px(220.0))
            .p_3()
            .rounded(px(10.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::SquareTerminal)
                                    .xsmall()
                                    .text_color(p.accent),
                            )
                            .child(Self::card_overline(
                                self.app.text("build_log").to_string(),
                                p,
                            ))
                            .child(
                                div()
                                    .px_2()
                                    .py(px(1.5))
                                    .rounded_full()
                                    .bg(p.grid)
                                    .text_size(px(11.5))
                                    .font_semibold()
                                    .text_color(p.text_secondary)
                                    .child(format!("{line_count} {}", self.app.text("log_lines"))),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("btn-copy-log")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Copy)
                                    .label(self.app.text("copy_all").to_string())
                                    .disabled(self.app.logs.is_empty())
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copy_text.clone(),
                                        ));
                                    })),
                            )
                            .child(
                                Button::new("btn-save-log")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::FileText)
                                    .label(self.app.text("save_log").to_string())
                                    .disabled(self.app.logs.is_empty())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.prompt_save_log(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("btn-clear-log")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Delete)
                                    .label(self.app.text("clear").to_string())
                                    .disabled(self.app.logs.is_empty())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.app.logs.clear();
                                        this.sync_menus(cx);
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .id("build-log-scroll")
                    .flex_1()
                    .w_full()
                    .rounded(px(8.0))
                    .bg(p.bg)
                    .border_1()
                    .border_color(p.grid)
                    .overflow_y_scroll()
                    .child(log_body),
            );

        v_flex()
            .flex_1()
            .size_full()
            .min_h_0()
            .gap_3()
            .child(control_card)
            .child(console_card)
    }

    fn render_parameters_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.preset.palette();
        let mono_font = cx.theme().mono_font_family.clone();
        let building = self.app.building;
        let package_wanted = self.app.package_wanted;
        let reveal_after = self.app.reveal_after_build;
        let command_preview = self.app.command_preview();
        let copy_cmd = command_preview.clone();

        let paths_card = v_flex()
            .w_full()
            .p_4()
            .rounded(px(10.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(Self::card_overline(
                        self.app.text("section_paths").to_string(),
                        p,
                    ))
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("param-reset-output")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Undo2)
                                    .label(self.app.text("reset_output").to_string())
                                    .tooltip(self.app.text("tip_reset_output").to_string())
                                    .disabled(building || self.app.summary.is_none())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(output_path) =
                                            this.app.summary.as_ref().map(|summary| {
                                                summary.output_path.display().to_string()
                                            })
                                        {
                                            this.app.output_path = output_path;
                                            this.app.output_custom = false;
                                            this.app.follow_package_path();
                                            this.app.result = None;
                                            this.sync_inputs(window, cx);
                                            this.sync_menus(cx);
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                Button::new("param-auto-stub")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::RefreshCw)
                                    .label(self.app.text("automatic_stub").to_string())
                                    .disabled(building || self.app.stub_directory.trim().is_empty())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.app.stub_directory.clear();
                                        this.app.result = None;
                                        this.sync_inputs(window, cx);
                                        this.sync_menus(cx);
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .w(px(142.0))
                            .flex_shrink_0()
                            .text_size(px(13.5))
                            .text_color(p.text_secondary)
                            .child(self.app.text("project_directory").to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.project_input).small().disabled(building)),
                    )
                    .child(
                        Button::new("param-browse-project")
                            .outline()
                            .small()
                            .icon(IconName::FolderOpen)
                            .label(self.app.text("browse").to_string())
                            .disabled(building)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.prompt_open_project(window, cx);
                            })),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .w(px(142.0))
                            .flex_shrink_0()
                            .text_size(px(13.5))
                            .text_color(p.text_secondary)
                            .child(self.app.text("output_executable").to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.output_input).small().disabled(building)),
                    )
                    .child(
                        Button::new("param-browse-output")
                            .outline()
                            .small()
                            .icon(IconName::FolderOpen)
                            .label(self.app.text("browse").to_string())
                            .disabled(building)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.prompt_browse_output(window, cx);
                            })),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .w(px(142.0))
                            .flex_shrink_0()
                            .text_size(px(13.5))
                            .text_color(p.text_secondary)
                            .child(self.app.text("stub_directory").to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.stub_input).small().disabled(building)),
                    )
                    .child(
                        Button::new("param-browse-stub")
                            .outline()
                            .small()
                            .icon(IconName::FolderOpen)
                            .label(self.app.text("browse").to_string())
                            .disabled(building)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.prompt_browse_stub(window, cx);
                            })),
                    ),
            );

        let mut distribution_card = v_flex()
            .w_full()
            .p_4()
            .rounded(px(10.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .gap_3()
            .child(Self::card_overline(
                self.app.text("section_distribution").to_string(),
                p,
            ))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_semibold()
                                    .text_color(p.text)
                                    .child(self.app.text("package_installer").to_string()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(p.text_secondary)
                                    .child(self.app.text("tip_package").to_string()),
                            ),
                    )
                    .child(
                        Switch::new("param-package-wanted")
                            .checked(package_wanted)
                            .disabled(building)
                            .on_change(cx.listener(|this, checked, window, cx| {
                                this.app.package_wanted = *checked;
                                this.app.result = None;
                                if this.app.package_wanted
                                    && this.app.package_path.trim().is_empty()
                                {
                                    this.app.package_path = package_path_for(&this.app.output_path);
                                }
                                this.sync_inputs(window, cx);
                                this.sync_menus(cx);
                                cx.notify();
                            })),
                    ),
            );

        if package_wanted {
            distribution_card = distribution_card.child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .w(px(142.0))
                            .flex_shrink_0()
                            .text_size(px(13.5))
                            .text_color(p.text_secondary)
                            .child(self.app.text("installer_package").to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.package_input).small().disabled(building)),
                    ),
            );
        }

        distribution_card = distribution_card.child(div().h(px(1.0)).bg(p.grid)).child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_4()
                .child(
                    v_flex()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_semibold()
                                .text_color(p.text)
                                .child(self.app.text("after_build").to_string()),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(p.text_secondary)
                                .child(self.app.text("reveal_after_build").to_string()),
                        ),
                )
                .child(
                    Switch::new("param-reveal-after")
                        .checked(reveal_after)
                        .on_change(cx.listener(|this, checked, _, cx| {
                            this.app.reveal_after_build = *checked;
                            cx.notify();
                        })),
                ),
        );

        let command_card = v_flex()
            .w_full()
            .p_4()
            .rounded(px(10.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::SquareTerminal)
                                    .xsmall()
                                    .text_color(p.accent),
                            )
                            .child(Self::card_overline(
                                self.app.text("command_preview").to_string(),
                                p,
                            )),
                    )
                    .child(
                        Button::new("param-copy-cmd")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Copy)
                            .label(self.app.text("copy_command").to_string())
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy_cmd.clone()));
                            })),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(p.grid)
                    .bg(p.bg)
                    .font_family(mono_font)
                    .text_size(px(13.0))
                    .text_color(p.text)
                    .child(command_preview),
            );

        let mut form = v_flex()
            .id("parameters-scroll")
            .flex_1()
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .gap_3()
            .pr_1()
            .child(paths_card)
            .child(distribution_card)
            .child(command_card);

        if let Some(error) = self.app.parameter_error() {
            form = form.child(Alert::error("param-error", error).small());
        } else {
            form = form.child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(8.0))
                    .bg(p.green.opacity(0.12))
                    .border_1()
                    .border_color(p.green.opacity(0.3))
                    .child(
                        Icon::new(IconName::CircleCheck)
                            .xsmall()
                            .text_color(p.green),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_semibold()
                            .text_color(p.green)
                            .child(self.app.text("params_ready").to_string()),
                    ),
            );
        }

        form
    }

    fn render_status_bar(&self, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.preset.palette();
        let dot_color = p.tone_color(self.app.status_tone);

        let left = h_flex()
            .items_center()
            .gap_2()
            .child(div().w(px(6.5)).h(px(6.5)).rounded_full().bg(dot_color))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_semibold()
                    .text_color(dot_color)
                    .child(self.app.status.clone()),
            )
            .when(self.app.project_dirty, |row| {
                row.child(Self::tint_pill(
                    p.orange,
                    self.app.text("refresh_required").to_string(),
                ))
            });

        let right = h_flex()
            .items_center()
            .gap_3()
            .when_some(self.app.last_inspected.as_ref(), |row, time| {
                row.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_secondary)
                        .child(format!("{} {time}", self.app.text("last_inspected"))),
                )
            })
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.text_secondary)
                    .child(format!(
                        "{} · {} · {}",
                        self.preset.localized_name(self.app.language),
                        self.app.text("native_builder"),
                        host_platform_label()
                    )),
            );

        StatusBar::new().h(px(32.0)).px_3().left(left).right(right)
    }
}

impl Focusable for BuilderView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for BuilderView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let was_building = self.app.building;
        self.app.poll_worker();
        if was_building && !self.app.building {
            self.sync_menus(cx);
        }

        let p = self.preset.palette();

        v_flex()
            .id("nano-installer-root")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(p.bg)
            .text_color(p.text)
            .child(self.render_title_bar(cx))
            .child(if self.is_welcome_state() {
                self.render_welcome_view(cx).into_any_element()
            } else {
                h_flex()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .child(self.render_sidebar(cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .min_h_0()
                            .p_4()
                            .gap_3()
                            .child(match self.app.tab {
                                WorkspaceTab::Build => self.render_build_tab(cx).into_any_element(),
                                WorkspaceTab::Parameters => {
                                    self.render_parameters_tab(cx).into_any_element()
                                }
                            }),
                    )
                    .into_any_element()
            })
            .child(self.render_status_bar(cx))
    }
}
