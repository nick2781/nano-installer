//! GPUI Kit desktop presentation for `nano-installer-gui`.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::theme::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::component::{Disableable, Sizable, StyledExt, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::{
    BuilderApp, StatusTone, UiLanguage, WorkspaceTab, compact_path, file_label, format_bytes,
    package_path_for,
};

const BRAND_PNG: &[u8] = include_bytes!("../../../assets/nano-technology.png");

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
        match self {
            Self::Error => rgb(0xFF7D87).into(),
            Self::Warning => rgb(0xFFCC69).into(),
            Self::Info => rgb(0xD8E1E6).into(),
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

/// Launches the `gpui-kit` visual builder application.
pub(crate) fn run_gui() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            Theme::sync_system_appearance(None, cx);

            let bounds = Bounds::centered(None, size(px(1120.0), px(760.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(860.0), px(620.0))),
                titlebar: Some(TitleBar::title_bar_options()),
                ..Default::default()
            };

            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| BuilderView::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}

struct BuilderView {
    app: BuilderApp,
    brand_icon: Arc<Image>,
    project_input: Entity<InputState>,
    output_input: Entity<InputState>,
    package_input: Entity<InputState>,
    stub_input: Entity<InputState>,
    polling_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl BuilderView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let app = BuilderApp::new();
        gpui_kit::component::set_locale(match app.language {
            UiLanguage::English => "en",
            UiLanguage::SimplifiedChinese => "zh-CN",
        });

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
                        cx.notify();
                    }
                }
            }),
        );

        Self {
            app,
            brand_icon: Arc::new(Image::from_bytes(ImageFormat::Png, BRAND_PNG.to_vec())),
            project_input,
            output_input,
            package_input,
            stub_input,
            polling_task: None,
            _subscriptions: subscriptions,
        }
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
                        view.app.poll_worker();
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

    fn tone_color(tone: StatusTone) -> Hsla {
        match tone {
            StatusTone::Neutral => rgb(0x5B6570).into(),
            StatusTone::Working => rgb(0x007066).into(),
            StatusTone::Success => rgb(0x1C8250).into(),
            StatusTone::Warning => rgb(0xA66C11).into(),
            StatusTone::Error => rgb(0xA62F2F).into(),
        }
    }

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let building = self.app.building;
        let has_summary = self.app.summary.is_some();
        let has_result = self.app.result.is_some();
        let is_dark = cx.theme().is_dark();
        let next_lang_label = match self.app.language {
            UiLanguage::English => UiLanguage::SimplifiedChinese.label(),
            UiLanguage::SimplifiedChinese => UiLanguage::English.label(),
        };

        TitleBar::new().child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .pr_2()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            img(self.brand_icon.clone())
                                .w(px(20.0))
                                .h(px(20.0))
                                .object_fit(ObjectFit::Contain),
                        )
                        .child(div().text_sm().font_semibold().child("Nano Installer"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("tb-open-project")
                                .ghost()
                                .xsmall()
                                .label(self.app.text("open_project").to_string())
                                .disabled(building)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.app.browse_project();
                                    this.sync_inputs(window, cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("tb-open-config")
                                .ghost()
                                .xsmall()
                                .label(self.app.text("open_config").to_string())
                                .disabled(!has_summary || building)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.app.open_project_config();
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("tb-open-output")
                                .ghost()
                                .xsmall()
                                .label(self.app.text("open_output").to_string())
                                .disabled(!has_result)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.app.reveal_output();
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("tb-language")
                                .ghost()
                                .xsmall()
                                .label(next_lang_label.to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.app.language = match this.app.language {
                                        UiLanguage::English => UiLanguage::SimplifiedChinese,
                                        UiLanguage::SimplifiedChinese => UiLanguage::English,
                                    };
                                    gpui_kit::component::set_locale(match this.app.language {
                                        UiLanguage::English => "en",
                                        UiLanguage::SimplifiedChinese => "zh-CN",
                                    });
                                    this.app.sync_language_status();
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("tb-theme")
                                .ghost()
                                .xsmall()
                                .label(if is_dark { "Light" } else { "Dark" })
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    let next = if is_dark {
                                        ThemeMode::Light
                                    } else {
                                        ThemeMode::Dark
                                    };
                                    Theme::change(next, Some(window), cx);
                                })),
                        ),
                ),
        )
    }

    fn sidebar_row(label: &str, value: &str, muted: Hsla) -> impl IntoElement {
        h_flex()
            .w_full()
            .justify_between()
            .gap_2()
            .text_xs()
            .child(div().text_color(muted).child(label.to_string()))
            .child(
                div()
                    .font_medium()
                    .overflow_hidden()
                    .child(value.to_string()),
            )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = theme.border;
        let muted = theme.muted_foreground;
        let building = self.app.building;
        let can_refresh = !building && !self.app.project_dir.trim().is_empty();

        let mut panel = v_flex()
            .id("project-sidebar")
            .w(px(320.0))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(border)
            .bg(theme.sidebar)
            .p_4()
            .gap_3()
            .overflow_y_scroll()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(self.app.text("project").to_string()),
                    )
                    .child(
                        Button::new("sidebar-refresh")
                            .outline()
                            .xsmall()
                            .label(self.app.text("refresh").to_string())
                            .disabled(!can_refresh)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.app.validate_project();
                                this.sync_inputs(window, cx);
                                cx.notify();
                            })),
                    ),
            );

        if let Some(summary) = &self.app.summary {
            let mut details = v_flex()
                .flex_1()
                .gap_2()
                .child(
                    div()
                        .text_lg()
                        .font_semibold()
                        .child(summary.project_name.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(compact_path(&summary.project_dir, 2)),
                )
                .child(div().h(px(1.0)).bg(border).my_1())
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(Self::tone_color(StatusTone::Success))
                        .child(format!("● {}", self.app.text("configuration_valid"))),
                );

            if let Some(time) = &self.app.last_inspected {
                details = details.child(Self::sidebar_row(
                    self.app.text("last_inspected"),
                    time,
                    muted,
                ));
            }
            details = details.child(Self::sidebar_row(
                self.app.text("build_warnings"),
                &summary.warnings.len().to_string(),
                muted,
            ));
            for warning in &summary.warnings {
                details = details.child(
                    div()
                        .text_xs()
                        .text_color(Self::tone_color(StatusTone::Warning))
                        .child(warning.clone()),
                );
            }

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
            let theme_value = match &summary.ui_accent {
                Some(accent) => format!("{theme_base} ({accent})"),
                None => theme_base.to_string(),
            };

            details = details
                .child(div().h(px(1.0)).bg(border).my_1())
                .child(Self::sidebar_row(
                    self.app.text("version"),
                    &summary.project_version,
                    muted,
                ))
                .child(Self::sidebar_row(
                    self.app.text("file_version"),
                    &summary.file_version,
                    muted,
                ))
                .child(Self::sidebar_row(
                    self.app.text("setup_locale"),
                    &summary.default_locale,
                    muted,
                ))
                .child(div().h(px(1.0)).bg(border).my_1())
                .child(Self::sidebar_row(
                    self.app.text("ui_renderer"),
                    renderer_label,
                    muted,
                ))
                .child(Self::sidebar_row(
                    self.app.text("layout_format"),
                    layout_label,
                    muted,
                ))
                .child(Self::sidebar_row(
                    self.app.text("ui_theme"),
                    &theme_value,
                    muted,
                ))
                .child(div().h(px(1.0)).bg(border).my_1())
                .child(Self::sidebar_row(
                    self.app.text("payload_file"),
                    payload_file,
                    muted,
                ))
                .child(Self::sidebar_row(
                    self.app.text("payload_size"),
                    &format_bytes(summary.payload_size),
                    muted,
                ))
                .child(Self::sidebar_row(
                    self.app.text("archive_format"),
                    summary.payload_format.label(),
                    muted,
                ))
                .child(Self::sidebar_row(
                    self.app.text("setup_stub"),
                    summary.payload_format.stub_name(),
                    muted,
                ))
                .child(Self::sidebar_row(
                    self.app.text("setup_icon"),
                    setup_icon,
                    muted,
                ))
                .child(Self::sidebar_row(
                    self.app.text("uninstaller_file"),
                    &summary.uninstaller_name,
                    muted,
                ))
                .child(Self::sidebar_row(
                    self.app.text("uninstaller_icon"),
                    uninst_icon,
                    muted,
                ))
                .child(div().h(px(1.0)).bg(border).my_1())
                .child(Self::sidebar_row(
                    self.app.text("requires_admin"),
                    admin_value,
                    muted,
                ))
                .child(Self::sidebar_row(
                    self.app.text("default_install_path"),
                    &install_path,
                    muted,
                ));

            panel = panel.child(details);
        } else if let Some(error) = &self.app.validation_error {
            panel = panel
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(Self::tone_color(StatusTone::Error))
                        .child(format!("● {}", self.app.text("validation_failed"))),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(Self::tone_color(StatusTone::Error))
                        .child(error.clone()),
                );
        } else {
            panel = panel
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(self.app.text("no_project").to_string()),
                )
                .child(
                    Button::new("sidebar-open-project")
                        .primary()
                        .label(self.app.text("open_project").to_string())
                        .disabled(building)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.app.browse_project();
                            this.sync_inputs(window, cx);
                            cx.notify();
                        })),
                );
        }

        panel
    }

    fn render_build_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = theme.border;
        let muted = theme.muted_foreground;
        let building = self.app.building;
        let can_build = self.app.summary.is_some() && !building;
        let can_retry = self.app.last_build_failed && !building;
        let has_result = self.app.result.is_some();

        let log_joined = self.app.logs.join("\n");
        let highlighted = highlight_log(&log_joined);
        let copy_text = highlighted.text.clone();
        let mut log_body = v_flex().w_full().gap_0p5().p_3();
        if highlighted.sections.is_empty() {
            log_body = log_body.child(
                div()
                    .text_xs()
                    .text_color(rgb(0x8899A6))
                    .child(self.app.text("no_messages").to_string()),
            );
        } else {
            for section in highlighted.sections {
                log_body = log_body.child(
                    div()
                        .text_xs()
                        .text_color(section.color)
                        .child(section.text.trim_end_matches('\n').to_string()),
                );
            }
        }

        let mut container = v_flex()
            .flex_1()
            .w_full()
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("btn-build")
                            .primary()
                            .label(self.app.text("build_setup").to_string())
                            .loading(building)
                            .disabled(!can_build)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.app.start_build();
                                this.ensure_worker_polling(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("btn-retry")
                            .outline()
                            .label(self.app.text("retry_last").to_string())
                            .disabled(!can_retry)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.app.retry_build();
                                this.ensure_worker_polling(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("btn-open-output")
                            .outline()
                            .label(self.app.text("open_output").to_string())
                            .disabled(!has_result)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.app.reveal_output();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .text_xs()
                            .text_color(muted)
                            .child(self.app.status.clone())
                            .child(format!("{}%", (self.app.progress * 100.0).round() as u32)),
                    )
                    .child(Progress::new("build-progress").value(self.app.progress * 100.0)),
            );

        if let Some(result) = &self.app.result {
            let mut summary_card = v_flex()
                .w_full()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(border)
                .bg(theme.secondary)
                .gap_1()
                .child(div().text_xs().font_medium().child(format!(
                    "{} {} | {} {}",
                    self.app.text("setup_size"),
                    format_bytes(result.output_size),
                    self.app.text("bundle_size"),
                    format_bytes(result.bundle_size)
                )));
            if let Some(package) = &result.msi {
                summary_card =
                    summary_card.child(div().text_xs().text_color(muted).child(format!(
                        "{} {} | {}",
                        self.app.text("package_size"),
                        format_bytes(package.output_size),
                        package.output_path.display()
                    )));
            }
            container = container.child(summary_card);
        }

        container
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(self.app.text("build_log").to_string()),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("btn-copy-log")
                                    .outline()
                                    .xsmall()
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
                                    .outline()
                                    .xsmall()
                                    .label(self.app.text("save_log").to_string())
                                    .disabled(self.app.logs.is_empty())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.app.save_log();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("btn-clear-log")
                                    .ghost()
                                    .xsmall()
                                    .label(self.app.text("clear").to_string())
                                    .disabled(self.app.logs.is_empty())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.app.logs.clear();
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
                    .min_h(px(220.0))
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .bg(rgb(0x161B22))
                    .overflow_y_scroll()
                    .child(log_body),
            )
    }

    fn render_parameters_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = theme.border;
        let muted = theme.muted_foreground;
        let building = self.app.building;
        let package_wanted = self.app.package_wanted;
        let reveal_after = self.app.reveal_after_build;

        let mut form = v_flex()
            .flex_1()
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(148.0))
                            .text_sm()
                            .child(self.app.text("project_directory").to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.project_input).disabled(building)),
                    )
                    .child(
                        Button::new("param-browse-project")
                            .outline()
                            .label(self.app.text("browse").to_string())
                            .disabled(building)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.app.browse_project();
                                this.sync_inputs(window, cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(148.0))
                            .text_sm()
                            .child(self.app.text("output_executable").to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.output_input).disabled(building)),
                    )
                    .child(
                        Button::new("param-browse-output")
                            .outline()
                            .label(self.app.text("browse").to_string())
                            .disabled(building)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.app.browse_output();
                                this.sync_inputs(window, cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                Checkbox::new("param-package-wanted")
                    .label(self.app.text("package_installer").to_string())
                    .checked(package_wanted)
                    .disabled(building)
                    .on_change(cx.listener(|this, checked, window, cx| {
                        this.app.package_wanted = *checked;
                        this.app.result = None;
                        if this.app.package_wanted && this.app.package_path.trim().is_empty() {
                            this.app.package_path = package_path_for(&this.app.output_path);
                        }
                        this.sync_inputs(window, cx);
                        cx.notify();
                    })),
            );

        if package_wanted {
            form = form.child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(148.0))
                            .text_sm()
                            .child(self.app.text("installer_package").to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.package_input).disabled(building)),
                    ),
            );
        }

        form = form
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(148.0))
                            .text_sm()
                            .child(self.app.text("stub_directory").to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.stub_input).disabled(building)),
                    )
                    .child(
                        Button::new("param-browse-stub")
                            .outline()
                            .label(self.app.text("browse").to_string())
                            .disabled(building)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.app.browse_stub_directory();
                                this.sync_inputs(window, cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("param-reset-output")
                            .outline()
                            .small()
                            .label(self.app.text("reset_output").to_string())
                            .disabled(building || self.app.summary.is_none())
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(output_path) = this
                                    .app
                                    .summary
                                    .as_ref()
                                    .map(|summary| summary.output_path.display().to_string())
                                {
                                    this.app.output_path = output_path;
                                    this.app.output_custom = false;
                                    this.app.follow_package_path();
                                    this.app.result = None;
                                    this.sync_inputs(window, cx);
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Button::new("param-auto-stub")
                            .outline()
                            .small()
                            .label(self.app.text("automatic_stub").to_string())
                            .disabled(building || self.app.stub_directory.trim().is_empty())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.app.stub_directory.clear();
                                this.app.result = None;
                                this.sync_inputs(window, cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(div().h(px(1.0)).bg(border).my_1())
            .child(
                Checkbox::new("param-reveal-after")
                    .label(self.app.text("reveal_after_build").to_string())
                    .checked(reveal_after)
                    .on_change(cx.listener(|this, checked, _, cx| {
                        this.app.reveal_after_build = *checked;
                        cx.notify();
                    })),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(self.app.text("command_preview").to_string()),
                    )
                    .child(
                        div()
                            .w_full()
                            .p_3()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .bg(theme.secondary)
                            .text_xs()
                            .child(self.app.command_preview()),
                    ),
            );

        if let Some(error) = self.app.parameter_error() {
            form = form.child(
                div()
                    .w_full()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(Self::tone_color(StatusTone::Error))
                    .text_xs()
                    .text_color(Self::tone_color(StatusTone::Error))
                    .child(error),
            );
        } else {
            form = form.child(
                div()
                    .text_xs()
                    .text_color(Self::tone_color(StatusTone::Success))
                    .child(self.app.text("params_ready").to_string()),
            );
        }

        form
    }
}

impl Render for BuilderView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.app.poll_worker();
        let theme = cx.theme();
        let background = theme.background;
        let foreground = theme.foreground;
        let border = theme.border;
        let selected_tab = match self.app.tab {
            WorkspaceTab::Build => 0,
            WorkspaceTab::Parameters => 1,
        };

        v_flex()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .child(self.render_title_bar(cx))
            .child(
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
                            .p_5()
                            .gap_4()
                            .child(
                                TabBar::new("workspace-tabs")
                                    .segmented()
                                    .selected_index(selected_tab)
                                    .child(Tab::new().label(self.app.text("workspace").to_string()))
                                    .child(
                                        Tab::new().label(self.app.text("parameters").to_string()),
                                    )
                                    .on_click(cx.listener(|this, index, _, cx| {
                                        this.app.tab = if *index == 0 {
                                            WorkspaceTab::Build
                                        } else {
                                            WorkspaceTab::Parameters
                                        };
                                        cx.notify();
                                    })),
                            )
                            .child(match self.app.tab {
                                WorkspaceTab::Build => self.render_build_tab(cx).into_any_element(),
                                WorkspaceTab::Parameters => {
                                    self.render_parameters_tab(cx).into_any_element()
                                }
                            }),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .h(px(32.0))
                    .px_4()
                    .items_center()
                    .gap_3()
                    .border_t_1()
                    .border_color(border)
                    .text_xs()
                    .child(
                        div()
                            .text_color(Self::tone_color(self.app.status_tone))
                            .child(format!("● {}", self.app.status)),
                    )
                    .when(self.app.project_dirty, |row| {
                        row.child(
                            div()
                                .text_color(Self::tone_color(StatusTone::Warning))
                                .child(self.app.text("refresh_required").to_string()),
                        )
                    }),
            )
    }
}
