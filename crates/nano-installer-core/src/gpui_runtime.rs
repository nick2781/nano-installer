//! Modern `gpui-kit` runtime presentation for `Setup.exe` and `uninst.exe`.
//!
//! Renders declarative `.json` wizard pages (or `.xml` pages when `"ui": {
//! "renderer": "gpui" }` is configured) using native `gpui-kit` components,
//! hardware-accelerated Direct3D 11 rendering, AccessKit accessibility, and
//! light/dark/accent theming on Windows 10 (build 1803+) x64.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::theme::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::component::{Disableable, Sizable, StyledExt, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;

use crate::layout::{disk_free_bytes, format_size_bytes, mask_matches, runtime_layout_path_at};
use crate::ui_schema::{
    Align, ButtonVariant, ChoiceOption, Justify, PageSpec, TextSize, UiNode, UiSettings,
    UiThemeMode, checkbox_state_key, input_state_key, is_json_layout, parse_page_spec,
    xml_to_page_spec,
};
use crate::window::{answer_pending_dialog, launch_installed_app, open_link, pick_directory};
use crate::{
    DialogKind, DialogState, RuntimeMode, RuntimeState, UI, install, navigate_back,
    navigate_forward, show_notice, show_runtime_error, walk_to_page,
};

/// Launches the `gpui-kit` wizard window for the active runtime state.
pub(crate) fn run_gpui_window(
    settings: UiSettings,
    initial_width: u32,
    initial_height: u32,
) -> Result<()> {
    let width = initial_width.max(360) as f32;
    let height = initial_height.max(240) as f32;
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            match settings.theme {
                UiThemeMode::System => Theme::sync_system_appearance(None, cx),
                UiThemeMode::Light => Theme::change(ThemeMode::Light, None, cx),
                UiThemeMode::Dark => Theme::change(ThemeMode::Dark, None, cx),
            }
            if let Some(accent_hex) = settings.accent {
                let primary: Hsla = rgb(accent_hex).into();
                Theme::global_mut(cx).primary = primary;
            }

            let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(420.0), px(300.0))),
                titlebar: Some(TitleBar::title_bar_options()),
                ..Default::default()
            };

            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| WizardView::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}

struct WizardView {
    cached_page_index: usize,
    cached_locale: String,
    page: PageSpec,
    locale_strings: HashMap<String, String>,
    inputs: HashMap<String, Entity<InputState>>,
    image_cache: HashMap<String, Arc<gpui_kit::Image>>,
    _polling_task: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl WizardView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (page_index, locale, page, locale_strings) =
            load_current_page_bundle().unwrap_or_else(|_| {
                (
                    0,
                    "en-US".to_string(),
                    PageSpec {
                        width: None,
                        height: None,
                        title: None,
                        padding: None,
                        gap: None,
                        body: Vec::new(),
                    },
                    HashMap::new(),
                )
            });
        gpui_kit::component::set_locale(gpui_locale_tag(&locale));

        let polling_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let alive = this
                    .update(cx, |view, cx| {
                        view.sync_from_runtime(cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        });

        let mut view = Self {
            cached_page_index: page_index,
            cached_locale: locale,
            page,
            locale_strings,
            inputs: HashMap::new(),
            image_cache: HashMap::new(),
            _polling_task: polling_task,
            _subscriptions: Vec::new(),
        };
        view.rebuild_inputs(window, cx);
        crate::trigger_auto_start_if_requested();
        view
    }

    fn sync_from_runtime(&mut self, cx: &mut Context<Self>) {
        let Some((page_index, locale, close_requested)) = read_runtime(|state| {
            (
                state.interaction.page_index,
                state.locale.clone(),
                state.close_requested,
            )
        }) else {
            return;
        };
        if close_requested {
            cx.quit();
            return;
        }
        if (page_index != self.cached_page_index || locale != self.cached_locale)
            && let Ok((idx, loc, spec, strings)) = load_current_page_bundle()
        {
            self.cached_page_index = idx;
            self.cached_locale = loc.clone();
            self.page = spec;
            self.locale_strings = strings;
            gpui_kit::component::set_locale(gpui_locale_tag(&loc));
            // Inputs for the new page will be lazily initialized on the next render.
            self.inputs.clear();
            self._subscriptions.clear();
        }
        cx.notify();
    }

    fn rebuild_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inputs.clear();
        self._subscriptions.clear();
        let mut specs = Vec::new();
        collect_input_specs(&self.page.body, &mut specs);
        for (id, bind, placeholder) in specs {
            let state_key = input_state_key(&id, bind.as_deref()).to_string();
            let current = read_runtime(|state| {
                state
                    .interaction
                    .text_input_values
                    .get(&state_key)
                    .cloned()
                    .unwrap_or_default()
            })
            .unwrap_or_default();
            let resolved_placeholder = placeholder
                .as_deref()
                .map(|raw| self.resolve_text(raw))
                .unwrap_or_default();
            let entity = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(resolved_placeholder)
                    .default_value(current)
            });
            let key_for_sub = state_key.clone();
            let sub = cx.subscribe(
                &entity,
                move |_this, input_state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input_state.read(cx).value().to_string();
                        write_runtime(|state| {
                            state
                                .interaction
                                .text_input_values
                                .insert(key_for_sub.clone(), value);
                        });
                        cx.notify();
                    }
                },
            );
            self.inputs.insert(state_key, entity);
            self._subscriptions.push(sub);
        }
    }

    fn ensure_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut specs = Vec::new();
        collect_input_specs(&self.page.body, &mut specs);
        let missing = specs.iter().any(|(id, bind, _)| {
            let key = input_state_key(id, bind.as_deref());
            !self.inputs.contains_key(key)
        });
        if missing {
            self.rebuild_inputs(window, cx);
        }
    }

    fn sync_input_entity(
        &self,
        key: &str,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(entity) = self.inputs.get(key) {
            entity.update(cx, |state, cx| state.set_value(value, window, cx));
        }
    }

    fn resolve_text(&self, raw: &str) -> String {
        if let Some(key) = raw.trim().strip_prefix('@') {
            self.locale_strings
                .get(key)
                .cloned()
                .unwrap_or_else(|| key.to_string())
        } else {
            raw.to_string()
        }
    }

    fn resolve_bound_text(&self, bind: &str, fallback: Option<&str>) -> String {
        let value = read_runtime(|state| match bind {
            "status" => state.interaction.status_text.clone().or_else(|| {
                state
                    .interaction
                    .status_key
                    .as_deref()
                    .and_then(|key| self.locale_strings.get(key).cloned())
                    .or_else(|| state.interaction.status_key.clone())
            }),
            "progress_text" => Some(format!("{}%", state.interaction.progress.unwrap_or(0))),
            "install_path" => state.interaction.text_input_values.get("editDir").cloned(),
            "disk_free" => state
                .interaction
                .text_input_values
                .get("editDir")
                .and_then(|path| disk_free_bytes(Path::new(path)))
                .map(format_size_bytes),
            "product_name" => Some(state.ui.product_name.clone()),
            "product_version" => state
                .files
                .get("installer_config.json")
                .and_then(|raw| serde_json::from_slice::<Value>(raw).ok())
                .and_then(|cfg| cfg["project"]["version"].as_str().map(str::to_string)),
            other => state.interaction.text_input_values.get(other).cloned(),
        })
        .flatten();
        match value {
            Some(text) if !text.is_empty() => text,
            _ => fallback
                .map(|raw| self.resolve_text(raw))
                .unwrap_or_default(),
        }
    }

    fn requirements_met(&self, requires: &[String]) -> bool {
        let inputs_valid = validate_page_inputs(&self.page.body);
        if !inputs_valid {
            return false;
        }
        if requires.is_empty() {
            return true;
        }
        read_runtime(|state| {
            requires.iter().all(|req| {
                let canonical = checkbox_state_key(req, None);
                if let Some(&checked) = state
                    .interaction
                    .checkbox_states
                    .get(canonical)
                    .or_else(|| state.interaction.checkbox_states.get(req))
                {
                    return checked;
                }
                if let Some(value) = state
                    .interaction
                    .text_input_values
                    .get(input_state_key(req, None))
                    .or_else(|| state.interaction.text_input_values.get(req))
                {
                    return !value.trim().is_empty();
                }
                if let Some(choice) = state.interaction.choices.get(req) {
                    return !choice.trim().is_empty();
                }
                false
            })
        })
        .unwrap_or(false)
    }

    fn load_bundle_image(&mut self, src: &str) -> Option<Arc<gpui_kit::Image>> {
        if let Some(cached) = self.image_cache.get(src) {
            return Some(cached.clone());
        }
        let normalized = src.replace('\\', "/");
        let bytes = read_runtime(|state| {
            state
                .files
                .get(&normalized)
                .or_else(|| state.files.get(&format!("assets/{normalized}")))
                .cloned()
        })
        .flatten()?;
        let format = if normalized.to_ascii_lowercase().ends_with(".jpg")
            || normalized.to_ascii_lowercase().ends_with(".jpeg")
        {
            gpui_kit::ImageFormat::Jpeg
        } else if normalized.to_ascii_lowercase().ends_with(".webp") {
            gpui_kit::ImageFormat::Webp
        } else if normalized.to_ascii_lowercase().ends_with(".gif") {
            gpui_kit::ImageFormat::Gif
        } else if normalized.to_ascii_lowercase().ends_with(".bmp") {
            gpui_kit::ImageFormat::Bmp
        } else if normalized.to_ascii_lowercase().ends_with(".ico") {
            gpui_kit::ImageFormat::Ico
        } else {
            gpui_kit::ImageFormat::Png
        };
        let image = Arc::new(gpui_kit::Image::from_bytes(format, bytes));
        self.image_cache.insert(src.to_string(), image.clone());
        Some(image)
    }

    fn execute_action(&mut self, action: &str, window: &mut Window, cx: &mut Context<Self>) {
        if action == "next" {
            if let Err(error) = navigate_forward() {
                show_runtime_error(&error);
            }
            self.sync_from_runtime(cx);
        } else if action == "back" {
            if let Err(error) = navigate_back() {
                show_runtime_error(&error);
            }
            self.sync_from_runtime(cx);
        } else if action == "install" {
            install::start_install();
            self.sync_from_runtime(cx);
        } else if action == "uninstall" {
            install::start_uninstall();
            self.sync_from_runtime(cx);
        } else if action == "cancel" {
            if install::busy() {
                install::request_cancel();
            } else {
                cx.quit();
            }
        } else if action == "close" {
            if !install::busy() {
                cx.quit();
            }
        } else if action == "close_confirm" {
            if install::busy() {
                install::request_cancel();
            } else {
                open_gpui_close_confirm();
            }
        } else if action == "minimize" {
            window.minimize_window();
        } else if action == "launch_app" {
            if let Err(error) = launch_installed_app() {
                show_runtime_error(&error);
            } else {
                cx.quit();
            }
        } else if action == "browse_install_path" || action.starts_with("browse:") {
            let target_key = action
                .strip_prefix("browse:")
                .map(|id| input_state_key(id, None).to_string())
                .unwrap_or_else(|| "editDir".to_string());
            match pick_directory() {
                Ok(Some(chosen)) => {
                    write_runtime(|state| {
                        state
                            .interaction
                            .text_input_values
                            .insert(target_key.clone(), chosen.clone());
                    });
                    self.sync_input_entity(&target_key, chosen, window, cx);
                }
                Ok(None) => {}
                Err(error) => show_notice(&format!("{error:#}")),
            }
        } else if let Some(link_key) = action.strip_prefix("open_url:") {
            let resolved = read_runtime(|state| {
                state
                    .files
                    .get("installer_config.json")
                    .and_then(|raw| serde_json::from_slice::<Value>(raw).ok())
                    .and_then(|cfg| cfg["links"][link_key].as_str().map(str::to_string))
            })
            .flatten()
            .unwrap_or_else(|| link_key.to_string());
            if let Err(error) = open_link(&resolved) {
                show_notice(&format!("{error:#}"));
            }
        } else if let Some(page_id) = action.strip_prefix("goto:") {
            let target_index = read_runtime(|state| {
                let config: Value = serde_json::from_slice(
                    state
                        .files
                        .get("installer_config.json")
                        .map(Vec::as_slice)
                        .unwrap_or_default(),
                )
                .ok()?;
                let pages = match state.mode {
                    RuntimeMode::Installer => config["wizard"]["pages"].as_array()?,
                    RuntimeMode::Uninstaller => config["wizard"]["uninstall_pages"].as_array()?,
                };
                pages
                    .iter()
                    .position(|page| page["id"].as_str() == Some(page_id))
            })
            .flatten();
            if let Some(index) = target_index {
                let _ = walk_to_page(index);
                self.sync_from_runtime(cx);
            }
        }
        cx.notify();
    }

    fn render_node(
        &mut self,
        node: &UiNode,
        key_prefix: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let border = theme.border;
        let muted = theme.muted_foreground;
        let secondary_bg = theme.secondary;

        match node {
            UiNode::Column {
                id,
                gap,
                padding,
                align,
                justify,
                scroll,
                children,
            } => {
                let mut el = v_flex().w_full().gap(px(gap.unwrap_or(10) as f32));
                if let Some(pad) = padding {
                    el = el.p(px(*pad as f32));
                }
                el = apply_align(el, *align);
                el = apply_justify(el, *justify);
                for (index, child) in children.iter().enumerate() {
                    let child_key = format!("{key_prefix}-c{index}");
                    el = el.child(self.render_node(child, &child_key, cx));
                }
                if *scroll {
                    let scroll_id = SharedString::from(
                        id.clone().unwrap_or_else(|| format!("{key_prefix}-scroll")),
                    );
                    el.id(scroll_id)
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .into_any_element()
                } else {
                    el.into_any_element()
                }
            }
            UiNode::Row {
                gap,
                padding,
                align,
                justify,
                children,
                ..
            } => {
                let mut el = h_flex().w_full().gap(px(gap.unwrap_or(10) as f32));
                if let Some(pad) = padding {
                    el = el.p(px(*pad as f32));
                }
                el = apply_align(el, *align);
                el = apply_justify(el, *justify);
                for (index, child) in children.iter().enumerate() {
                    let child_key = format!("{key_prefix}-r{index}");
                    el = el.child(self.render_node(child, &child_key, cx));
                }
                el.into_any_element()
            }
            UiNode::Card {
                gap,
                padding,
                children,
                ..
            } => {
                let mut el = v_flex()
                    .w_full()
                    .p(px(padding.unwrap_or(16) as f32))
                    .gap(px(gap.unwrap_or(10) as f32))
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .bg(secondary_bg);
                for (index, child) in children.iter().enumerate() {
                    let child_key = format!("{key_prefix}-k{index}");
                    el = el.child(self.render_node(child, &child_key, cx));
                }
                el.into_any_element()
            }
            UiNode::Heading { text, size } => {
                let label = self.resolve_text(text);
                let el = match size {
                    TextSize::Xs => div().text_sm().font_semibold(),
                    TextSize::Sm => div().text_base().font_semibold(),
                    TextSize::Md => div().text_lg().font_semibold(),
                    TextSize::Lg => div().text_xl().font_semibold(),
                    TextSize::Xl => div().text_2xl().font_bold(),
                };
                el.child(label).into_any_element()
            }
            UiNode::Text {
                text,
                bind,
                muted: is_muted,
                size,
            } => {
                let content = if let Some(bind_key) = bind {
                    self.resolve_bound_text(bind_key, text.as_deref())
                } else {
                    text.as_deref()
                        .map(|raw| self.resolve_text(raw))
                        .unwrap_or_default()
                };
                let mut el = match size {
                    TextSize::Xs => div().text_xs(),
                    TextSize::Sm => div().text_sm(),
                    TextSize::Md => div().text_sm(),
                    TextSize::Lg => div().text_base(),
                    TextSize::Xl => div().text_lg(),
                };
                if *is_muted {
                    el = el.text_color(muted);
                }
                el.child(content).into_any_element()
            }
            UiNode::Image {
                src,
                width,
                height,
                rounded,
            } => {
                if let Some(image) = self.load_bundle_image(src) {
                    let mut el = img(image).object_fit(ObjectFit::Contain);
                    if let Some(w) = width {
                        el = el.w(px(*w as f32));
                    }
                    if let Some(h) = height {
                        el = el.h(px(*h as f32));
                    }
                    if *rounded {
                        el = el.rounded_md();
                    }
                    el.into_any_element()
                } else {
                    div().into_any_element()
                }
            }
            UiNode::Button {
                id,
                label,
                variant,
                action,
                requires,
            } => {
                let button_id =
                    SharedString::from(id.clone().unwrap_or_else(|| format!("{key_prefix}-btn")));
                let text = self.resolve_text(label);
                let enabled = self.requirements_met(requires)
                    && !(install::busy()
                        && matches!(action.as_str(), "install" | "uninstall" | "next" | "back"));
                let action_owned = action.clone();
                let mut btn = Button::new(button_id).label(text).disabled(!enabled);
                btn = match variant {
                    ButtonVariant::Primary => btn.primary(),
                    ButtonVariant::Secondary => btn,
                    ButtonVariant::Outline => btn.outline(),
                    ButtonVariant::Ghost => btn.ghost(),
                    ButtonVariant::Danger => btn.danger(),
                };
                btn.on_click(cx.listener(move |this, _, window, cx| {
                    this.execute_action(&action_owned, window, cx);
                }))
                .into_any_element()
            }
            UiNode::Link { id, label, action } => {
                let link_id =
                    SharedString::from(id.clone().unwrap_or_else(|| format!("{key_prefix}-link")));
                let text = self.resolve_text(label);
                let action_owned = action.clone();
                Button::new(link_id)
                    .ghost()
                    .xsmall()
                    .label(text)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.execute_action(&action_owned, window, cx);
                    }))
                    .into_any_element()
            }
            UiNode::Input {
                id,
                bind,
                label,
                required,
                pattern,
                validation_message,
                ..
            } => {
                let state_key = input_state_key(id, bind.as_deref());
                let current_value = read_runtime(|state| {
                    state
                        .interaction
                        .text_input_values
                        .get(state_key)
                        .cloned()
                        .unwrap_or_default()
                })
                .unwrap_or_default();
                let error_hint = input_validation_error(
                    &current_value,
                    *required,
                    pattern.as_deref(),
                    validation_message.as_deref(),
                    |raw| self.resolve_text(raw),
                );
                let mut col = v_flex().flex_1().w_full().gap_1();
                if let Some(label_text) = label {
                    col = col.child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(muted)
                            .child(self.resolve_text(label_text)),
                    );
                }
                if let Some(entity) = self.inputs.get(state_key) {
                    col = col.child(Input::new(entity).disabled(install::busy()));
                }
                if let Some(hint) = error_hint {
                    col = col.child(div().text_xs().text_color(rgb(0xC9372C)).child(hint));
                }
                col.into_any_element()
            }
            UiNode::Checkbox {
                id, bind, label, ..
            } => {
                let state_key = checkbox_state_key(id, bind.as_deref()).to_string();
                let alt_key = id.clone();
                let checked = read_runtime(|state| {
                    state
                        .interaction
                        .checkbox_states
                        .get(&state_key)
                        .copied()
                        .unwrap_or(false)
                })
                .unwrap_or(false);
                let cb_id = SharedString::from(format!("{key_prefix}-cb-{id}"));
                let text = self.resolve_text(label);
                Checkbox::new(cb_id)
                    .label(text)
                    .checked(checked)
                    .disabled(install::busy())
                    .on_change(cx.listener(move |_, value, _, cx| {
                        write_runtime(|state| {
                            state
                                .interaction
                                .checkbox_states
                                .insert(state_key.clone(), *value);
                            if alt_key != state_key {
                                state
                                    .interaction
                                    .checkbox_states
                                    .insert(alt_key.clone(), *value);
                            }
                        });
                        cx.notify();
                    }))
                    .into_any_element()
            }
            UiNode::RadioGroup {
                id,
                bind,
                label,
                options,
                ..
            } => {
                let state_key = bind.as_deref().unwrap_or(id).to_string();
                let selected =
                    read_runtime(|state| state.interaction.choices.get(&state_key).cloned())
                        .flatten()
                        .unwrap_or_default();
                let mut col = v_flex().w_full().gap_1p5();
                if let Some(label_text) = label {
                    col = col.child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(muted)
                            .child(self.resolve_text(label_text)),
                    );
                }
                let mut row = h_flex().w_full().gap_2().flex_wrap();
                for (index, option) in options.iter().enumerate() {
                    let is_selected = selected == option.value;
                    let key_clone = state_key.clone();
                    let val_clone = option.value.clone();
                    let opt_id = SharedString::from(format!("{key_prefix}-radio-{index}"));
                    let mut btn = Button::new(opt_id)
                        .small()
                        .label(self.resolve_text(&option.label))
                        .disabled(install::busy());
                    btn = if is_selected {
                        btn.primary()
                    } else {
                        btn.outline()
                    };
                    row = row.child(btn.on_click(cx.listener(move |_, _, _, cx| {
                        write_runtime(|state| {
                            state
                                .interaction
                                .choices
                                .insert(key_clone.clone(), val_clone.clone());
                        });
                        cx.notify();
                    })));
                }
                col.child(row).into_any_element()
            }
            UiNode::Select {
                id,
                bind,
                label,
                options,
                ..
            } => {
                let is_language = bind.as_deref() == Some("language");
                let resolved_options: Vec<ChoiceOption> = if is_language && options.is_empty() {
                    supported_locales_from_runtime()
                        .into_iter()
                        .map(|loc| ChoiceOption {
                            label: locale_display_name(&loc),
                            value: loc,
                        })
                        .collect()
                } else {
                    options.clone()
                };
                let state_key = bind.as_deref().unwrap_or(id).to_string();
                let selected = if is_language {
                    self.cached_locale.clone()
                } else {
                    read_runtime(|state| state.interaction.choices.get(&state_key).cloned())
                        .flatten()
                        .unwrap_or_default()
                };
                let mut col = v_flex().gap_1();
                if let Some(label_text) = label {
                    col = col.child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(muted)
                            .child(self.resolve_text(label_text)),
                    );
                }
                let mut row = h_flex().gap_1().flex_wrap();
                for (index, option) in resolved_options.iter().enumerate() {
                    let is_selected = selected == option.value;
                    let opt_id = SharedString::from(format!("{key_prefix}-sel-{index}"));
                    let val_clone = option.value.clone();
                    let key_clone = state_key.clone();
                    let mut btn = Button::new(opt_id)
                        .xsmall()
                        .label(self.resolve_text(&option.label))
                        .disabled(install::busy());
                    btn = if is_selected {
                        btn.primary()
                    } else {
                        btn.ghost()
                    };
                    row = row.child(btn.on_click(cx.listener(move |this, _, _, cx| {
                        if is_language {
                            write_runtime(|state| {
                                state.locale = val_clone.clone();
                            });
                            this.sync_from_runtime(cx);
                        } else {
                            write_runtime(|state| {
                                state
                                    .interaction
                                    .choices
                                    .insert(key_clone.clone(), val_clone.clone());
                            });
                            cx.notify();
                        }
                    })));
                }
                col.child(row).into_any_element()
            }
            UiNode::Progress {
                id, show_percent, ..
            } => {
                let percent =
                    read_runtime(|state| state.interaction.progress.unwrap_or(0)).unwrap_or(0);
                let progress_id = SharedString::from(
                    id.clone()
                        .unwrap_or_else(|| format!("{key_prefix}-progress")),
                );
                let mut col = v_flex().w_full().gap_1();
                if *show_percent {
                    col = col.child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("{percent}%")),
                    );
                }
                col.child(Progress::new(progress_id).value(percent as f32))
                    .into_any_element()
            }
            UiNode::Divider => div().w_full().h(px(1.0)).bg(border).into_any_element(),
            UiNode::Spacer => div().flex_1().into_any_element(),
        }
    }

    fn render_dialog_overlay(
        &self,
        dialog: &DialogState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let kind = dialog.kind;
        let accept = if dialog.accept_label.is_empty() {
            "OK".to_string()
        } else {
            dialog.accept_label.clone()
        };
        let dismiss = dialog.dismiss_label.clone();
        let show_dismiss =
            !dismiss.is_empty() && matches!(kind, DialogKind::CloseConfirm | DialogKind::Question);

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000088))
            .child(
                v_flex()
                    .w(px(380.0))
                    .p_5()
                    .gap_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .shadow_lg()
                    .child(div().text_sm().child(dialog.message.clone()))
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap_2()
                            .when(show_dismiss, |row| {
                                row.child(
                                    Button::new("dialog-dismiss")
                                        .outline()
                                        .label(dismiss)
                                        .on_click(cx.listener(|_, _, _, cx| {
                                            close_gpui_dialog(false);
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                Button::new("dialog-accept")
                                    .primary()
                                    .label(accept)
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        close_gpui_dialog(true);
                                        if kind == DialogKind::CloseConfirm {
                                            cx.quit();
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
    }
}

impl Render for WizardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_inputs(window, cx);
        let theme = cx.theme();
        let background = theme.background;
        let foreground = theme.foreground;
        let muted = theme.muted_foreground;
        let (product_name, dialog) = read_runtime(|state| {
            (
                state.ui.product_name.clone(),
                state.interaction.dialog.clone(),
            )
        })
        .unwrap_or_else(|| ("nano-installer".to_string(), None));

        let header_title = self
            .page
            .title
            .as_deref()
            .map(|raw| self.resolve_text(raw))
            .unwrap_or(product_name);

        let padding = self.page.resolved_padding() as f32;
        let gap = self.page.resolved_gap() as f32;
        let nodes = self.page.body.clone();
        let mut body = v_flex()
            .flex_1()
            .w_full()
            .min_h_0()
            .p(px(padding))
            .gap(px(gap));
        for (index, node) in nodes.iter().enumerate() {
            let key = format!("p{}-n{index}", self.cached_page_index);
            body = body.child(self.render_node(node, &key, cx));
        }

        let is_dark = cx.theme().is_dark();
        let mut root = v_flex()
            .relative()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .child(
                TitleBar::new().child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .pr_2()
                        .child(div().text_sm().font_semibold().child(header_title))
                        .child(
                            Button::new("wizard-theme-toggle")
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
            .child(body);

        if let Some(dialog_state) = dialog {
            root = root.child(self.render_dialog_overlay(&dialog_state, cx));
        }
        let _ = muted;
        root
    }
}

fn apply_align(el: Div, align: Align) -> Div {
    match align {
        Align::Start => el.items_start(),
        Align::Center => el.items_center(),
        Align::End => el.items_end(),
        Align::Stretch => el,
    }
}

fn apply_justify(el: Div, justify: Justify) -> Div {
    match justify {
        Justify::Start => el.justify_start(),
        Justify::Center => el.justify_center(),
        Justify::End => el.justify_end(),
        Justify::Between => el.justify_between(),
    }
}

fn collect_input_specs(nodes: &[UiNode], out: &mut Vec<(String, Option<String>, Option<String>)>) {
    for node in nodes {
        match node {
            UiNode::Column { children, .. }
            | UiNode::Row { children, .. }
            | UiNode::Card { children, .. } => collect_input_specs(children, out),
            UiNode::Input {
                id,
                bind,
                placeholder,
                ..
            } => out.push((id.clone(), bind.clone(), placeholder.clone())),
            _ => {}
        }
    }
}

fn validate_page_inputs(nodes: &[UiNode]) -> bool {
    for node in nodes {
        match node {
            UiNode::Column { children, .. }
            | UiNode::Row { children, .. }
            | UiNode::Card { children, .. } => {
                if !validate_page_inputs(children) {
                    return false;
                }
            }
            UiNode::Input {
                id,
                bind,
                required,
                pattern,
                ..
            } => {
                let key = input_state_key(id, bind.as_deref());
                let value = read_runtime(|state| {
                    state
                        .interaction
                        .text_input_values
                        .get(key)
                        .cloned()
                        .unwrap_or_default()
                })
                .unwrap_or_default();
                if *required && value.trim().is_empty() {
                    return false;
                }
                if let Some(mask) = pattern
                    && !value.is_empty()
                    && !mask_matches(mask, &value)
                {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

fn input_validation_error(
    value: &str,
    required: bool,
    pattern: Option<&str>,
    custom_message: Option<&str>,
    resolve: impl Fn(&str) -> String,
) -> Option<String> {
    if required && value.trim().is_empty() {
        return Some(
            custom_message
                .map(&resolve)
                .unwrap_or_else(|| "This field is required".to_string()),
        );
    }
    if let Some(mask) = pattern
        && !value.is_empty()
        && !mask_matches(mask, value)
    {
        return Some(
            custom_message
                .map(&resolve)
                .unwrap_or_else(|| format!("Value must match {mask}")),
        );
    }
    None
}

fn read_runtime<T>(reader: impl FnOnce(&RuntimeState) -> T) -> Option<T> {
    let runtime = UI.get()?;
    let guard = runtime.lock().ok()?;
    Some(reader(&guard))
}

fn write_runtime(writer: impl FnOnce(&mut RuntimeState)) {
    if let Some(runtime) = UI.get()
        && let Ok(mut guard) = runtime.lock()
    {
        writer(&mut guard);
    }
}

fn open_gpui_close_confirm() {
    answer_pending_dialog(false);
    write_runtime(|state| {
        state.interaction.dialog = Some(DialogState {
            kind: DialogKind::CloseConfirm,
            message: state.ui.close_confirm_message.clone(),
            accept_label: state.ui.dialog_accept_label.clone(),
            dismiss_label: state.ui.dialog_dismiss_label.clone(),
        });
    });
}

fn close_gpui_dialog(accepted: bool) {
    write_runtime(|state| {
        state.interaction.dialog = None;
    });
    answer_pending_dialog(accepted);
}

fn load_current_page_bundle() -> Result<(usize, String, PageSpec, HashMap<String, String>)> {
    let runtime = UI.get().context("native UI state is missing")?;
    let state = runtime
        .lock()
        .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
    let config: Value = serde_json::from_slice(
        state
            .files
            .get("installer_config.json")
            .context("installer_config.json missing from native bundle")?,
    )?;
    let page_index = state.interaction.page_index;
    let layout_path = runtime_layout_path_at(&config, state.mode, page_index)?;
    let raw = state
        .files
        .get(layout_path)
        .with_context(|| format!("missing page layout: {layout_path}"))?;
    let spec = if is_json_layout(layout_path) {
        parse_page_spec(raw)?
    } else {
        xml_to_page_spec(std::str::from_utf8(raw)?)?
    };
    let locales_dir = config["resources"]["locales_dir"]
        .as_str()
        .unwrap_or("locales");
    let default_locale = config["localization"]["default_locale"]
        .as_str()
        .unwrap_or("en-US");
    let mut strings = load_locale_map(&state.files, locales_dir, default_locale);
    if state.locale != default_locale {
        strings.extend(load_locale_map(&state.files, locales_dir, &state.locale));
    }
    Ok((page_index, state.locale.clone(), spec, strings))
}

fn load_locale_map(
    files: &HashMap<String, Vec<u8>>,
    locales_dir: &str,
    locale: &str,
) -> HashMap<String, String> {
    let key = format!("{}/{locale}.json", locales_dir.trim_end_matches('/'));
    let Some(bytes) = files.get(&key) else {
        return HashMap::new();
    };
    let trimmed = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    serde_json::from_slice(trimmed).unwrap_or_default()
}

fn supported_locales_from_runtime() -> Vec<String> {
    read_runtime(|state| {
        let config: Value = serde_json::from_slice(
            state
                .files
                .get("installer_config.json")
                .map(Vec::as_slice)
                .unwrap_or_default(),
        )
        .unwrap_or(Value::Null);
        let list: Vec<String> = config["localization"]["supported_locales"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if list.is_empty() {
            vec![state.locale.clone()]
        } else {
            list
        }
    })
    .unwrap_or_default()
}

fn gpui_locale_tag(locale: &str) -> &str {
    if locale.to_ascii_lowercase().starts_with("zh") {
        "zh-CN"
    } else {
        "en"
    }
}

fn locale_display_name(locale: &str) -> String {
    match locale {
        "zh-CN" | "zh" => "简体中文".to_string(),
        "zh-TW" => "繁體中文".to_string(),
        "en-US" | "en" => "English".to_string(),
        "ja-JP" | "ja" => "日本語".to_string(),
        "ko-KR" | "ko" => "한국어".to_string(),
        "ru" | "ru-RU" => "Русский".to_string(),
        other => other.to_string(),
    }
}
