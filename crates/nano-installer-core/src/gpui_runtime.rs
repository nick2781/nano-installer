//! Modern `gpui-kit` runtime presentation for `Setup.exe` and `uninst.exe`.
//!
//! Renders declarative `.json` wizard pages using native `gpui-kit` components,
//! hardware-accelerated Direct3D 11 rendering, AccessKit accessibility, and
//! light/dark/accent theming on Windows 10 (build 1803+) x64.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonRounded, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::theme::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::component::{
    Disableable, GlobalState, Icon, IconName, Sizable, StyledExt, TitleBar, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;

use crate::gpui_theme::apply_accent_theme;

use crate::ui_schema::{
    Align, ButtonVariant, ChoiceOption, ChromeStyle, ImageFit, Justify, PageSpec, TextSize,
    TextTone, UiDialogStyle, UiNode, UiSettings, UiThemeMode, checkbox_state_key, input_state_key,
    parse_page_spec, parse_rgba_hex_color,
};
use crate::{
    DialogKind, DialogState, RuntimeMode, RuntimeState, UI, answer_pending_custom_dialog,
    answer_pending_dialog, disk_free_bytes, format_size_bytes, install, launch_installed_app,
    mask_matches, navigate_back, navigate_forward, open_link, pick_directory,
    runtime_layout_path_at, show_notice, show_runtime_error, walk_to_page,
};

/// Launches the `gpui-kit` wizard window for the active runtime state.
pub(crate) fn run_gpui_window(
    settings: UiSettings,
    initial_width: u32,
    initial_height: u32,
) -> Result<()> {
    let width = initial_width.max(360) as f32;
    let height = initial_height.max(240) as f32;
    let accent_hex = settings.accent;
    let dialog_style = settings.dialog.clone();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            match settings.theme {
                UiThemeMode::System => Theme::sync_system_appearance(None, cx),
                UiThemeMode::Light => Theme::change(ThemeMode::Light, None, cx),
                UiThemeMode::Dark => Theme::change(ThemeMode::Dark, None, cx),
            }
            apply_accent_theme(cx, accent_hex);

            let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: None,
                titlebar: Some(TitleBar::title_bar_options()),
                is_resizable: false,
                ..Default::default()
            };

            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| WizardView::new(accent_hex, dialog_style, window, cx))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}

struct WindowDrag {
    #[cfg(windows)]
    hwnd: windows::Win32::Foundation::HWND,
    #[cfg(windows)]
    origin: windows::Win32::Foundation::POINT,
    #[cfg(windows)]
    anchor: windows::Win32::Foundation::POINT,
}

impl WindowDrag {
    fn begin(window: &Window) -> Option<Self> {
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            use windows::Win32::{
                Foundation::{HWND, POINT, RECT},
                UI::{
                    Input::KeyboardAndMouse::SetCapture,
                    WindowsAndMessaging::{GetCursorPos, GetWindowRect},
                },
            };
            let RawWindowHandle::Win32(handle) =
                HasWindowHandle::window_handle(window).ok()?.as_raw()
            else {
                return None;
            };
            let hwnd = HWND(handle.hwnd.get() as *mut _);
            let mut rect = RECT::default();
            let mut anchor = POINT::default();
            // SAFETY: `hwnd` comes from the live GPUI window and structs are zero-initialized.
            unsafe {
                GetWindowRect(hwnd, &mut rect).ok()?;
                GetCursorPos(&mut anchor).ok()?;
                let _ = SetCapture(hwnd);
            }
            Some(Self {
                hwnd,
                origin: POINT {
                    x: rect.left,
                    y: rect.top,
                },
                anchor,
            })
        }
        #[cfg(not(windows))]
        {
            window.start_window_move();
            None
        }
    }

    fn update(&self) {
        #[cfg(windows)]
        {
            use windows::Win32::{
                Foundation::POINT,
                UI::WindowsAndMessaging::{
                    GetCursorPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
                },
            };
            let mut cursor = POINT::default();
            // SAFETY: `hwnd` belongs to this window and `cursor` is valid writable storage.
            unsafe {
                if GetCursorPos(&mut cursor).is_ok() {
                    let _ = SetWindowPos(
                        self.hwnd,
                        None,
                        self.origin.x + cursor.x - self.anchor.x,
                        self.origin.y + cursor.y - self.anchor.y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }
}

impl Drop for WindowDrag {
    fn drop(&mut self) {
        #[cfg(windows)]
        // SAFETY: Matches `SetCapture` acquired in `WindowDrag::begin`.
        unsafe {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
        }
    }
}

fn interactive_control(child: impl IntoElement) -> AnyElement {
    div()
        .flex_shrink_0()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(child)
        .into_any_element()
}

struct OpenSelectMenu {
    control_id: String,
    title: String,
    state_key: String,
    is_language: bool,
    selected: String,
    options: Vec<ChoiceOption>,
}

struct WizardView {
    accent_hex: Option<u32>,
    dialog_style: UiDialogStyle,
    cached_page_index: usize,
    cached_locale: String,
    cached_images_version: u64,
    cached_runtime_fingerprint: u64,
    last_window_size: (u32, u32),
    page: PageSpec,
    locale_strings: HashMap<String, String>,
    inputs: HashMap<String, Entity<InputState>>,
    image_cache: HashMap<String, Arc<gpui_kit::Image>>,
    open_select: Option<OpenSelectMenu>,
    window_drag: Option<WindowDrag>,
    picking_directory: bool,
    _polling_task: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl WizardView {
    fn new(
        accent_hex: Option<u32>,
        dialog_style: UiDialogStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (page_index, locale, page, locale_strings) = load_current_page_bundle()
            .unwrap_or_else(|_| (0, "en-US".to_string(), PageSpec::default(), HashMap::new()));
        #[cfg(windows)]
        if let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window)
            && let raw_window_handle::RawWindowHandle::Win32(win32) = handle.as_raw()
        {
            write_runtime(|state| {
                state.window = win32.hwnd.get();
            });
        }
        let initial_size = (page.resolved_width(), page.resolved_height());
        let (images_version, runtime_fingerprint) = read_runtime(|state| {
            (
                state.dynamic_images_version,
                runtime_render_fingerprint(state),
            )
        })
        .unwrap_or((0, 0));
        gpui_kit::component::set_locale(gpui_locale_tag(&locale));
        sync_dialog_labels_from_locale(&locale_strings);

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
            accent_hex,
            dialog_style,
            cached_page_index: page_index,
            cached_locale: locale,
            cached_images_version: images_version,
            cached_runtime_fingerprint: runtime_fingerprint,
            last_window_size: initial_size,
            page,
            locale_strings,
            inputs: HashMap::new(),
            image_cache: HashMap::new(),
            open_select: None,
            window_drag: None,
            picking_directory: false,
            _polling_task: polling_task,
            _subscriptions: Vec::new(),
        };
        view.rebuild_inputs(window, cx);
        crate::trigger_auto_start_if_requested();
        view
    }

    fn begin_window_drag(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page.chrome != ChromeStyle::Frameless
            || self.open_select.is_some()
            || read_runtime(|state| state.interaction.dialog.is_some()).unwrap_or(false)
        {
            return;
        }
        if event.click_count == 1 {
            cx.stop_propagation();
            GlobalState::suppress_text_selection(cx);
            self.window_drag = WindowDrag::begin(window);
        }
    }

    fn sync_from_runtime(&mut self, cx: &mut Context<Self>) {
        let Some((page_index, locale, close_requested, images_version, fingerprint)) =
            read_runtime(|state| {
                (
                    state.interaction.page_index,
                    state.locale.clone(),
                    state.close_requested,
                    state.dynamic_images_version,
                    runtime_render_fingerprint(state),
                )
            })
        else {
            return;
        };
        if close_requested {
            cx.quit();
            return;
        }
        // Preserve `gpui-fast`'s retained view tree while the wizard is idle by
        // notifying GPUI only when observable runtime state actually changes.
        let state_changed = fingerprint != self.cached_runtime_fingerprint
            || images_version != self.cached_images_version
            || page_index != self.cached_page_index
            || locale != self.cached_locale;
        if !state_changed {
            return;
        }
        self.cached_runtime_fingerprint = fingerprint;
        if images_version != self.cached_images_version {
            self.cached_images_version = images_version;
            self.image_cache.retain(|k, _| !k.starts_with("dyn:"));
        }
        if (page_index != self.cached_page_index || locale != self.cached_locale)
            && let Ok((idx, loc, spec, strings)) = load_current_page_bundle()
        {
            self.cached_page_index = idx;
            self.cached_locale = loc.clone();
            self.page = spec;
            self.locale_strings = strings;
            self.open_select = None;
            gpui_kit::component::set_locale(gpui_locale_tag(&loc));
            sync_dialog_labels_from_locale(&self.locale_strings);
            // Inputs for the new page will be lazily initialized on the next render.
            self.inputs.clear();
            self._subscriptions.clear();
        }
        cx.notify();
    }

    fn desired_window_size(&self) -> (u32, u32) {
        let width = self.page.resolved_width();
        let mut height = self.page.resolved_height();
        if let (Some(expanded_h), Some(panel)) = (
            self.page.expanded_height,
            self.page.expanded_panel.as_deref(),
        ) && self.evaluate_condition(panel)
        {
            height = expanded_h.max(240);
        }
        (width, height)
    }

    fn sync_window_size(&mut self, window: &mut Window) {
        let target = self.desired_window_size();
        if target != self.last_window_size {
            self.last_window_size = target;
            window.resize(size(px(target.0 as f32), px(target.1 as f32)));
        }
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
            "required_space" => state
                .files
                .get("installer_config.json")
                .and_then(|raw| serde_json::from_slice::<Value>(raw).ok())
                .and_then(|cfg| cfg["install"]["required_space_mb"].as_u64())
                .filter(|mb| *mb > 0)
                .map(|mb| format_size_bytes(mb.saturating_mul(1024 * 1024))),
            "product_name" => Some(state.ui.product_name.clone()),
            "product_version" => state
                .files
                .get("installer_config.json")
                .and_then(|raw| serde_json::from_slice::<Value>(raw).ok())
                .and_then(|cfg| cfg["project"]["version"].as_str().map(str::to_string)),
            other => {
                if let Some(state_key) = other.strip_prefix("state:") {
                    state
                        .shared_state
                        .lock()
                        .ok()
                        .and_then(|map| map.get(state_key).cloned())
                } else {
                    state.interaction.text_input_values.get(other).cloned()
                }
            }
        })
        .flatten();
        match value {
            Some(text) if !text.is_empty() => text,
            _ => fallback
                .map(|raw| self.resolve_text(raw))
                .unwrap_or_default(),
        }
    }

    fn evaluate_condition(&self, raw: &str) -> bool {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return true;
        }
        let (negated, expr) = match trimmed.strip_prefix('!') {
            Some(rest) => (true, rest.trim()),
            None => (false, trimmed),
        };
        let value = read_runtime(|state| eval_runtime_condition(state, expr)).unwrap_or(false);
        if negated { !value } else { value }
    }

    fn is_visible(&self, condition: Option<&str>) -> bool {
        match condition {
            Some(expr) => self.evaluate_condition(expr),
            None => true,
        }
    }

    fn requirements_met(&self, action: &str, requires: &[String]) -> bool {
        let checks_inputs = !requires.is_empty() || matches!(action, "install" | "next");
        if checks_inputs && !validate_page_inputs(&self.page.body) {
            return false;
        }
        if requires.is_empty() {
            return true;
        }
        requires.iter().all(|req| self.evaluate_condition(req))
    }

    fn resolve_image(
        &mut self,
        bind: Option<&str>,
        fallback_src: Option<&str>,
    ) -> Option<Arc<gpui_kit::Image>> {
        if let Some(bind_key) = bind
            && let Some(image) = self.load_dynamic_image(bind_key)
        {
            return Some(image);
        }
        if let Some(src) = fallback_src {
            return self.load_bundle_image(src);
        }
        None
    }

    fn load_dynamic_image(&mut self, bind_key: &str) -> Option<Arc<gpui_kit::Image>> {
        let cache_key = format!("dyn:{bind_key}");
        if let Some(cached) = self.image_cache.get(&cache_key) {
            return Some(cached.clone());
        }
        let path = read_runtime(|state| state.dynamic_images.get(bind_key).cloned()).flatten()?;
        let bytes = std::fs::read(&path).ok()?;
        let format = detect_image_format(&bytes, &path.to_string_lossy());
        let image = Arc::new(gpui_kit::Image::from_bytes(format, bytes));
        self.image_cache.insert(cache_key, image.clone());
        Some(image)
    }

    fn load_bundle_image(&mut self, src: &str) -> Option<Arc<gpui_kit::Image>> {
        if let Some(cached) = self.image_cache.get(src) {
            return Some(cached.clone());
        }
        let normalized = src.replace('\\', "/");
        let hidpi_candidate = normalized
            .rsplit_once('.')
            .filter(|(stem, _)| !stem.ends_with("@2x"))
            .map(|(stem, ext)| format!("{stem}@2x.{ext}"));
        let bytes = read_runtime(|state| {
            hidpi_candidate
                .as_deref()
                .and_then(|hi| {
                    state
                        .files
                        .get(hi)
                        .or_else(|| state.files.get(&format!("assets/{hi}")))
                })
                .or_else(|| state.files.get(&normalized))
                .or_else(|| state.files.get(&format!("assets/{normalized}")))
                .cloned()
        })
        .flatten()?;
        let format = detect_image_format(&bytes, &normalized);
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
                open_gpui_close_confirm(&self.locale_strings);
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
            if self.picking_directory {
                return;
            }
            self.picking_directory = true;
            let target_key = action
                .strip_prefix("browse:")
                .map(|id| input_state_key(id, None).to_string())
                .unwrap_or_else(|| "editDir".to_string());
            // Run the modal COM folder picker on a dedicated STA thread so it
            // never pumps a nested Win32 message loop inside GPUI's `on_click`
            // callback while `App` is borrowed.
            cx.spawn_in(window, async move |this, cx| {
                let picked = cx
                    .background_executor()
                    .spawn(async move {
                        std::thread::spawn(pick_directory)
                            .join()
                            .unwrap_or_else(|_| Err(anyhow::anyhow!("folder picker thread failed")))
                    })
                    .await;
                let _ = cx.update(|window, app| {
                    if let Some(view) = this.upgrade() {
                        view.update(app, |view, cx| {
                            view.picking_directory = false;
                            match picked {
                                Ok(Some(chosen)) => {
                                    write_runtime(|state| {
                                        state
                                            .interaction
                                            .text_input_values
                                            .insert(target_key.clone(), chosen.clone());
                                    });
                                    view.sync_input_entity(&target_key, chosen, window, cx);
                                }
                                Ok(None) => {}
                                Err(error) => show_notice(&format!("{error:#}")),
                            }
                            cx.notify();
                        });
                    }
                });
            })
            .detach();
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
        } else if let Some(panel_key) = action
            .strip_prefix("toggle:")
            .or_else(|| action.strip_prefix("toggle_panel:"))
        {
            let key = panel_key.trim().to_string();
            if !key.is_empty() {
                write_runtime(|state| {
                    let entry = state
                        .interaction
                        .panel_visibility
                        .entry(key)
                        .or_insert(false);
                    *entry = !*entry;
                });
                self.sync_window_size(window);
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
                padding_x,
                padding_y,
                width,
                height,
                fit,
                background,
                border_color,
                corner_radius,
                align,
                justify,
                scroll,
                visible_when,
                children,
            } => {
                if !self.is_visible(visible_when.as_deref()) {
                    return div().into_any_element();
                }
                let mut el = v_flex().gap(px(gap.unwrap_or(10) as f32));
                if let Some(w) = width {
                    el = el.w(px(*w as f32));
                } else if !*fit {
                    el = el.w_full();
                }
                if let Some(h) = height {
                    el = el.h(px(*h as f32)).flex_shrink_0();
                }
                if let Some(pad) = padding {
                    el = el.p(px(*pad as f32));
                }
                if let Some(px_val) = padding_x {
                    el = el.px(px(*px_val as f32));
                }
                if let Some(py_val) = padding_y {
                    el = el.py(px(*py_val as f32));
                }
                if let Some(bg_hex) = background
                    && let Ok(bg_rgba) = parse_rgba_hex_color(bg_hex)
                {
                    el = el.bg(rgba(bg_rgba));
                }
                if let Some(border_hex) = border_color
                    && let Ok(border_rgba) = parse_rgba_hex_color(border_hex)
                {
                    el = el.border_1().border_color(rgba(border_rgba));
                }
                if let Some(radius) = corner_radius {
                    el = el.rounded(px(*radius as f32));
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
                padding_x,
                padding_y,
                width,
                height,
                fit,
                background,
                border_color,
                corner_radius,
                align,
                justify,
                visible_when,
                children,
                ..
            } => {
                if !self.is_visible(visible_when.as_deref()) {
                    return div().into_any_element();
                }
                let mut el = h_flex().gap(px(gap.unwrap_or(10) as f32));
                if let Some(w) = width {
                    el = el.w(px(*w as f32));
                } else if !*fit {
                    el = el.w_full();
                }
                if let Some(h) = height {
                    el = el.h(px(*h as f32)).flex_shrink_0();
                }
                if let Some(pad) = padding {
                    el = el.p(px(*pad as f32));
                }
                if let Some(px_val) = padding_x {
                    el = el.px(px(*px_val as f32));
                }
                if let Some(py_val) = padding_y {
                    el = el.py(px(*py_val as f32));
                }
                if let Some(bg_hex) = background
                    && let Ok(bg_rgba) = parse_rgba_hex_color(bg_hex)
                {
                    el = el.bg(rgba(bg_rgba));
                }
                if let Some(border_hex) = border_color
                    && let Ok(border_rgba) = parse_rgba_hex_color(border_hex)
                {
                    el = el.border_1().border_color(rgba(border_rgba));
                }
                if let Some(radius) = corner_radius {
                    el = el.rounded(px(*radius as f32));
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
                visible_when,
                children,
                ..
            } => {
                if !self.is_visible(visible_when.as_deref()) {
                    return div().into_any_element();
                }
                let mut el = v_flex()
                    .w_full()
                    .p(px(padding.unwrap_or(16) as f32))
                    .gap(px(gap.unwrap_or(10) as f32))
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .bg(secondary_bg)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
                for (index, child) in children.iter().enumerate() {
                    let child_key = format!("{key_prefix}-k{index}");
                    el = el.child(self.render_node(child, &child_key, cx));
                }
                el.into_any_element()
            }
            UiNode::Stack {
                width,
                height,
                visible_when,
                children,
                ..
            } => {
                if !self.is_visible(visible_when.as_deref()) {
                    return div().into_any_element();
                }
                let mut el = div().relative().w_full();
                if let Some(w) = width {
                    el = el.w(px(*w as f32));
                }
                if let Some(h) = height {
                    el = el.h(px(*h as f32));
                }
                for (index, child) in children.iter().enumerate() {
                    let child_key = format!("{key_prefix}-s{index}");
                    el = el.child(self.render_node(child, &child_key, cx));
                }
                el.into_any_element()
            }
            UiNode::Positioned {
                top,
                right,
                bottom,
                left,
                visible_when,
                child,
            } => {
                if !self.is_visible(visible_when.as_deref()) {
                    return div().into_any_element();
                }
                let mut el = div().absolute();
                if let Some(t) = top {
                    el = el.top(px(*t as f32));
                }
                if let Some(r) = right {
                    el = el.right(px(*r as f32));
                }
                if let Some(b) = bottom {
                    el = el.bottom(px(*b as f32));
                }
                if let Some(l) = left {
                    el = el.left(px(*l as f32));
                }
                el.child(self.render_node(child, &format!("{key_prefix}-p"), cx))
                    .into_any_element()
            }
            UiNode::Heading {
                text,
                size,
                visible_when,
            } => {
                if !self.is_visible(visible_when.as_deref()) {
                    return div().into_any_element();
                }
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
                tone,
                size,
                visible_when,
            } => {
                if !self.is_visible(visible_when.as_deref()) {
                    return div().into_any_element();
                }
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
                let effective_tone = if *tone != TextTone::Default {
                    *tone
                } else if *is_muted {
                    TextTone::Muted
                } else {
                    TextTone::Default
                };
                match effective_tone {
                    TextTone::Default => {}
                    TextTone::Muted => el = el.text_color(muted),
                    TextTone::Danger => el = el.text_color(rgb(0xC9372C)),
                    TextTone::Accent => el = el.text_color(cx.theme().primary),
                    TextTone::Success => el = el.text_color(rgb(0x1F845A)),
                }
                el.child(content).into_any_element()
            }
            UiNode::Image {
                src,
                bind,
                width,
                height,
                fit,
                rounded,
                visible_when,
            } => {
                if !self.is_visible(visible_when.as_deref()) {
                    return div().into_any_element();
                }
                if let Some(image) = self.resolve_image(bind.as_deref(), src.as_deref()) {
                    let object_fit = match fit {
                        ImageFit::Contain => ObjectFit::Contain,
                        ImageFit::Cover => ObjectFit::Cover,
                        ImageFit::Fill => ObjectFit::Fill,
                    };
                    let mut el = img(image).object_fit(object_fit);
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
                icon,
                icon_right,
                icon_right_badge_bg,
                icon_size,
                background_image,
                width,
                height,
                size,
                rounded,
                requires,
                visible_when,
            } => {
                if !self.is_visible(visible_when.as_deref()) {
                    return div().into_any_element();
                }
                let button_id =
                    SharedString::from(id.clone().unwrap_or_else(|| format!("{key_prefix}-btn")));
                let text = self.resolve_text(label);
                let enabled = self.requirements_met(action, requires)
                    && !(install::busy()
                        && matches!(action.as_str(), "install" | "uninstall" | "next" | "back"));
                let action_owned = action.clone();
                let icon_px = icon_size.unwrap_or_else(|| match size {
                    Some(TextSize::Xs) => 12,
                    Some(TextSize::Sm) => 13,
                    _ => 14,
                }) as f32;

                if let Some(bg_img_path) = background_image.as_deref()
                    && let Some(bg_image) = self.load_bundle_image(bg_img_path)
                {
                    let radius = px(rounded.unwrap_or(8) as f32);
                    let mut el = div()
                        .id(button_id)
                        .relative()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_1p5()
                        .overflow_hidden()
                        .rounded(radius)
                        .text_color(gpui_kit::white())
                        .font_semibold()
                        .cursor_pointer();
                    el = match size {
                        Some(TextSize::Xs) => el.text_xs(),
                        Some(TextSize::Sm) => el.text_sm(),
                        Some(TextSize::Lg | TextSize::Xl) => el.text_base(),
                        _ => el.text_sm(),
                    };
                    if let Some(w) = width {
                        el = el.w(px(*w as f32));
                    }
                    if let Some(h) = height {
                        el = el.h(px(*h as f32));
                    } else {
                        el = el.h(px(40.0));
                    }
                    el = el.child(
                        img(bg_image)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::Fill),
                    );
                    let mut content = h_flex()
                        .relative()
                        .items_center()
                        .justify_center()
                        .gap_1p5();
                    if let Some(icon_spec) = icon.as_deref()
                        && let Some(icon_el) = self.render_icon_spec(icon_spec, icon_px)
                    {
                        content = content.child(icon_el);
                    }
                    if !text.is_empty() {
                        content = content.child(text);
                    }
                    if let Some(icon_spec) = icon_right.as_deref()
                        && let Some(icon_el) = self.render_icon_spec(icon_spec, icon_px)
                    {
                        content = content.child(icon_el);
                    }
                    el = el.child(content);
                    if enabled {
                        el = el
                            .hover(|style| style.opacity(0.9))
                            .active(|style| style.opacity(0.82))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.execute_action(&action_owned, window, cx);
                            }));
                    } else {
                        el = el.opacity(0.45).cursor_default();
                    }
                    return interactive_control(el);
                }

                let mut btn = Button::new(button_id).disabled(!enabled);
                if !text.is_empty() {
                    btn = btn.label(text.clone());
                } else {
                    btn = btn.p_0();
                    if let Some(icon_spec) = icon.as_deref() {
                        btn = btn.accessibility_label(icon_spec.to_string());
                    }
                }
                let is_icon_only_ghost = *variant == ButtonVariant::Ghost
                    && text.is_empty()
                    && (icon.is_some() || icon_right.is_some());
                btn = if is_icon_only_ghost && matches!(action.as_str(), "close" | "close_confirm")
                {
                    let fg = cx.theme().foreground;
                    btn.custom(
                        ButtonCustomVariant::new(cx)
                            .color(cx.theme().transparent)
                            .foreground(fg.opacity(0.75))
                            .hover_foreground(cx.theme().danger_foreground)
                            .hover(cx.theme().danger)
                            .active(cx.theme().danger_active),
                    )
                } else if is_icon_only_ghost && action == "minimize" {
                    let fg = cx.theme().foreground;
                    btn.custom(
                        ButtonCustomVariant::new(cx)
                            .color(cx.theme().transparent)
                            .foreground(fg.opacity(0.75))
                            .hover_foreground(fg)
                            .hover(fg.opacity(0.12))
                            .active(fg.opacity(0.2)),
                    )
                } else {
                    match variant {
                        ButtonVariant::Primary => btn.primary().font_semibold(),
                        ButtonVariant::Secondary => btn,
                        ButtonVariant::Outline => btn.outline(),
                        ButtonVariant::Ghost => btn.ghost(),
                        ButtonVariant::Danger => btn.danger().font_semibold(),
                    }
                };
                if let Some(sz) = size {
                    btn = match sz {
                        TextSize::Xs => btn.xsmall(),
                        TextSize::Sm => btn.small(),
                        TextSize::Md => btn,
                        TextSize::Lg | TextSize::Xl => btn.large(),
                    };
                }
                if let Some(icon_spec) = icon.as_deref() {
                    if let Some(icon_name) = resolve_icon_name(icon_spec) {
                        if text.is_empty() && icon_size.is_some() {
                            btn = btn.child(Icon::new(icon_name).with_size(px(icon_px)));
                        } else {
                            btn = btn.icon(Icon::new(icon_name));
                        }
                    } else if let Some(image) = self.load_bundle_image(icon_spec) {
                        btn = btn.child(
                            img(image)
                                .w(px(icon_px))
                                .h(px(icon_px))
                                .object_fit(ObjectFit::Contain),
                        );
                    }
                }
                if let Some(icon_spec) = icon_right.as_deref()
                    && let Some(icon_el) = self.render_icon_spec(icon_spec, icon_px)
                {
                    if let Some(badge_hex) = icon_right_badge_bg.as_deref()
                        && let Ok(badge_rgba) = parse_rgba_hex_color(badge_hex)
                    {
                        btn = btn.child(
                            div()
                                .w(px(24.0))
                                .h(px(24.0))
                                .ml_1()
                                .rounded_full()
                                .bg(rgba(badge_rgba))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon_el),
                        );
                    } else {
                        btn = btn.child(icon_el);
                    }
                }
                if let Some(w) = width {
                    btn = btn.w(px(*w as f32));
                }
                if let Some(h) = height {
                    btn = btn.h(px(*h as f32));
                }
                if let Some(r) = rounded {
                    btn = btn.rounded(ButtonRounded::Size(px(*r as f32)));
                }
                interactive_control(btn.on_click(cx.listener(move |this, _, window, cx| {
                    this.execute_action(&action_owned, window, cx);
                })))
            }
            UiNode::Link {
                id,
                label,
                action,
                size,
                underline,
            } => {
                let link_id =
                    SharedString::from(id.clone().unwrap_or_else(|| format!("{key_prefix}-link")));
                let text = self.resolve_text(label);
                let action_owned = action.clone();
                let mut btn = Button::new(link_id).label(text).cursor_pointer();
                btn = if *underline == Some(false) {
                    btn.custom(
                        ButtonCustomVariant::new(cx)
                            .color(cx.theme().transparent)
                            .foreground(cx.theme().link)
                            .hover_foreground(cx.theme().link_hover)
                            .hover(cx.theme().transparent)
                            .active(cx.theme().transparent),
                    )
                    .px_0()
                } else {
                    btn.link()
                };
                btn = match size.unwrap_or(TextSize::Xs) {
                    TextSize::Xs => btn.xsmall(),
                    TextSize::Sm => btn.small(),
                    TextSize::Md => btn,
                    TextSize::Lg | TextSize::Xl => btn.large(),
                };
                interactive_control(btn.on_click(cx.listener(move |this, _, window, cx| {
                    this.execute_action(&action_owned, window, cx);
                })))
            }
            UiNode::Input {
                id,
                bind,
                label,
                required,
                pattern,
                validation_message,
                size,
                height,
                borderless,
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
                let mut col = v_flex().flex_1().min_w_0().gap_1();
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
                    let mut input = Input::new(entity).disabled(install::busy());
                    if *borderless {
                        input = input.appearance(false);
                    }
                    input = match size {
                        Some(TextSize::Xs) => input.xsmall().text_xs(),
                        Some(TextSize::Sm) => input.small().text_xs(),
                        Some(TextSize::Lg | TextSize::Xl) => input.large().text_base(),
                        _ => input.text_sm(),
                    };
                    // `gpui-base`'s single-line `InputBaseState` already centers
                    // its text line vertically via `min_h_full().flex().items_center()`.
                    // Clearing the outer vertical padding avoids `gpui-component`'s
                    // default `input_py(Medium) = 8px` squeezing the 32px frame
                    // below the 20px line height and pushing text onto the bottom edge.
                    let input_height = px(height.unwrap_or(34) as f32);
                    let input_px = if *borderless { px(4.0) } else { px(12.0) };
                    col = col.child(input.h(input_height).py_0().px(input_px));
                }
                if let Some(hint) = error_hint {
                    col = col.child(div().text_xs().text_color(rgb(0xC9372C)).child(hint));
                }
                col.occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .into_any_element()
            }
            UiNode::Checkbox {
                id,
                bind,
                label,
                size,
                ..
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
                let mut cb = Checkbox::new(cb_id)
                    .label(text)
                    .checked(checked)
                    .disabled(install::busy());
                if let Some(sz) = size {
                    cb = match sz {
                        TextSize::Xs => cb.xsmall(),
                        TextSize::Sm => cb.small(),
                        TextSize::Md => cb,
                        TextSize::Lg | TextSize::Xl => cb.large(),
                    };
                }
                interactive_control(cb.on_change(cx.listener(move |_, value, _, cx| {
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
                })))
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
                    row = row.child(interactive_control(btn.on_click(cx.listener(
                        move |_, _, _, cx| {
                            write_runtime(|state| {
                                state
                                    .interaction
                                    .choices
                                    .insert(key_clone.clone(), val_clone.clone());
                            });
                            cx.notify();
                        },
                    ))));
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
                    options
                        .iter()
                        .map(|opt| ChoiceOption {
                            value: opt.value.clone(),
                            label: self.resolve_text(&opt.label),
                        })
                        .collect()
                };
                let state_key = bind.as_deref().unwrap_or(id).to_string();
                let selected = if is_language {
                    self.cached_locale.clone()
                } else {
                    read_runtime(|state| state.interaction.choices.get(&state_key).cloned())
                        .flatten()
                        .unwrap_or_default()
                };
                let current_label = resolved_options
                    .iter()
                    .find(|opt| opt.value == selected)
                    .map(|opt| opt.label.clone())
                    .unwrap_or_else(|| {
                        if selected.is_empty() {
                            "...".to_string()
                        } else {
                            selected.clone()
                        }
                    });
                let menu_title = label
                    .as_deref()
                    .map(|raw| self.resolve_text(raw))
                    .unwrap_or_else(|| {
                        if is_language {
                            "Language".to_string()
                        } else {
                            id.clone()
                        }
                    });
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
                let trigger_id = SharedString::from(format!("{key_prefix}-select-trigger"));
                let control_id = id.clone();
                let opts_for_click = resolved_options;
                let selected_for_click = selected;
                let key_for_click = state_key;
                let trigger = Button::new(trigger_id)
                    .small()
                    .outline()
                    .label(format!("{current_label} ▾"))
                    .disabled(install::busy())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let already_open = this
                            .open_select
                            .as_ref()
                            .is_some_and(|menu| menu.control_id == control_id);
                        if already_open {
                            this.open_select = None;
                        } else {
                            this.open_select = Some(OpenSelectMenu {
                                control_id: control_id.clone(),
                                title: menu_title.clone(),
                                state_key: key_for_click.clone(),
                                is_language,
                                selected: selected_for_click.clone(),
                                options: opts_for_click.clone(),
                            });
                        }
                        cx.notify();
                    }));
                col.child(interactive_control(trigger)).into_any_element()
            }
            UiNode::Progress {
                id,
                show_percent,
                height,
                ..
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
                let mut bar = Progress::new(progress_id).value(percent as f32);
                if let Some(h) = height {
                    bar = bar.with_size(px(*h as f32));
                }
                col.child(bar).into_any_element()
            }
            UiNode::Divider { color } => {
                let divider_color = color
                    .as_deref()
                    .and_then(|raw| parse_rgba_hex_color(raw).ok())
                    .map(|c| Hsla::from(rgba(c)))
                    .unwrap_or(border);
                div()
                    .w_full()
                    .h(px(1.0))
                    .bg(divider_color)
                    .into_any_element()
            }
            UiNode::Spacer { width, height } => match (width, height) {
                (Some(w), Some(h)) => div()
                    .w(px(*w as f32))
                    .h(px(*h as f32))
                    .flex_shrink_0()
                    .into_any_element(),
                (Some(w), None) => div().w(px(*w as f32)).flex_shrink_0().into_any_element(),
                (None, Some(h)) => div().h(px(*h as f32)).flex_shrink_0().into_any_element(),
                (None, None) => div().flex_1().into_any_element(),
            },
        }
    }

    fn render_select_overlay(&self, menu: &OpenSelectMenu, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let border = theme.border;
        let bg = theme.background;
        let muted = theme.muted_foreground;
        let is_language = menu.is_language;
        let state_key = menu.state_key.clone();

        let mut list = v_flex()
            .id("select-popup-scroll")
            .w_full()
            .max_h(px(260.0))
            .overflow_y_scroll()
            .gap_1();
        for (index, option) in menu.options.iter().enumerate() {
            let is_selected = menu.selected == option.value;
            let opt_id = SharedString::from(format!("select-popup-opt-{index}"));
            let val_clone = option.value.clone();
            let key_clone = state_key.clone();
            let label = if is_selected {
                format!("✓ {}", option.label)
            } else {
                option.label.clone()
            };
            let mut btn = Button::new(opt_id).small().w_full().label(label);
            btn = if is_selected {
                btn.primary()
            } else {
                btn.ghost()
            };
            list = list.child(btn.on_click(cx.listener(move |this, _, _, cx| {
                this.open_select = None;
                if is_language {
                    write_runtime(|state| {
                        state.locale = val_clone.clone();
                        state
                            .interaction
                            .choices
                            .insert(key_clone.clone(), val_clone.clone());
                    });
                    crate::set_active_locale(&val_clone);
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

        div()
            .id("select-popup-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_select = None;
                cx.notify();
            }))
            .child(
                v_flex()
                    .w(px(280.0))
                    .p_3()
                    .gap_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(menu.title.clone()),
                    )
                    .child(list),
            )
            .into_any_element()
    }

    fn render_icon_spec(&mut self, spec: &str, size_px: f32) -> Option<AnyElement> {
        if let Some(icon_name) = resolve_icon_name(spec) {
            return Some(
                Icon::new(icon_name)
                    .with_size(px(size_px))
                    .into_any_element(),
            );
        }
        self.load_bundle_image(spec).map(|image| {
            img(image)
                .w(px(size_px))
                .h(px(size_px))
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        })
    }

    fn render_dialog_overlay(
        &mut self,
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

        let dialog_width = px(self.dialog_style.width.unwrap_or(400) as f32);
        let dialog_radius = px(self.dialog_style.corner_radius.unwrap_or(14) as f32);
        let button_radius = px(self.dialog_style.button_radius.unwrap_or(10) as f32);
        let card_bg = self
            .dialog_style
            .background
            .map(|c| Hsla::from(rgba(c)))
            .unwrap_or_else(|| {
                if theme.mode.is_dark() && self.page.background_color.is_some() {
                    Hsla::from(rgba(0x25303BFF))
                } else {
                    theme.popover
                }
            });
        let card_border = self
            .dialog_style
            .border_color
            .map(|c| Hsla::from(rgba(c)))
            .unwrap_or(theme.border);
        let accept_img = self
            .dialog_style
            .accept_image
            .clone()
            .and_then(|path| self.load_bundle_image(&path));
        let dismiss_img = self
            .dialog_style
            .dismiss_image
            .clone()
            .and_then(|path| self.load_bundle_image(&path));

        let mut button_row = h_flex().w_full().justify_center().gap_4();
        if kind == DialogKind::Custom {
            let single_custom = dialog.buttons.len() == 1;
            for (index, button) in dialog.buttons.iter().enumerate() {
                let btn_id = SharedString::from(format!("dialog-custom-{index}"));
                let reply_id = button.id.clone();
                let mut btn = Button::new(btn_id)
                    .h(px(38.0))
                    .rounded(ButtonRounded::Size(button_radius))
                    .label(button.label.clone());
                btn = if single_custom {
                    btn.w(px(160.0))
                } else {
                    btn.flex_1()
                };
                btn = match button.variant {
                    ButtonVariant::Primary => btn.primary().font_semibold(),
                    ButtonVariant::Secondary => btn,
                    ButtonVariant::Outline => btn.outline(),
                    ButtonVariant::Ghost => btn.ghost(),
                    ButtonVariant::Danger => btn.danger().font_semibold(),
                };
                button_row = button_row.child(btn.on_click(cx.listener(move |_, _, _, cx| {
                    close_gpui_custom_dialog(reply_id.clone());
                    cx.notify();
                })));
            }
        } else {
            if show_dismiss {
                let dismiss_el = if let Some(image) = dismiss_img {
                    div()
                        .id("dialog-dismiss")
                        .relative()
                        .flex()
                        .w(px(160.0))
                        .h(px(40.0))
                        .items_center()
                        .justify_center()
                        .overflow_hidden()
                        .rounded(button_radius)
                        .text_sm()
                        .font_semibold()
                        .text_color(gpui_kit::white())
                        .cursor_pointer()
                        .hover(|style| style.opacity(0.9))
                        .active(|style| style.opacity(0.82))
                        .child(
                            img(image)
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ObjectFit::Fill),
                        )
                        .child(div().relative().child(dismiss))
                        .on_click(cx.listener(|_, _, _, cx| {
                            close_gpui_dialog(false);
                            cx.notify();
                        }))
                        .into_any_element()
                } else {
                    Button::new("dialog-dismiss")
                        .w(px(160.0))
                        .h(px(38.0))
                        .rounded(ButtonRounded::Size(button_radius))
                        .secondary()
                        .label(dismiss)
                        .on_click(cx.listener(|_, _, _, cx| {
                            close_gpui_dialog(false);
                            cx.notify();
                        }))
                        .into_any_element()
                };
                button_row = button_row.child(dismiss_el);
            }
            let accept_el = if let Some(image) = accept_img {
                div()
                    .id("dialog-accept")
                    .relative()
                    .flex()
                    .w(px(160.0))
                    .h(px(40.0))
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .rounded(button_radius)
                    .text_sm()
                    .font_semibold()
                    .text_color(gpui_kit::white())
                    .cursor_pointer()
                    .hover(|style| style.opacity(0.9))
                    .active(|style| style.opacity(0.82))
                    .child(
                        img(image)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::Fill),
                    )
                    .child(div().relative().child(accept))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        close_gpui_dialog(true);
                        if kind == DialogKind::CloseConfirm {
                            cx.quit();
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            } else {
                Button::new("dialog-accept")
                    .w(px(160.0))
                    .h(px(38.0))
                    .rounded(ButtonRounded::Size(button_radius))
                    .primary()
                    .font_semibold()
                    .label(accept)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        close_gpui_dialog(true);
                        if kind == DialogKind::CloseConfirm {
                            cx.quit();
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            };
            button_row = button_row.child(accept_el);
        }

        let is_long_message = dialog.message.contains('\n') || dialog.message.chars().count() > 36;
        let effective_width = if is_long_message {
            dialog_width.max(px(440.0))
        } else {
            dialog_width
        };
        let message_el = if is_long_message {
            div()
                .w_full()
                .text_center()
                .text_sm()
                .child(dialog.message.clone())
        } else {
            div()
                .w_full()
                .text_center()
                .text_base()
                .font_semibold()
                .child(dialog.message.clone())
        };

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000088))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                v_flex()
                    .w(effective_width)
                    .px_8()
                    .pt_8()
                    .pb_6()
                    .gap_6()
                    .items_center()
                    .rounded(dialog_radius)
                    .border_1()
                    .border_color(card_border)
                    .bg(card_bg)
                    .shadow_lg()
                    .when(!dialog.title.trim().is_empty(), |card| {
                        card.child(
                            div()
                                .w_full()
                                .text_center()
                                .text_base()
                                .font_semibold()
                                .child(dialog.title.clone()),
                        )
                    })
                    .child(message_el)
                    .child(button_row),
            )
    }
}

impl Render for WizardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_inputs(window, cx);
        self.sync_window_size(window);
        let theme = cx.theme();
        let background = self
            .page
            .background_color
            .as_deref()
            .and_then(|raw| parse_rgba_hex_color(raw).ok())
            .map(|c| Hsla::from(rgba(c)))
            .unwrap_or(theme.background);
        let foreground = theme.foreground;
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
        let chrome = self.page.chrome;
        let corner_radius = self.page.corner_radius;
        let hero_height = self
            .page
            .expanded_height
            .map(|_| self.page.resolved_height() as f32);
        let bg_bind = self.page.background_bind.clone();
        let bg_src = self.page.background_image.clone();
        let bg_image = self.resolve_image(bg_bind.as_deref(), bg_src.as_deref());
        let gradient = self.page.overlay_gradient.clone();
        let nodes = self.page.body.clone();
        let mut body = v_flex()
            .relative()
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
        let accent_hex = self.accent_hex;
        let mut root = v_flex()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(background)
            .text_color(foreground)
            .when(chrome == ChromeStyle::Frameless, |root| {
                root.on_mouse_down(MouseButton::Left, cx.listener(Self::begin_window_drag))
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, _| {
                        if event.pressed_button != Some(MouseButton::Left) {
                            this.window_drag = None;
                            return;
                        }
                        if let Some(drag) = &this.window_drag {
                            drag.update();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| {
                            this.window_drag = None;
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| {
                            this.window_drag = None;
                        }),
                    )
            });
        root.text_style().font_fallbacks = Some(FontFallbacks::from_fonts(vec![
            "Segoe UI".to_string(),
            "Microsoft YaHei UI".to_string(),
        ]));
        if let Some(radius) = corner_radius
            && radius > 0
        {
            root = root.rounded(px(radius as f32));
        }
        if let Some(border_hex) = self.page.border_color.as_deref()
            && let Ok(border_rgba) = parse_rgba_hex_color(border_hex)
        {
            root = root.border_1().border_color(rgba(border_rgba));
        }
        if let Some(image) = bg_image {
            let mut bg_layer = div().absolute().top_0().left_0().right_0();
            bg_layer = if let Some(h) = hero_height {
                bg_layer.h(px(h))
            } else {
                bg_layer.bottom_0()
            };
            root = root.child(bg_layer.child(img(image).size_full().object_fit(ObjectFit::Cover)));
        }
        if let Some(grad) = gradient
            && let (Ok(from_rgba), Ok(to_rgba)) = (
                parse_rgba_hex_color(&grad.from),
                parse_rgba_hex_color(&grad.to),
            )
        {
            let mut grad_layer = div().absolute().top_0().left_0().right_0();
            grad_layer = if let Some(h) = hero_height {
                grad_layer.h(px(h))
            } else {
                grad_layer.bottom_0()
            };
            root = root.child(grad_layer.bg(linear_gradient(
                grad.angle,
                linear_color_stop(rgba(from_rgba), 0.0),
                linear_color_stop(rgba(to_rgba), 1.0),
            )));
        }
        if chrome == ChromeStyle::Standard {
            root = root.child(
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
                                    apply_accent_theme(cx, accent_hex);
                                })),
                        ),
                ),
            );
        }
        root = root.child(body);

        if let Some(menu) = self.open_select.as_ref() {
            root = root.child(self.render_select_overlay(menu, cx));
        }
        if let Some(dialog_state) = dialog {
            root = root.child(self.render_dialog_overlay(&dialog_state, cx));
        }
        root
    }
}

fn resolve_icon_name(name: &str) -> Option<IconName> {
    match name.trim().to_ascii_lowercase().as_str() {
        "minimize" | "window_minimize" => Some(IconName::WindowMinimize),
        "maximize" | "window_maximize" => Some(IconName::WindowMaximize),
        "restore" | "window_restore" => Some(IconName::WindowRestore),
        "close" | "window_close" => Some(IconName::WindowClose),
        "chevron_down" | "arrow_down" => Some(IconName::ChevronDown),
        "chevron_up" | "arrow_up" => Some(IconName::ChevronUp),
        "chevron_left" => Some(IconName::ChevronLeft),
        "chevron_right" => Some(IconName::ChevronRight),
        "check" => Some(IconName::Check),
        "folder" => Some(IconName::Folder),
        "folder_open" => Some(IconName::FolderOpen),
        _ => None,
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
            | UiNode::Card { children, .. }
            | UiNode::Stack { children, .. } => collect_input_specs(children, out),
            UiNode::Positioned { child, .. } => {
                collect_input_specs(std::slice::from_ref(child), out)
            }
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
            | UiNode::Card { children, .. }
            | UiNode::Stack { children, .. } => {
                if !validate_page_inputs(children) {
                    return false;
                }
            }
            UiNode::Positioned { child, .. } => {
                if !validate_page_inputs(std::slice::from_ref(child)) {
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

fn sync_dialog_labels_from_locale(locale_strings: &HashMap<String, String>) {
    write_runtime(|state| {
        if let Some(msg) = locale_strings
            .get("close_confirm_message")
            .or_else(|| locale_strings.get("MSG_INSTALL_INCOMPLETE"))
        {
            state.ui.close_confirm_message = msg.clone();
        }
        if let Some(ok) = locale_strings
            .get("ok")
            .or_else(|| locale_strings.get("UI_BTN_OK"))
        {
            state.ui.dialog_accept_label = ok.clone();
        }
        if let Some(cancel) = locale_strings
            .get("cancel")
            .or_else(|| locale_strings.get("UI_BTN_MSGBOX_CANCEL"))
        {
            state.ui.dialog_dismiss_label = cancel.clone();
        }
        if let Some(yes) = locale_strings.get("yes") {
            state.ui.dialog_yes_label = yes.clone();
        }
        if let Some(no) = locale_strings.get("no") {
            state.ui.dialog_no_label = no.clone();
        }
    });
}

fn open_gpui_close_confirm(locale_strings: &HashMap<String, String>) {
    answer_pending_dialog(false);
    write_runtime(|state| {
        let accept = locale_strings
            .get("close_confirm_ok")
            .cloned()
            .unwrap_or_else(|| state.ui.dialog_accept_label.clone());
        let dismiss = locale_strings
            .get("close_confirm_cancel")
            .cloned()
            .unwrap_or_else(|| state.ui.dialog_dismiss_label.clone());
        state.interaction.dialog = Some(DialogState {
            kind: DialogKind::CloseConfirm,
            title: String::new(),
            message: state.ui.close_confirm_message.clone(),
            accept_label: accept,
            dismiss_label: dismiss,
            buttons: Vec::new(),
        });
    });
}

fn close_gpui_dialog(accepted: bool) {
    write_runtime(|state| {
        state.interaction.dialog = None;
    });
    answer_pending_dialog(accepted);
}

fn close_gpui_custom_dialog(button_id: String) {
    write_runtime(|state| {
        state.interaction.dialog = None;
    });
    answer_pending_custom_dialog(button_id);
}

fn eval_runtime_condition(state: &RuntimeState, expr: &str) -> bool {
    if expr == "install_path_valid" {
        let dir = state
            .interaction
            .text_input_values
            .get("editDir")
            .map(String::as_str)
            .unwrap_or("");
        return is_install_path_valid(dir);
    }
    if expr == "disk_space_ok" {
        let dir = state
            .interaction
            .text_input_values
            .get("editDir")
            .map(String::as_str)
            .unwrap_or("");
        let required_mb = state
            .files
            .get("installer_config.json")
            .and_then(|raw| serde_json::from_slice::<Value>(raw).ok())
            .and_then(|cfg| cfg["install"]["required_space_mb"].as_u64())
            .unwrap_or(0);
        if required_mb == 0 {
            return true;
        }
        let required_bytes = required_mb.saturating_mul(1024 * 1024);
        return disk_free_bytes(Path::new(dir)).is_some_and(|free| free >= required_bytes);
    }
    if let Some(rest) = expr.strip_prefix("state:") {
        let guard = state.shared_state.lock().ok();
        let Some(map) = guard.as_deref() else {
            return false;
        };
        if let Some((key, expected)) = rest.split_once('=') {
            return map.get(key.trim()).map(String::as_str) == Some(expected.trim());
        }
        return map
            .get(rest.trim())
            .is_some_and(|val| !val.is_empty() && val != "false" && val != "0");
    }
    if let Some(&visible) = state.interaction.panel_visibility.get(expr) {
        return visible;
    }
    let canonical = checkbox_state_key(expr, None);
    if let Some(&checked) = state
        .interaction
        .checkbox_states
        .get(canonical)
        .or_else(|| state.interaction.checkbox_states.get(expr))
    {
        return checked;
    }
    if let Some(value) = state
        .interaction
        .text_input_values
        .get(input_state_key(expr, None))
        .or_else(|| state.interaction.text_input_values.get(expr))
    {
        return !value.trim().is_empty();
    }
    if let Some(choice) = state.interaction.choices.get(expr) {
        return !choice.trim().is_empty();
    }
    false
}

pub(crate) fn is_install_path_valid(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let path = Path::new(trimmed);
    if !path.is_absolute() {
        return false;
    }
    let has_normal = path
        .components()
        .any(|component| matches!(component, std::path::Component::Normal(_)));
    if !has_normal {
        return false;
    }
    let after_drive = trimmed
        .get(2..)
        .filter(|_| trimmed.as_bytes().get(1) == Some(&b':'))
        .unwrap_or(trimmed);
    !after_drive
        .chars()
        .any(|ch| matches!(ch, '<' | '>' | '"' | '|' | '?' | '*'))
}

fn detect_image_format(bytes: &[u8], path_hint: &str) -> gpui_kit::ImageFormat {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return gpui_kit::ImageFormat::Png;
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return gpui_kit::ImageFormat::Jpeg;
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return gpui_kit::ImageFormat::Webp;
    }
    if bytes.starts_with(b"GIF8") {
        return gpui_kit::ImageFormat::Gif;
    }
    if bytes.starts_with(b"BM") {
        return gpui_kit::ImageFormat::Bmp;
    }
    if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return gpui_kit::ImageFormat::Ico;
    }
    let lower = path_hint.to_ascii_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        gpui_kit::ImageFormat::Jpeg
    } else if lower.ends_with(".webp") {
        gpui_kit::ImageFormat::Webp
    } else if lower.ends_with(".gif") {
        gpui_kit::ImageFormat::Gif
    } else if lower.ends_with(".bmp") {
        gpui_kit::ImageFormat::Bmp
    } else if lower.ends_with(".ico") {
        gpui_kit::ImageFormat::Ico
    } else {
        gpui_kit::ImageFormat::Png
    }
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
    let spec = parse_page_spec(raw)?;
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
        "zh-TW" | "zh-HK" => "繁體中文".to_string(),
        "en-US" | "en" => "English".to_string(),
        "ja-JP" | "ja" => "日本語".to_string(),
        "ko-KR" | "ko" => "한국어".to_string(),
        "ru" | "ru-RU" => "Русский".to_string(),
        "de" | "de-DE" => "Deutsch".to_string(),
        "fr" | "fr-FR" => "Français".to_string(),
        "es" | "es-ES" => "Español".to_string(),
        "pt" | "pt-PT" | "pt-BR" => "Português".to_string(),
        "th" | "th-TH" => "ไทย".to_string(),
        "id" | "id-ID" => "Bahasa Indonesia".to_string(),
        "vi" | "vi-VN" => "Tiếng Việt".to_string(),
        other => other.to_string(),
    }
}

fn hash_unordered_map<V: Hash>(map: &HashMap<String, V>) -> u64 {
    let mut acc = (map.len() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for (k, v) in map {
        let mut h = DefaultHasher::new();
        k.hash(&mut h);
        v.hash(&mut h);
        acc = acc.wrapping_add(h.finish());
    }
    acc
}

fn runtime_render_fingerprint(state: &RuntimeState) -> u64 {
    let mut h = DefaultHasher::new();
    state.locale.hash(&mut h);
    state.close_requested.hash(&mut h);
    state.dynamic_images_version.hash(&mut h);
    state.ui.product_name.hash(&mut h);
    state.interaction.page_index.hash(&mut h);
    state.interaction.progress.hash(&mut h);
    state.interaction.status_key.hash(&mut h);
    state.interaction.status_text.hash(&mut h);
    hash_unordered_map(&state.interaction.checkbox_states).hash(&mut h);
    hash_unordered_map(&state.interaction.choices).hash(&mut h);
    hash_unordered_map(&state.interaction.panel_visibility).hash(&mut h);
    hash_unordered_map(&state.interaction.text_input_values).hash(&mut h);
    match &state.interaction.dialog {
        None => 0u8.hash(&mut h),
        Some(dialog) => {
            1u8.hash(&mut h);
            (dialog.kind as u8).hash(&mut h);
            dialog.title.hash(&mut h);
            dialog.message.hash(&mut h);
            dialog.accept_label.hash(&mut h);
            dialog.dismiss_label.hash(&mut h);
            dialog.buttons.len().hash(&mut h);
            for button in &dialog.buttons {
                button.id.hash(&mut h);
                button.label.hash(&mut h);
                (button.variant as u8).hash(&mut h);
            }
        }
    }
    if let Ok(shared) = state.shared_state.lock() {
        hash_unordered_map(&shared).hash(&mut h);
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{detect_image_format, hash_unordered_map, is_install_path_valid};

    #[test]
    fn unordered_map_fingerprint_is_order_independent_and_tracks_changes() {
        let mut a = HashMap::new();
        a.insert("alpha".to_string(), "1".to_string());
        a.insert("beta".to_string(), "2".to_string());

        let mut b = HashMap::new();
        b.insert("beta".to_string(), "2".to_string());
        b.insert("alpha".to_string(), "1".to_string());

        assert_eq!(hash_unordered_map(&a), hash_unordered_map(&b));

        b.insert("beta".to_string(), "3".to_string());
        assert_ne!(hash_unordered_map(&a), hash_unordered_map(&b));
    }

    #[test]
    fn gpui_install_path_validation_and_image_magic_detection() {
        assert!(is_install_path_valid(r"C:\Program Files\PrismStudio"));
        assert!(!is_install_path_valid(""));
        assert!(!is_install_path_valid("relative\\dir"));
        assert!(!is_install_path_valid(r"C:\"));
        assert!(!is_install_path_valid(r"C:\Bad<Name>"));

        assert_eq!(
            detect_image_format(b"\x89PNG\r\n\x1a\nrest", "banner.tmp"),
            gpui_kit::ImageFormat::Png
        );
        assert_eq!(
            detect_image_format(&[0xFF, 0xD8, 0xFF, 0xE0], "banner.tmp"),
            gpui_kit::ImageFormat::Jpeg
        );
        assert_eq!(
            detect_image_format(b"RIFF1234WEBPdata", "banner.tmp"),
            gpui_kit::ImageFormat::Webp
        );
        assert_eq!(
            detect_image_format(b"unknown", "photo.jpg"),
            gpui_kit::ImageFormat::Jpeg
        );
    }
}
