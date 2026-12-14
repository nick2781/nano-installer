//! Declarative JSON page and theme specification for the `gpui-kit` runtime UI.
//!
//! Projects can author installer and uninstaller pages as structured `.json`
//! documents targeting `gpui-kit` components directly (headings, cards, rows,
//! columns, buttons, inputs, checkboxes, radio groups, selects, progress bars,
//! and links), alongside `ui.renderer`, `ui.theme`, and `ui.accent` settings
//! in `installer_config.json`. Existing `.xml` layouts remain supported and can
//! either keep the legacy Win32 renderer or opt into `gpui-kit` via
//! `"ui": { "renderer": "gpui" }`.

#[cfg(any(feature = "builder", test))]
use std::collections::HashSet;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::Value;

#[cfg(windows)]
use crate::{InteractionState, config_value_as_string};

pub(crate) const DEFAULT_PAGE_WIDTH: u32 = 680;
pub(crate) const DEFAULT_PAGE_HEIGHT: u32 = 440;
pub(crate) const DEFAULT_PAGE_PADDING: u32 = 24;
pub(crate) const DEFAULT_PAGE_GAP: u32 = 14;

/// Which presentation engine renders the interactive wizard window.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum UiRenderer {
    /// Automatically uses `gpui-kit` for `.json` layouts and the legacy Win32
    /// renderer for `.xml` layouts.
    #[default]
    Auto,
    /// Forces the `gpui-kit` renderer (converting `.xml` pages if needed).
    Gpui,
    /// Forces the legacy Win32 GDI/WIC renderer (for `.xml` layouts).
    Win32,
}

/// Appearance mode for the `gpui-kit` runtime UI.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum UiThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

/// Optional custom dialog styling parsed from `ui.dialog` in `installer_config.json`.
#[allow(dead_code)]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct UiDialogStyle {
    pub(crate) width: Option<u32>,
    pub(crate) background: Option<u32>,
    pub(crate) border_color: Option<u32>,
    pub(crate) corner_radius: Option<u32>,
    pub(crate) accept_image: Option<String>,
    pub(crate) dismiss_image: Option<String>,
    pub(crate) button_radius: Option<u32>,
}

/// Parsed `ui` configuration controlling renderer and `gpui-kit` theming.
#[allow(dead_code)]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct UiSettings {
    pub(crate) renderer: UiRenderer,
    pub(crate) theme: UiThemeMode,
    pub(crate) accent: Option<u32>,
    pub(crate) dialog: UiDialogStyle,
}

#[allow(dead_code)]
impl UiSettings {
    pub(crate) fn from_config(config: &Value) -> Result<Self> {
        let ui = &config["ui"];
        let renderer = match ui["renderer"].as_str() {
            None | Some("auto") => UiRenderer::Auto,
            Some("gpui") => UiRenderer::Gpui,
            Some("win32") => UiRenderer::Win32,
            Some(other) => bail!(
                "ui.renderer must be one of \"auto\", \"gpui\", or \"win32\" (got \"{other}\")"
            ),
        };
        let theme = match ui["theme"].as_str() {
            None | Some("system") => UiThemeMode::System,
            Some("light") => UiThemeMode::Light,
            Some("dark") => UiThemeMode::Dark,
            Some(other) => bail!(
                "ui.theme must be one of \"system\", \"light\", or \"dark\" (got \"{other}\")"
            ),
        };
        let accent = match ui["accent"].as_str() {
            None => None,
            Some(raw) => {
                Some(parse_hex_color(raw).with_context(|| format!("invalid ui.accent \"{raw}\""))?)
            }
        };
        let dialog_cfg = &ui["dialog"];
        let dialog = UiDialogStyle {
            width: dialog_cfg["width"].as_u64().map(|v| v as u32),
            background: match dialog_cfg["background"].as_str() {
                None => None,
                Some(raw) => Some(
                    parse_rgba_hex_color(raw)
                        .with_context(|| format!("invalid ui.dialog.background \"{raw}\""))?,
                ),
            },
            border_color: match dialog_cfg["border_color"].as_str() {
                None => None,
                Some(raw) => Some(
                    parse_rgba_hex_color(raw)
                        .with_context(|| format!("invalid ui.dialog.border_color \"{raw}\""))?,
                ),
            },
            corner_radius: dialog_cfg["corner_radius"].as_u64().map(|v| v as u32),
            accept_image: dialog_cfg["accept_image"].as_str().map(str::to_string),
            dismiss_image: dialog_cfg["dismiss_image"].as_str().map(str::to_string),
            button_radius: dialog_cfg["button_radius"].as_u64().map(|v| v as u32),
        };
        Ok(Self {
            renderer,
            theme,
            accent,
            dialog,
        })
    }
}

/// Parses a `#RRGGBB` or `RRGGBB` hex color into a 24-bit `0xRRGGBB` integer.
pub(crate) fn parse_hex_color(raw: &str) -> Result<u32> {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("color must be a 6-digit hex value like #009789");
    }
    u32::from_str_radix(hex, 16).context("invalid hex color")
}

/// Returns `true` when `path` points to a declarative `.json` page layout.
pub(crate) fn is_json_layout(path: &str) -> bool {
    path.trim().to_ascii_lowercase().ends_with(".json")
}

/// Decides whether the interactive wizard should launch the `gpui-kit` window.
#[allow(dead_code)]
pub(crate) fn should_use_gpui_renderer(config: &Value, first_layout_path: &str) -> bool {
    let settings = UiSettings::from_config(config).unwrap_or_default();
    match settings.renderer {
        UiRenderer::Gpui => true,
        UiRenderer::Win32 => false,
        UiRenderer::Auto => is_json_layout(first_layout_path),
    }
}

/// Parses a `#RRGGBB`, `RRGGBB`, `#RRGGBBAA`, or `RRGGBBAA` color into `0xRRGGBBAA`.
#[allow(dead_code)]
pub(crate) fn parse_rgba_hex_color(raw: &str) -> Result<u32> {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("color must be a 6-digit or 8-digit hex value like #00000088");
    }
    match hex.len() {
        6 => {
            let rgb = u32::from_str_radix(hex, 16).context("invalid hex color")?;
            Ok((rgb << 8) | 0xFF)
        }
        8 => u32::from_str_radix(hex, 16).context("invalid hex color"),
        _ => bail!("color must be a 6-digit or 8-digit hex value like #00000088"),
    }
}

/// Window chrome style for a declarative JSON page.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ChromeStyle {
    /// Native `gpui-kit` title bar with theme toggle and system controls.
    #[default]
    Standard,
    /// Borderless canvas with optional rounded corners and draggable background;
    /// pages provide their own close/minimize controls via overlay nodes.
    Frameless,
}

/// Linear gradient overlay drawn over a page background image.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GradientSpec {
    pub(crate) from: String,
    pub(crate) to: String,
    #[serde(default = "default_gradient_angle")]
    pub(crate) angle: f32,
}

fn default_gradient_angle() -> f32 {
    180.0
}

/// Object-fit mode for `UiNode::Image`.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ImageFit {
    #[default]
    Contain,
    Cover,
    Fill,
}

/// Semantic text color tone for `UiNode::Text`.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TextTone {
    #[default]
    Default,
    Muted,
    Danger,
    Accent,
    Success,
}

/// Top-level declarative JSON page specification.
#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PageSpec {
    #[serde(default)]
    pub(crate) width: Option<u32>,
    #[serde(default)]
    pub(crate) height: Option<u32>,
    #[serde(default)]
    pub(crate) expanded_height: Option<u32>,
    #[serde(default)]
    pub(crate) expanded_panel: Option<String>,
    #[serde(default)]
    pub(crate) chrome: ChromeStyle,
    #[serde(default)]
    pub(crate) corner_radius: Option<u32>,
    #[serde(default)]
    pub(crate) border_color: Option<String>,
    #[serde(default)]
    pub(crate) background_color: Option<String>,
    #[serde(default)]
    pub(crate) background_image: Option<String>,
    #[serde(default)]
    pub(crate) background_bind: Option<String>,
    #[serde(default)]
    pub(crate) overlay_gradient: Option<GradientSpec>,
    #[serde(default)]
    pub(crate) title: Option<String>,
    #[serde(default)]
    pub(crate) padding: Option<u32>,
    #[serde(default)]
    pub(crate) gap: Option<u32>,
    #[serde(default)]
    pub(crate) body: Vec<UiNode>,
}

#[allow(dead_code)]
impl PageSpec {
    pub(crate) fn resolved_width(&self) -> u32 {
        self.width.unwrap_or(DEFAULT_PAGE_WIDTH).max(360)
    }

    pub(crate) fn resolved_height(&self) -> u32 {
        self.height.unwrap_or(DEFAULT_PAGE_HEIGHT).max(240)
    }

    pub(crate) fn resolved_padding(&self) -> u32 {
        self.padding.unwrap_or(DEFAULT_PAGE_PADDING)
    }

    pub(crate) fn resolved_gap(&self) -> u32 {
        self.gap.unwrap_or(DEFAULT_PAGE_GAP)
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChoiceOption {
    pub(crate) value: String,
    pub(crate) label: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Align {
    #[default]
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Justify {
    #[default]
    Start,
    Center,
    End,
    Between,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TextSize {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ButtonVariant {
    Primary,
    #[default]
    Secondary,
    Outline,
    Ghost,
    Danger,
}

/// Declarative UI tree node rendered natively with `gpui-kit` components.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum UiNode {
    Column {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        gap: Option<u32>,
        #[serde(default)]
        padding: Option<u32>,
        #[serde(default)]
        padding_x: Option<u32>,
        #[serde(default)]
        padding_y: Option<u32>,
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        fit: bool,
        #[serde(default)]
        background: Option<String>,
        #[serde(default)]
        border_color: Option<String>,
        #[serde(default)]
        corner_radius: Option<u32>,
        #[serde(default)]
        align: Align,
        #[serde(default)]
        justify: Justify,
        #[serde(default)]
        scroll: bool,
        #[serde(default)]
        visible_when: Option<String>,
        #[serde(default)]
        children: Vec<UiNode>,
    },
    Row {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        gap: Option<u32>,
        #[serde(default)]
        padding: Option<u32>,
        #[serde(default)]
        padding_x: Option<u32>,
        #[serde(default)]
        padding_y: Option<u32>,
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        fit: bool,
        #[serde(default)]
        background: Option<String>,
        #[serde(default)]
        border_color: Option<String>,
        #[serde(default)]
        corner_radius: Option<u32>,
        #[serde(default)]
        align: Align,
        #[serde(default)]
        justify: Justify,
        #[serde(default)]
        visible_when: Option<String>,
        #[serde(default)]
        children: Vec<UiNode>,
    },
    Card {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        gap: Option<u32>,
        #[serde(default)]
        padding: Option<u32>,
        #[serde(default)]
        visible_when: Option<String>,
        #[serde(default)]
        children: Vec<UiNode>,
    },
    Stack {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        visible_when: Option<String>,
        #[serde(default)]
        children: Vec<UiNode>,
    },
    Positioned {
        #[serde(default)]
        top: Option<i32>,
        #[serde(default)]
        right: Option<i32>,
        #[serde(default)]
        bottom: Option<i32>,
        #[serde(default)]
        left: Option<i32>,
        #[serde(default)]
        visible_when: Option<String>,
        child: Box<UiNode>,
    },
    Heading {
        text: String,
        #[serde(default)]
        size: TextSize,
        #[serde(default)]
        visible_when: Option<String>,
    },
    Text {
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        bind: Option<String>,
        #[serde(default)]
        muted: bool,
        #[serde(default)]
        tone: TextTone,
        #[serde(default)]
        size: TextSize,
        #[serde(default)]
        visible_when: Option<String>,
    },
    Image {
        #[serde(default)]
        src: Option<String>,
        #[serde(default)]
        bind: Option<String>,
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        fit: ImageFit,
        #[serde(default)]
        rounded: bool,
        #[serde(default)]
        visible_when: Option<String>,
    },
    Button {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        label: String,
        #[serde(default)]
        variant: ButtonVariant,
        action: String,
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        icon_right: Option<String>,
        #[serde(default)]
        icon_right_badge_bg: Option<String>,
        #[serde(default)]
        icon_size: Option<u32>,
        #[serde(default)]
        background_image: Option<String>,
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        size: Option<TextSize>,
        #[serde(default)]
        rounded: Option<u32>,
        #[serde(default)]
        requires: Vec<String>,
        #[serde(default)]
        visible_when: Option<String>,
    },
    Input {
        id: String,
        #[serde(default)]
        bind: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(default)]
        default: Option<String>,
        #[serde(default)]
        required: bool,
        #[serde(default)]
        pattern: Option<String>,
        #[serde(default)]
        validation_message: Option<String>,
        #[serde(default)]
        size: Option<TextSize>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        borderless: bool,
    },
    Checkbox {
        id: String,
        #[serde(default)]
        bind: Option<String>,
        label: String,
        #[serde(default)]
        checked: Option<bool>,
        #[serde(default)]
        size: Option<TextSize>,
    },
    RadioGroup {
        id: String,
        #[serde(default)]
        bind: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        default: Option<String>,
        #[serde(default)]
        options: Vec<ChoiceOption>,
    },
    Select {
        id: String,
        #[serde(default)]
        bind: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        default: Option<String>,
        #[serde(default)]
        options: Vec<ChoiceOption>,
    },
    Progress {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        bind: Option<String>,
        #[serde(default = "default_true")]
        show_percent: bool,
        #[serde(default)]
        height: Option<u32>,
    },
    Link {
        #[serde(default)]
        id: Option<String>,
        label: String,
        action: String,
        #[serde(default)]
        size: Option<TextSize>,
        #[serde(default)]
        underline: Option<bool>,
    },
    Divider {
        #[serde(default)]
        color: Option<String>,
    },
    Spacer {
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
    },
}

fn default_true() -> bool {
    true
}

/// Parses a declarative `.json` page layout (stripping UTF-8 BOM if present).
pub(crate) fn parse_page_spec(bytes: &[u8]) -> Result<PageSpec> {
    let trimmed = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    serde_json::from_slice::<PageSpec>(trimmed).context("invalid JSON page layout")
}

/// Collects every `@locale_key` referenced anywhere inside a `PageSpec`.
#[cfg(any(feature = "builder", test))]
pub(crate) fn collect_locale_keys_from_spec(spec: &PageSpec, keys: &mut HashSet<String>) {
    if let Some(title) = &spec.title {
        collect_key_if_prefixed(title, keys);
    }
    for node in &spec.body {
        collect_locale_keys_from_node(node, keys);
    }
}

#[cfg(any(feature = "builder", test))]
fn collect_key_if_prefixed(value: &str, keys: &mut HashSet<String>) {
    if let Some(key) = value.trim().strip_prefix('@')
        && !key.is_empty()
    {
        keys.insert(key.to_string());
    }
}

#[cfg(any(feature = "builder", test))]
fn collect_locale_keys_from_node(node: &UiNode, keys: &mut HashSet<String>) {
    match node {
        UiNode::Column { children, .. }
        | UiNode::Row { children, .. }
        | UiNode::Card { children, .. }
        | UiNode::Stack { children, .. } => {
            for child in children {
                collect_locale_keys_from_node(child, keys);
            }
        }
        UiNode::Positioned { child, .. } => collect_locale_keys_from_node(child, keys),
        UiNode::Heading { text, .. } => collect_key_if_prefixed(text, keys),
        UiNode::Text { text, .. } => {
            if let Some(text) = text {
                collect_key_if_prefixed(text, keys);
            }
        }
        UiNode::Button { label, .. } | UiNode::Link { label, .. } => {
            collect_key_if_prefixed(label, keys);
        }
        UiNode::Input {
            label,
            placeholder,
            validation_message,
            ..
        } => {
            if let Some(label) = label {
                collect_key_if_prefixed(label, keys);
            }
            if let Some(placeholder) = placeholder {
                collect_key_if_prefixed(placeholder, keys);
            }
            if let Some(msg) = validation_message {
                collect_key_if_prefixed(msg, keys);
            }
        }
        UiNode::Checkbox { label, .. } => collect_key_if_prefixed(label, keys),
        UiNode::RadioGroup { label, options, .. } | UiNode::Select { label, options, .. } => {
            if let Some(label) = label {
                collect_key_if_prefixed(label, keys);
            }
            for option in options {
                collect_key_if_prefixed(&option.label, keys);
            }
        }
        UiNode::Image { .. }
        | UiNode::Progress { .. }
        | UiNode::Divider { .. }
        | UiNode::Spacer { .. } => {}
    }
}

/// Seeds `InteractionState` defaults from a declarative JSON `PageSpec`.
#[cfg(windows)]
pub(crate) fn seed_interaction_from_spec(
    spec: &PageSpec,
    config: &Value,
    interaction: &mut InteractionState,
) {
    for node in &spec.body {
        seed_node(node, config, interaction);
    }
}

fn canonical_checkbox_key<'a>(id: &'a str, bind: Option<&'a str>) -> &'a str {
    match bind.unwrap_or(id) {
        "agreement" => "chkAgreement",
        "desktop_shortcut" => "chkDesktop",
        "start_menu" => "chkStartMenu",
        "autostart" => "chkAutoStart",
        "remove_user_data" => "chkRemoveUserData",
        other => other,
    }
}

fn canonical_input_key<'a>(id: &'a str, bind: Option<&'a str>) -> &'a str {
    match bind.unwrap_or(id) {
        "install_path" => "editDir",
        other => other,
    }
}

#[allow(dead_code)]
pub(crate) fn checkbox_state_key<'a>(id: &'a str, bind: Option<&'a str>) -> &'a str {
    canonical_checkbox_key(id, bind)
}

#[allow(dead_code)]
pub(crate) fn input_state_key<'a>(id: &'a str, bind: Option<&'a str>) -> &'a str {
    canonical_input_key(id, bind)
}

#[cfg(windows)]
fn seed_node(node: &UiNode, config: &Value, interaction: &mut InteractionState) {
    match node {
        UiNode::Column { children, .. }
        | UiNode::Row { children, .. }
        | UiNode::Card { children, .. }
        | UiNode::Stack { children, .. } => {
            for child in children {
                seed_node(child, config, interaction);
            }
        }
        UiNode::Positioned { child, .. } => seed_node(child, config, interaction),
        UiNode::Checkbox {
            id, bind, checked, ..
        } => {
            let key = canonical_checkbox_key(id, bind.as_deref());
            let initial = checked.unwrap_or_else(|| match bind.as_deref().unwrap_or(id) {
                "desktop_shortcut" | "chkDesktop" => config["shortcuts"]["desktop_default"]
                    .as_bool()
                    .unwrap_or(true),
                "start_menu" | "chkStartMenu" => {
                    config["shortcuts"]["start_menu"].as_bool().unwrap_or(true)
                }
                "autostart" | "chkAutoStart" => {
                    config["autostart"]["default"].as_bool().unwrap_or(false)
                }
                other => config["components"]["items"]
                    .as_array()
                    .and_then(|items| items.iter().find(|item| item["id"].as_str() == Some(other)))
                    .map(|item| {
                        item["required"].as_bool().unwrap_or(false)
                            || item["default"].as_bool().unwrap_or(true)
                    })
                    .unwrap_or(false),
            });
            interaction
                .checkbox_states
                .entry(key.to_string())
                .or_insert(initial);
            if key != id {
                interaction
                    .checkbox_states
                    .entry(id.clone())
                    .or_insert(initial);
            }
        }
        UiNode::Input {
            id, bind, default, ..
        } => {
            let key = canonical_input_key(id, bind.as_deref());
            let value = default.clone().or_else(|| {
                if bind.as_deref() == Some("install_path") || id == "editDir" {
                    config_value_as_string(config, "install.default_path")
                } else {
                    None
                }
            });
            if let Some(value) = value {
                interaction
                    .text_input_values
                    .entry(key.to_string())
                    .or_insert(value);
            }
        }
        UiNode::RadioGroup {
            id,
            bind,
            default,
            options,
            ..
        }
        | UiNode::Select {
            id,
            bind,
            default,
            options,
            ..
        } => {
            if bind.as_deref() == Some("language") {
                return;
            }
            let key = bind.as_deref().unwrap_or(id);
            let value = default
                .clone()
                .or_else(|| options.first().map(|option| option.value.clone()));
            if let Some(value) = value {
                interaction.choices.entry(key.to_string()).or_insert(value);
            }
        }
        _ => {}
    }
}

/// Converts a legacy `.xml` layout into a best-effort `PageSpec` when a project
/// sets `"ui": { "renderer": "gpui" }` without rewriting its XML pages yet.
#[allow(dead_code)]
pub(crate) fn xml_to_page_spec(xml: &str) -> Result<PageSpec> {
    let document = roxmltree::Document::parse(xml).context("invalid XML page layout")?;
    let root = document.root_element();
    let width = root
        .attribute("width")
        .and_then(|value| value.parse::<u32>().ok());
    let height = root
        .attribute("height")
        .and_then(|value| value.parse::<u32>().ok());
    let mut body = Vec::new();
    for child in root.children().filter(|node| node.is_element()) {
        if let Some(node) = convert_xml_node(child) {
            body.push(node);
        }
    }
    Ok(PageSpec {
        width,
        height,
        padding: Some(DEFAULT_PAGE_PADDING),
        gap: Some(DEFAULT_PAGE_GAP),
        body,
        ..PageSpec::default()
    })
}

fn convert_xml_node(element: roxmltree::Node<'_, '_>) -> Option<UiNode> {
    match element.tag_name().name() {
        "VBox" | "Content" | "Panel" | "Container" => {
            let children: Vec<UiNode> = element
                .children()
                .filter(|child| child.is_element())
                .filter_map(convert_xml_node)
                .collect();
            if children.is_empty() {
                None
            } else {
                Some(UiNode::Column {
                    id: element.attribute("id").map(str::to_string),
                    gap: Some(10),
                    padding: None,
                    padding_x: None,
                    padding_y: None,
                    width: None,
                    height: None,
                    fit: false,
                    background: None,
                    border_color: None,
                    corner_radius: None,
                    align: Align::Stretch,
                    justify: Justify::Start,
                    scroll: element.attribute("scroll") == Some("true"),
                    visible_when: None,
                    children,
                })
            }
        }
        "HBox" => {
            let children: Vec<UiNode> = element
                .children()
                .filter(|child| child.is_element())
                .filter_map(convert_xml_node)
                .collect();
            if children.is_empty() {
                None
            } else {
                Some(UiNode::Row {
                    id: element.attribute("id").map(str::to_string),
                    gap: Some(10),
                    padding: None,
                    padding_x: None,
                    padding_y: None,
                    width: None,
                    height: None,
                    fit: false,
                    background: None,
                    border_color: None,
                    corner_radius: None,
                    align: Align::Center,
                    justify: Justify::Start,
                    visible_when: None,
                    children,
                })
            }
        }
        "Label" => {
            let text = element.attribute("text").map(str::to_string).or_else(|| {
                element
                    .text()
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
            });
            let bind = element
                .attribute("value-source")
                .map(str::to_string)
                .or_else(|| {
                    let id = element.attribute("id").unwrap_or_default();
                    match id {
                        "lblStatus" | "status" => Some("status".to_string()),
                        "lblPercent" | "percent" => Some("progress_text".to_string()),
                        _ => None,
                    }
                });
            let font_size = element
                .attribute("font-size")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(14);
            if font_size >= 18
                && let Some(text) = text
            {
                Some(UiNode::Heading {
                    text,
                    size: if font_size >= 22 {
                        TextSize::Xl
                    } else {
                        TextSize::Lg
                    },
                    visible_when: None,
                })
            } else {
                Some(UiNode::Text {
                    text,
                    bind,
                    muted: font_size <= 12,
                    tone: TextTone::Default,
                    size: if font_size <= 12 {
                        TextSize::Sm
                    } else {
                        TextSize::Md
                    },
                    visible_when: None,
                })
            }
        }
        "Button" => {
            let action = element.attribute("action").unwrap_or("next").to_string();
            if matches!(action.as_str(), "minimize" | "close")
                && element.attribute("text").unwrap_or_default().is_empty()
            {
                // Window chrome buttons are handled natively by gpui-kit TitleBar.
                return None;
            }
            let label = element.attribute("text").unwrap_or(&action).to_string();
            let variant = match action.as_str() {
                "install" | "next" | "launch_app" => ButtonVariant::Primary,
                "uninstall" => ButtonVariant::Danger,
                "cancel" | "close" | "close_confirm" | "back" => ButtonVariant::Outline,
                _ => ButtonVariant::Secondary,
            };
            let requires = element
                .attribute("requires")
                .map(|raw| {
                    raw.split(',')
                        .map(|part| part.trim().to_string())
                        .filter(|part| !part.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            Some(UiNode::Button {
                id: element.attribute("id").map(str::to_string),
                label,
                variant,
                action,
                icon: None,
                icon_right: None,
                icon_right_badge_bg: None,
                icon_size: None,
                background_image: None,
                width: None,
                height: None,
                size: None,
                rounded: None,
                requires,
                visible_when: None,
            })
        }
        "Checkbox" => {
            let id = element.attribute("id").unwrap_or("checkbox").to_string();
            let label = element.attribute("text").unwrap_or(&id).to_string();
            let checked = element.attribute("checked").map(|value| value == "true");
            Some(UiNode::Checkbox {
                id,
                bind: None,
                label,
                checked,
                size: None,
            })
        }
        "TextInput" => {
            let id = element.attribute("id").unwrap_or("editDir").to_string();
            let bind = if id == "editDir" {
                Some("install_path".to_string())
            } else {
                None
            };
            Some(UiNode::Input {
                id,
                bind,
                label: None,
                placeholder: element.attribute("placeholder").map(str::to_string),
                default: element.attribute("value").map(str::to_string),
                required: element.attribute("required") == Some("true"),
                pattern: element.attribute("pattern").map(str::to_string),
                validation_message: element.attribute("hint").map(str::to_string),
                size: None,
                height: None,
                borderless: false,
            })
        }
        "ProgressBar" => Some(UiNode::Progress {
            id: element.attribute("id").map(str::to_string),
            bind: Some("progress".to_string()),
            show_percent: true,
            height: None,
        }),
        "Select" => {
            let id = element.attribute("id").unwrap_or("select").to_string();
            let bind = if element.attribute("kind") == Some("language") {
                Some("language".to_string())
            } else {
                None
            };
            let options = element
                .children()
                .filter(|child| child.has_tag_name("Option"))
                .map(|option| ChoiceOption {
                    value: option.attribute("value").unwrap_or_default().to_string(),
                    label: option
                        .attribute("text")
                        .or_else(|| option.attribute("value"))
                        .unwrap_or_default()
                        .to_string(),
                })
                .collect();
            Some(UiNode::Select {
                id,
                bind,
                label: None,
                default: element.attribute("value").map(str::to_string),
                options,
            })
        }
        "Radio" => {
            let id = element.attribute("group").unwrap_or("radio").to_string();
            let value = element.attribute("value").unwrap_or_default().to_string();
            let label = element.attribute("text").unwrap_or(&value).to_string();
            Some(UiNode::RadioGroup {
                id,
                bind: None,
                label: None,
                default: (element.attribute("checked") == Some("true")).then(|| value.clone()),
                options: vec![ChoiceOption { value, label }],
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_page_spec_parses_and_collects_locale_keys() {
        let raw = br#"{
          "width": 660,
          "height": 440,
          "title": "@app_title",
          "body": [
            { "type": "heading", "text": "@welcome_heading", "size": "xl" },
            { "type": "card", "children": [
              { "type": "input", "id": "editDir", "bind": "install_path", "label": "@dir_label", "placeholder": "@dir_placeholder" },
              { "type": "checkbox", "id": "chkAgreement", "bind": "agreement", "label": "@accept_terms" }
            ]},
            { "type": "button", "label": "@install_now", "variant": "primary", "action": "install", "requires": ["agreement"] }
          ]
        }"#;
        let spec = parse_page_spec(raw).expect("valid JSON page spec");
        assert_eq!(spec.resolved_width(), 660);
        assert_eq!(spec.resolved_height(), 440);
        assert_eq!(spec.body.len(), 3);
        let mut keys = HashSet::new();
        collect_locale_keys_from_spec(&spec, &mut keys);
        for expected in [
            "app_title",
            "welcome_heading",
            "dir_label",
            "dir_placeholder",
            "accept_terms",
            "install_now",
        ] {
            assert!(keys.contains(expected), "missing locale key {expected}");
        }
        assert!(
            parse_page_spec(br#"{"unknown_field": true}"#).is_err(),
            "unknown top-level fields must be rejected"
        );
    }

    #[test]
    fn ui_settings_selects_gpui_renderer_for_json_layouts_and_validates_theme() {
        let auto_cfg = serde_json::json!({});
        assert!(should_use_gpui_renderer(&auto_cfg, "layouts/welcome.json"));
        assert!(!should_use_gpui_renderer(&auto_cfg, "layouts/welcome.xml"));

        let gpui_cfg = serde_json::json!({
            "ui": { "renderer": "gpui", "theme": "dark", "accent": "#009789" }
        });
        assert!(should_use_gpui_renderer(&gpui_cfg, "layouts/welcome.xml"));
        let parsed = UiSettings::from_config(&gpui_cfg).expect("valid ui settings");
        assert_eq!(parsed.renderer, UiRenderer::Gpui);
        assert_eq!(parsed.theme, UiThemeMode::Dark);
        assert_eq!(parsed.accent, Some(0x009789));

        let bad_renderer = serde_json::json!({ "ui": { "renderer": "metal" } });
        assert!(UiSettings::from_config(&bad_renderer).is_err());

        let bad_accent = serde_json::json!({ "ui": { "accent": "not-a-color" } });
        assert!(UiSettings::from_config(&bad_accent).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn json_page_spec_seeds_interaction_defaults_from_config() {
        let spec = parse_page_spec(
            br#"{
              "body": [
                { "type": "input", "id": "install_dir", "bind": "install_path" },
                { "type": "checkbox", "id": "desktop", "bind": "desktop_shortcut", "label": "Desktop" },
                { "type": "checkbox", "id": "agreement", "bind": "agreement", "label": "Agreement", "checked": true },
                { "type": "radio_group", "id": "mode", "options": [
                  { "value": "quick", "label": "Quick" },
                  { "value": "custom", "label": "Custom" }
                ]}
              ]
            }"#,
        )
        .expect("parse page spec");
        let config = serde_json::json!({
            "install": { "default_path": "C:\\Program Files\\Demo" },
            "shortcuts": { "desktop_default": true }
        });
        let mut interaction = InteractionState::default();
        seed_interaction_from_spec(&spec, &config, &mut interaction);
        assert_eq!(
            interaction
                .text_input_values
                .get("editDir")
                .map(String::as_str),
            Some("C:\\Program Files\\Demo")
        );
        assert_eq!(interaction.checkbox_states.get("chkDesktop"), Some(&true));
        assert_eq!(interaction.checkbox_states.get("chkAgreement"), Some(&true));
        assert_eq!(
            interaction.choices.get("mode").map(String::as_str),
            Some("quick")
        );
    }

    #[test]
    fn xml_layout_converts_into_gpui_page_spec() {
        let xml = r#"
        <Page width="700" height="420">
          <VBox>
            <Label text="@title" font-size="22" />
            <TextInput id="editDir" value="C:\Demo" />
            <Checkbox id="chkAgreement" text="@agree" checked="true" />
            <ProgressBar id="bar" />
            <Button id="btnInstall" text="@install" action="install" requires="chkAgreement" />
          </VBox>
        </Page>
        "#;
        let spec = xml_to_page_spec(xml).expect("convert xml to gpui page spec");
        assert_eq!(spec.resolved_width(), 700);
        assert_eq!(spec.resolved_height(), 420);
        assert_eq!(spec.body.len(), 1);
        let mut keys = HashSet::new();
        collect_locale_keys_from_spec(&spec, &mut keys);
        assert!(keys.contains("title"));
        assert!(keys.contains("agree"));
        assert!(keys.contains("install"));
    }

    #[test]
    fn frameless_page_spec_parses_stack_positioned_gradient_and_dynamic_images() {
        let raw = br##"{
          "width": 720,
          "height": 450,
          "expanded_height": 540,
          "expanded_panel": "advanced_panel",
          "chrome": "frameless",
          "corner_radius": 12,
          "background_image": "assets/hero.png",
          "background_bind": "hero_bg",
          "overlay_gradient": { "from": "#00000000", "to": "#0A0E17DD", "angle": 180.0 },
          "body": [
            {
              "type": "stack",
              "height": 220,
              "children": [
                { "type": "image", "bind": "banner", "src": "assets/banner.png", "fit": "cover" },
                {
                  "type": "positioned",
                  "top": 12,
                  "right": 12,
                  "child": { "type": "button", "label": "@close_btn", "variant": "ghost", "action": "close_confirm" }
                }
              ]
            },
            {
              "type": "column",
              "visible_when": "advanced_panel",
              "children": [
                { "type": "input", "id": "editDir", "bind": "install_path", "label": "@install_dir" },
                { "type": "text", "text": "@disk_low", "tone": "danger", "visible_when": "!disk_space_ok" }
              ]
            }
          ]
        }"##;
        let spec = parse_page_spec(raw).expect("parse frameless page spec");
        assert_eq!(spec.chrome, ChromeStyle::Frameless);
        assert_eq!(spec.corner_radius, Some(12));
        assert_eq!(spec.expanded_height, Some(540));
        assert_eq!(spec.expanded_panel.as_deref(), Some("advanced_panel"));
        assert_eq!(spec.background_bind.as_deref(), Some("hero_bg"));
        assert!(spec.overlay_gradient.is_some());

        assert_eq!(parse_rgba_hex_color("#112233").unwrap(), 0x112233FF);
        assert_eq!(parse_rgba_hex_color("#0A0E17DD").unwrap(), 0x0A0E17DD);
        assert!(parse_rgba_hex_color("#12345").is_err());

        let mut keys = HashSet::new();
        collect_locale_keys_from_spec(&spec, &mut keys);
        assert!(keys.contains("close_btn"));
        assert!(keys.contains("install_dir"));
        assert!(keys.contains("disk_low"));

        #[cfg(windows)]
        {
            let config = serde_json::json!({
                "install": { "default_path": "C:\\Program Files\\Demo" }
            });
            let mut interaction = InteractionState::default();
            seed_interaction_from_spec(&spec, &config, &mut interaction);
            assert_eq!(
                interaction
                    .text_input_values
                    .get("editDir")
                    .map(String::as_str),
                Some("C:\\Program Files\\Demo")
            );
        }
    }

    #[test]
    fn layout_sizing_and_surface_fields_parse_cleanly() {
        let raw = br##"{
          "width": 574,
          "height": 358,
          "expanded_height": 518,
          "expanded_panel": "custom_options",
          "chrome": "frameless",
          "background_color": "#181B22",
          "padding": 0,
          "gap": 0,
          "body": [
            { "type": "spacer", "height": 24 },
            {
              "type": "row",
              "padding_x": 40,
              "padding_y": 12,
              "fit": true,
              "background": "#1B2731",
              "children": [
                { "type": "button", "label": "@install", "variant": "primary", "action": "install", "width": 240, "height": 40, "size": "md", "rounded": 8 },
                { "type": "checkbox", "id": "chkAgree", "label": "@agree", "size": "xs" },
                { "type": "link", "label": "@tos", "action": "open_url:terms", "size": "xs" }
              ]
            },
            { "type": "progress", "id": "p", "show_percent": false, "height": 6 },
            { "type": "spacer" }
          ]
        }"##;
        let spec = parse_page_spec(raw).expect("parse sized layout spec");
        assert_eq!(spec.background_color.as_deref(), Some("#181B22"));
        assert_eq!(spec.body.len(), 4);
        assert!(matches!(
            spec.body[0],
            UiNode::Spacer {
                width: None,
                height: Some(24)
            }
        ));
        assert!(matches!(
            spec.body[3],
            UiNode::Spacer {
                width: None,
                height: None
            }
        ));
    }

    #[test]
    fn button_icons_input_sizing_and_dialog_style_parse_cleanly() {
        let cfg = serde_json::json!({
            "ui": {
                "renderer": "gpui",
                "theme": "dark",
                "accent": "#00C4B2",
                "dialog": {
                    "width": 400,
                    "background": "#2A3844",
                    "border_color": "#474B59",
                    "corner_radius": 16,
                    "accept_image": "assets/btn_dialog_primary.png",
                    "dismiss_image": "assets/btn_dialog.png",
                    "button_radius": 12
                }
            }
        });
        let settings = UiSettings::from_config(&cfg).expect("parse ui.dialog settings");
        assert_eq!(settings.dialog.width, Some(400));
        assert_eq!(settings.dialog.background, Some(0x2A3844FF));
        assert_eq!(settings.dialog.border_color, Some(0x474B59FF));
        assert_eq!(settings.dialog.corner_radius, Some(16));
        assert_eq!(
            settings.dialog.accept_image.as_deref(),
            Some("assets/btn_dialog_primary.png")
        );
        assert_eq!(
            settings.dialog.dismiss_image.as_deref(),
            Some("assets/btn_dialog.png")
        );
        assert_eq!(settings.dialog.button_radius, Some(12));

        let raw = br##"{
          "body": [
            { "type": "button", "id": "btnMin", "variant": "ghost", "icon": "minimize", "icon_size": 12, "action": "minimize" },
            { "type": "button", "id": "btnToggle", "label": "@custom", "variant": "ghost", "icon_right": "chevron_down", "action": "toggle:custom_options" },
            { "type": "button", "id": "btnImg", "label": "@ok", "background_image": "assets/btn_primary.png", "width": 240, "height": 40, "action": "install" },
            { "type": "input", "id": "editDir", "bind": "install_path", "size": "xs", "height": 34 },
            { "type": "link", "label": "@tos", "action": "open_url:terms", "size": "xs", "underline": false }
          ]
        }"##;
        let spec = parse_page_spec(raw).expect("parse extended button/input/link spec");
        assert_eq!(spec.body.len(), 5);
        assert!(matches!(
            &spec.body[0],
            UiNode::Button { label, icon, icon_size, .. }
                if label.is_empty() && icon.as_deref() == Some("minimize") && *icon_size == Some(12)
        ));
        assert!(matches!(
            &spec.body[3],
            UiNode::Input { size, height, .. }
                if *size == Some(TextSize::Xs) && *height == Some(34)
        ));
        assert!(matches!(
            &spec.body[4],
            UiNode::Link { underline, .. } if *underline == Some(false)
        ));
    }
}
