//! XML page layout engine: absolute and flow (`VBox`/`HBox`/`Content`) layout,
//! DPI scaling, control hit/focus/hover regions, form validation, select/toggle
//! rendering, scroll viewports, and value/translation resolution.

use crate::render::{
    ImageLayer, ImageStyle, LayerRect, TextAlignment, TextHit, TextLayer, TextRun,
    measure_layout_text_width, parse_color, parse_image_style, parse_text_runs, push_border_layer,
    push_focus_ring, push_layer, push_node_border, push_solid_layer, push_styled_layer,
    render_progress_bar, text_layer_hits, visible_text, wrapped_line_count,
};
use crate::text_edit::{caret_layer, caret_rect, selection_layers};
use crate::{
    ActionRegion, ControlKind, DEFAULT_DIALOG_LAYOUT, DIALOG_SCRIM, DialogUi, DpiContext,
    FocusRegion, HoverRegion, InteractionState, LiveRegion, LiveRegionKind, MenuUi, RuntimeMode,
    RuntimeUi, ScrollView, WindowAction, contrast, product_name,
};
use anyhow::{Context, Result};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::core::HSTRING;

#[derive(Default)]
pub(crate) struct LayoutOutput {
    pub(crate) layers: Vec<ImageLayer>,
    pub(crate) texts: Vec<TextLayer>,
    /// Runs that respond to a click, resolved while text is laid out because
    /// only there is the exact glyph position known.
    pub(crate) text_hits: Vec<TextHit>,
    /// Editable text fields, so a click can put the caret in the one under it.
    pub(crate) text_inputs: Vec<TextInputRegion>,
    pub(crate) overlay_layers: Vec<ImageLayer>,
    pub(crate) overlay_texts: Vec<TextLayer>,
    pub(crate) actions: Vec<ActionRegion>,
    pub(crate) hover_regions: Vec<HoverRegion>,
    /// Controls the keyboard can reach, in the order they are laid out.
    pub(crate) focus_regions: Vec<FocusRegion>,
    /// What the page shows about a task that is running, in the order it is laid
    /// out. These are not controls: a client cannot reach them with the
    /// keyboard, and they are exactly what a user who cannot see the page has to
    /// be told, so they are described and they are announced when they change.
    pub(crate) live_regions: Vec<LiveRegion>,
    /// Containers this render found scrollable, with the view each one shows.
    pub(crate) scroll_views: Vec<ScrollView>,
    /// Menu a `Select` drew open while this layout was rendered.
    pub(crate) menu: Option<MenuUi>,
}

/// An editable text field placed on the page.
#[derive(Clone)]
pub(crate) struct TextInputRegion {
    pub(crate) id: String,
    pub(crate) text: String,
    pub(crate) color: COLORREF,
    pub(crate) font_size: i32,
    pub(crate) bold: bool,
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
    /// Part of the field a scrollable container leaves in view. The field keeps
    /// the rectangle it was laid out with, because its caret and its selection
    /// are measured against that; the visible part is what a click has to land
    /// inside, so a field scrolled out of sight is not editable where it is
    /// hidden.
    pub(crate) clip: Option<LayerRect>,
}

pub(crate) struct LayoutContext<'a> {
    pub(crate) dpi: DpiContext,
    pub(crate) files: &'a HashMap<String, Vec<u8>>,
    pub(crate) config: &'a serde_json::Value,
    pub(crate) locale: &'a str,
    pub(crate) translations: &'a HashMap<String, String>,
    pub(crate) interaction: &'a InteractionState,
    /// What each text field on the page accepts, read once for this render.
    pub(crate) fields: HashMap<String, FieldState>,
    /// `Select` whose menu this render draws open, if any.
    pub(crate) open_select: Option<&'a str>,
    /// What the machine asks for while the user has high contrast on, read
    /// before the page was laid out. `None` paints the page as it was written.
    pub(crate) contrast: Option<contrast::Palette>,
}

impl LayoutContext<'_> {
    /// The colour to paint `role` with.
    ///
    /// What the layout declares, unless the user has high contrast on, where the
    /// scheme names the colour instead. The declared colour is borrowed as it
    /// was written while no scheme is asked for, so a page that says nothing
    /// about the setting is rendered exactly as it always was.
    pub(crate) fn colour<'declared>(
        &self,
        role: contrast::Role,
        declared: &'declared str,
    ) -> Cow<'declared, str> {
        match &self.contrast {
            Some(palette) => Cow::Owned(palette.colour(role)),
            None => Cow::Borrowed(declared),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FlowItem {
    pub(crate) fixed_width: Option<i32>,
    pub(crate) flex_grow: f32,
    pub(crate) flex_shrink: f32,
    pub(crate) min_width: i32,
    /// Main-axis size a flexible item starts from before `flex-grow` is shared
    /// out. Zero for items that do not declare `flex-basis`.
    pub(crate) flex_basis: i32,
}

impl FlowItem {
    /// The room an item asks for on its own, before free space is shared out.
    fn basis_size(&self) -> i32 {
        self.fixed_width.unwrap_or(self.flex_basis).max(0)
    }
}

/// Direction a flow container stacks its children in. `FlowItem` fields keep
/// their historical names; width there means the main axis of the container.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FlowAxis {
    Horizontal,
    Vertical,
}

impl FlowAxis {
    pub(crate) fn main(self, rect: LayerRect) -> i32 {
        match self {
            FlowAxis::Horizontal => rect.width,
            FlowAxis::Vertical => rect.height,
        }
    }

    fn cross(self, rect: LayerRect) -> i32 {
        match self {
            FlowAxis::Horizontal => rect.height,
            FlowAxis::Vertical => rect.width,
        }
    }

    /// Offsets `rect` by a distance along the container's main axis.
    fn shift(self, rect: LayerRect, distance: i32) -> LayerRect {
        match self {
            FlowAxis::Horizontal => LayerRect {
                left: rect.left + distance,
                ..rect
            },
            FlowAxis::Vertical => LayerRect {
                top: rect.top + distance,
                ..rect
            },
        }
    }

    /// Offsets `rect` by a distance along the container's cross axis.
    fn shift_cross(self, rect: LayerRect, distance: i32) -> LayerRect {
        match self {
            FlowAxis::Horizontal => LayerRect {
                top: rect.top + distance,
                ..rect
            },
            FlowAxis::Vertical => LayerRect {
                left: rect.left + distance,
                ..rect
            },
        }
    }

    /// Builds a child rect from its main and cross extents.
    fn place(self, rect: LayerRect, main: i32, cross: i32) -> LayerRect {
        match self {
            FlowAxis::Horizontal => LayerRect {
                width: main,
                height: cross,
                ..rect
            },
            FlowAxis::Vertical => LayerRect {
                width: cross,
                height: main,
                ..rect
            },
        }
    }

    /// The axis that measures a cross-axis extent. An HBox stretches height, so
    /// its cross sizes measure vertically, and the other way round for a VBox.
    fn cross_measure(self) -> FlowAxis {
        match self {
            FlowAxis::Horizontal => FlowAxis::Vertical,
            FlowAxis::Vertical => FlowAxis::Horizontal,
        }
    }
}

/// Padding and margin, in device pixels.
#[derive(Default, Clone, Copy)]
pub(crate) struct Insets {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

impl Insets {
    fn horizontal(self) -> i32 {
        self.left + self.right
    }

    fn vertical(self) -> i32 {
        self.top + self.bottom
    }

    fn along(self, axis: FlowAxis) -> i32 {
        match axis {
            FlowAxis::Horizontal => self.horizontal(),
            FlowAxis::Vertical => self.vertical(),
        }
    }
}

/// Lays one page of the wizard out into the layers the window paints.
///
/// Everything the page is measured against is handed in rather than read here:
/// the display it is measured for, the language it is read in, and the colours
/// the machine asks for. A render is therefore the same wherever it runs, which
/// is what lets a case state a scheme of its own.
pub(crate) fn load_layout(
    files: &HashMap<String, Vec<u8>>,
    dpi: DpiContext,
    locale: &str,
    open_select: Option<&str>,
    interaction: &InteractionState,
    mode: RuntimeMode,
    contrast: Option<contrast::Palette>,
) -> Result<RuntimeUi> {
    let config: serde_json::Value = serde_json::from_slice(
        files
            .get("installer_config.json")
            .context("installer_config.json missing from native bundle")?,
    )?;
    let layout_path = runtime_layout_path_at(&config, mode, interaction.page_index)?;
    let xml = std::str::from_utf8(
        files
            .get(layout_path)
            .with_context(|| format!("layout missing from native bundle: {layout_path}"))?,
    )?;
    let document = roxmltree::Document::parse(xml)?;
    let page = document
        .descendants()
        .find(|node| node.has_tag_name("Page"))
        .context("layout has no Page element")?;
    let width = scale_value(int_attribute(page, "width").unwrap_or(720), dpi.scale);
    let height = scale_value(int_attribute(page, "height").unwrap_or(450), dpi.scale);
    let corner_radius = scale_value(int_attribute(page, "border-radius").unwrap_or(0), dpi.scale);
    let mut output = LayoutOutput::default();
    let locales_dir = config["resources"]["locales_dir"]
        .as_str()
        .unwrap_or("locales");
    let locale_path = format!("{locales_dir}/{locale}.json");
    let translations: HashMap<String, String> = serde_json::from_slice(
        files
            .get(&locale_path)
            .with_context(|| format!("locale missing from native bundle: {locale_path}"))?,
    )?;
    let context = LayoutContext {
        dpi,
        files,
        config: &config,
        locale,
        translations: &translations,
        interaction,
        fields: collect_field_states(page, interaction, &config),
        open_select,
        contrast,
    };
    let active_panel = interaction
        .panel_visibility
        .iter()
        .find(|(_, visible)| **visible)
        .and_then(|(id, _)| {
            document
                .descendants()
                .find(|node| node.is_element() && node.attribute("id") == Some(id.as_str()))
        })
        .map(|node| {
            let (left, top) = absolute_position(node, dpi);
            (
                node.range().start,
                LayerRect {
                    left,
                    top,
                    width: scale_value(int_attribute(node, "width").unwrap_or(0), dpi.scale),
                    height: scale_value(int_attribute(node, "height").unwrap_or(0), dpi.scale),
                },
            )
        });

    render_layout_content(
        page,
        width,
        height,
        corner_radius,
        active_panel,
        &context,
        &mut output,
    )?;
    // The ring says which control the keyboard is on. A dialog owns the keyboard
    // while it is open, so it covers the page without a ring behind it.
    if interaction.dialog.is_none() {
        push_focus_ring(&mut output, page, &context)?;
    }
    // The caret and the selection follow the focused field, so they are built
    // here where the font measurement helpers are available.
    let focused_field = interaction
        .focused_text_input
        .as_deref()
        .and_then(|focused| output.text_inputs.iter().find(|field| field.id == focused));
    let caret = focused_field.map(|field| caret_layer(field, interaction.caret_index));
    let caret_rect = focused_field.map(|field| caret_rect(field, interaction.caret_index));
    let selection = match (focused_field, interaction.selection_range()) {
        (Some(field), Some((start, end))) => selection_layers(field, start, end),
        _ => Vec::new(),
    };
    let dialog = render_dialog_overlay(
        files,
        &config,
        dpi,
        &translations,
        interaction,
        width,
        height,
        contrast,
        &mut output,
    )?;
    Ok(RuntimeUi {
        width,
        height,
        corner_radius,
        caption_height: scale_value(64, dpi.scale),
        layers: output.layers,
        texts: output.texts,
        overlay_layers: output.overlay_layers,
        overlay_texts: output.overlay_texts,
        actions: output.actions,
        text_hits: output.text_hits,
        hover_regions: output.hover_regions,
        focus_regions: output.focus_regions,
        live_regions: output.live_regions,
        scroll_views: output.scroll_views,
        text_inputs: output.text_inputs,
        caret,
        caret_rect,
        selection,
        caret_drawn: interaction.caret_visible,
        menu: output.menu,
        close_confirm_message: translations
            .get("close_confirm_message")
            .cloned()
            .unwrap_or_else(|| "Exit the installer?".to_string()),
        dialog_accept_label: translations
            .get("ok")
            .cloned()
            .unwrap_or_else(|| "OK".to_string()),
        dialog_dismiss_label: translations
            .get("cancel")
            .cloned()
            .unwrap_or_else(|| "Cancel".to_string()),
        dialog_yes_label: translations
            .get("yes")
            .cloned()
            .unwrap_or_else(|| "Yes".to_string()),
        dialog_no_label: translations
            .get("no")
            .cloned()
            .unwrap_or_else(|| "No".to_string()),
        dialog,
        product_name: product_name(files),
    })
}

/// Paints one layout into `output`.
///
/// The page fill sits under its background image, so a layout can paint a base
/// colour and still lay artwork over it. Both a wizard page and a dialog use
/// this, which is what keeps a dialog looking like the page it covers.
// The parameter list mirrors the layout being rendered rather than a struct
// that would be rebuilt at every call site.
#[allow(clippy::too_many_arguments)]
fn render_layout_content(
    page: roxmltree::Node<'_, '_>,
    width: i32,
    height: i32,
    corner_radius: i32,
    active_panel: Option<(usize, LayerRect)>,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) -> Result<()> {
    let files = context.files;
    let dpi = context.dpi;
    if let Some(background) = page.attribute("background") {
        let background = context.colour(contrast::Role::Surface, background);
        push_solid_layer(
            &mut output.layers,
            LayerRect {
                left: 0,
                top: 0,
                width,
                height,
            },
            &background,
            corner_radius,
        )?;
    }
    if let Some(path) = page.attribute("background-image") {
        // The artwork keeps the colours it was drawn with: a picture is not a
        // colour the scheme has a name for, so what a page lays over its fill
        // stays as the project painted it.
        push_layer(
            files,
            &mut output.layers,
            path,
            LayerRect {
                left: 0,
                top: 0,
                width,
                height,
            },
            dpi.use_2x,
            255,
        )?;
    }
    push_node_border(
        page,
        LayerRect {
            left: 0,
            top: 0,
            width,
            height,
        },
        context,
        &mut output.layers,
    )?;
    for node in page.descendants().filter(|node| node.is_element()) {
        if is_hidden(node, context.interaction) || is_inside_render_container(node) {
            continue;
        }
        let (left, top) = absolute_position(node, dpi);
        let layer_width = size_attribute(node, "width", width, context).unwrap_or(0);
        let layer_height = size_attribute(node, "height", height, context).unwrap_or(0);
        let own_left = scale_value(int_attribute(node, "left").unwrap_or(0), dpi.scale);
        let own_top = scale_value(int_attribute(node, "top").unwrap_or(0), dpi.scale);
        let rect = LayerRect {
            left: anchored_left(node, left - own_left, layer_width, width, context),
            top: anchored_top(node, top - own_top, layer_height, height, context),
            width: layer_width,
            height: layer_height,
        };
        if active_panel.is_some_and(|(panel_order, panel_rect)| {
            node.range().start < panel_order && rects_intersect(rect, panel_rect)
        }) {
            continue;
        }
        // Buttons, selects, and any element that declares an `action` respond to
        // clicks, so a project can make an icon or a label clickable that way.
        if (node.has_tag_name("Button")
            || node.has_tag_name("Select")
            || node.attribute("action").is_some())
            && layer_width > 0
            && layer_height > 0
        {
            push_action(
                node,
                rect,
                &mut output.actions,
                &mut output.focus_regions,
                context,
            );
            push_hover_region(node, rect, context, &mut output.hover_regions);
        }
        if node.has_tag_name("ProgressBar") && layer_width > 0 && layer_height > 0 {
            render_progress_bar(node, rect, context, output)?;
            continue;
        }
        // Containers own their subtree. `is_inside_render_container` already
        // skipped their children, so drawing here cannot double-place them.
        if let Some(axis) = flow_axis(node).filter(|_| layer_width > 0 && layer_height > 0) {
            render_flow(node, rect, axis, context, output)?;
            continue;
        }
        let has_layer = layer_width > 0 && layer_height > 0;
        // A checkbox draws its state image, its click region, and text placed
        // beside that image, so it is not part of the plain text pass.
        if has_layer && !node.has_tag_name("Checkbox") && !node.has_tag_name("RadioButton") {
            push_node_text(node, rect, context, output);
            push_text_input(node, rect, context, output);
        }
        if node.has_tag_name("Select") && has_layer {
            render_select(node, rect, context, output)?;
        }
        match node.tag_name().name() {
            "Image" | "Icon" if has_layer => {
                if let Some(source) = node.attribute("src") {
                    push_styled_layer(
                        files,
                        &mut output.layers,
                        ImageStyle::plain(source),
                        rect,
                        dpi,
                    )?;
                }
            }
            "Button" if has_layer => {
                if let Some(style) =
                    button_image(node, context.interaction, &context.fields).map(parse_image_style)
                {
                    push_styled_layer(files, &mut output.layers, style, rect, dpi)?;
                }
                if node.attribute("normal-image").is_none() {
                    push_node_border(node, rect, context, &mut output.layers)?;
                }
            }
            "Checkbox" | "RadioButton" if has_layer => {
                render_toggle(node, rect, context, output)?;
            }
            "Box" | "Divider" if has_layer => {
                render_box_contents(node, rect, context, output)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Draws the open dialog over the page and reports the controls it added.
///
/// The dialog is a project layout like any page, which is what lets a product
/// skin its own questions instead of showing a system message box. It is centred
/// in the page, and its controls are kept apart from the page's own so a click
/// while it is open cannot reach a button it is covering.
///
/// Returns `None` when no dialog is open, or when the project declares no dialog
/// layout, in which case the page is drawn on its own.
#[allow(clippy::too_many_arguments)]
fn render_dialog_overlay(
    files: &HashMap<String, Vec<u8>>,
    config: &serde_json::Value,
    dpi: DpiContext,
    translations: &HashMap<String, String>,
    interaction: &InteractionState,
    page_width: i32,
    page_height: i32,
    contrast: Option<contrast::Palette>,
    output: &mut LayoutOutput,
) -> Result<Option<DialogUi>> {
    if interaction.dialog.is_none() {
        return Ok(None);
    }
    let path = config["ui"]["dialog_layout"]
        .as_str()
        .unwrap_or(DEFAULT_DIALOG_LAYOUT);
    let Some(bytes) = files.get(path) else {
        // A project that declares no dialog layout keeps working: a close
        // question then closes without asking, as it did before the wizard
        // asked at all.
        return Ok(None);
    };
    let xml = std::str::from_utf8(bytes)?;
    let document = roxmltree::Document::parse(xml)
        .with_context(|| format!("invalid dialog layout: {path}"))?;
    let page = document
        .descendants()
        .find(|node| node.has_tag_name("Page"))
        .with_context(|| format!("dialog layout has no Page element: {path}"))?;
    let dialog_width = scale_value(int_attribute(page, "width").unwrap_or(400), dpi.scale);
    let declared_height = scale_value(int_attribute(page, "height").unwrap_or(230), dpi.scale);
    let corner_radius = scale_value(
        int_attribute(page, "border-radius").unwrap_or(16),
        dpi.scale,
    );

    let context = LayoutContext {
        dpi,
        files,
        config,
        locale: "",
        translations,
        interaction,
        fields: HashMap::new(),
        open_select: None,
        contrast,
    };
    // The declared height is a minimum: the question comes from the product's
    // own translations, so a longer sentence needs a taller card rather than a
    // row of buttons pushed out through the bottom of one.
    let dialog_height = dialog_intrinsic_height(page, declared_height, &context);
    // The dialog is laid out at the origin and then moved to the middle of the
    // page, so its own layout can use the ordinary coordinate system.
    let mut dialog_output = LayoutOutput::default();
    render_layout_content(
        page,
        dialog_width,
        dialog_height,
        corner_radius,
        None,
        &context,
        &mut dialog_output,
    )?;
    translate_layout(
        &mut dialog_output,
        ((page_width - dialog_width) / 2).max(0),
        ((page_height - dialog_height) / 2).max(0),
    );

    // A scrim separates the question from the page behind it, so the page does
    // not look live while the wizard waits for an answer.
    push_solid_layer(
        &mut output.overlay_layers,
        LayerRect {
            left: 0,
            top: 0,
            width: page_width,
            height: page_height,
        },
        DIALOG_SCRIM,
        0,
    )?;
    output.overlay_layers.append(&mut dialog_output.layers);
    output.overlay_texts.append(&mut dialog_output.texts);
    output
        .overlay_layers
        .append(&mut dialog_output.overlay_layers);
    output
        .overlay_texts
        .append(&mut dialog_output.overlay_texts);

    Ok(Some(DialogUi {
        actions: dialog_output.actions,
        text_hits: dialog_output.text_hits,
        hover_regions: dialog_output.hover_regions,
    }))
}

/// Moves every region of a layout by `(left, top)`.
///
/// A dialog is authored on its own and then placed in the middle of the page, so
/// its art and its hit regions have to move together or the two disagree.
fn translate_layout(output: &mut LayoutOutput, left: i32, top: i32) {
    for layer in output
        .layers
        .iter_mut()
        .chain(output.overlay_layers.iter_mut())
    {
        layer.left += left;
        layer.top += top;
    }
    for text in output
        .texts
        .iter_mut()
        .chain(output.overlay_texts.iter_mut())
    {
        text.left += left;
        text.top += top;
    }
    for region in output.actions.iter_mut() {
        region.left += left;
        region.right += left;
        region.top += top;
        region.bottom += top;
    }
    for hit in output.text_hits.iter_mut() {
        hit.left += left;
        hit.right += left;
        hit.top += top;
        hit.bottom += top;
    }
    for region in output.hover_regions.iter_mut() {
        region.left += left;
        region.right += left;
        region.top += top;
        region.bottom += top;
    }
}

/// The layout of the page at `index`, falling back to the first page so an
/// out-of-range index can never blank the window.
pub(crate) fn runtime_layout_path_at(
    config: &serde_json::Value,
    mode: RuntimeMode,
    index: usize,
) -> Result<&str> {
    let (pages, field) = match mode {
        RuntimeMode::Installer => (&config["wizard"]["pages"], "wizard.pages[0].layout"),
        RuntimeMode::Uninstaller => (
            &config["wizard"]["uninstall_pages"],
            "wizard.uninstall_pages[0].layout",
        ),
    };
    pages[index]["layout"]
        .as_str()
        .or_else(|| pages[0]["layout"].as_str())
        .with_context(|| format!("{field} is missing"))
}

fn is_hidden(node: roxmltree::Node<'_, '_>, interaction: &InteractionState) -> bool {
    if !node_is_visible(node, interaction) {
        return true;
    }
    let mut ancestor = node.parent();
    while let Some(current) = ancestor {
        if !node_is_visible(current, interaction) {
            return true;
        }
        ancestor = current.parent();
    }
    false
}

fn absolute_position(node: roxmltree::Node<'_, '_>, dpi: DpiContext) -> (i32, i32) {
    let mut left = int_attribute(node, "left").unwrap_or(0);
    let mut top = int_attribute(node, "top").unwrap_or(0);
    let mut ancestor = node.parent();
    while let Some(current) = ancestor {
        if current.has_tag_name("Page") {
            break;
        }
        if current.attribute("position") == Some("absolute") {
            left += int_attribute(current, "left").unwrap_or(0);
            top += int_attribute(current, "top").unwrap_or(0);
        }
        ancestor = current.parent();
    }
    (scale_value(left, dpi.scale), scale_value(top, dpi.scale))
}

fn rects_intersect(left: LayerRect, right: LayerRect) -> bool {
    left.left < right.left + right.width
        && left.left + left.width > right.left
        && left.top < right.top + right.height
        && left.top + left.height > right.top
}

fn node_is_visible(node: roxmltree::Node<'_, '_>, interaction: &InteractionState) -> bool {
    if let Some((panel, visible)) = node.attribute("action").and_then(parse_panel_action) {
        let expanded = interaction
            .panel_visibility
            .get(panel)
            .copied()
            .unwrap_or(false);
        return if visible { !expanded } else { expanded };
    }
    if let Some(visible) = node
        .attribute("id")
        .and_then(|id| interaction.panel_visibility.get(id))
    {
        return *visible;
    }
    // A dialog layout serves both a notice and a question, so a control says
    // which kind of dialog it belongs to instead of hard-coding `visible`.
    if let Some(role) = node.attribute("visible-with") {
        return interaction
            .dialog
            .as_ref()
            .is_some_and(|dialog| match role {
                "dismiss" => dialog.offers_dismiss(),
                _ => true,
            });
    }
    node.attribute("visible") != Some("false")
}

/// Positions a node along the horizontal axis.
///
/// `left` measures from the near edge, `right` from the far one, and `inset`
/// is the shorthand that sets all four edges. Either edge can also be given on
/// its own, as `inset-left` or `inset-right`, which measures the same way as
/// the edge attribute it names. A near edge wins when both are declared,
/// because a declared width already fixes the extent.
pub(crate) fn anchored_left(
    node: roxmltree::Node<'_, '_>,
    base: i32,
    size: i32,
    parent_width: i32,
    context: &LayoutContext<'_>,
) -> i32 {
    if let Some(left) = int_attribute(node, "left") {
        return base + scale_value(left, context.dpi.scale);
    }
    let inset = insets_for_node(node, "inset", context);
    if let Some(left) = int_attribute(node, "inset-left") {
        return base + scale_value(left, context.dpi.scale);
    }
    if let Some(right) = int_attribute(node, "right") {
        return base + parent_width - scale_value(right, context.dpi.scale) - size;
    }
    if let Some(right) = int_attribute(node, "inset-right") {
        return base + parent_width - scale_value(right, context.dpi.scale) - size;
    }
    if node.attribute("inset").is_some() {
        return base + inset.left;
    }
    base
}

/// Vertical counterpart of [`anchored_left`].
pub(crate) fn anchored_top(
    node: roxmltree::Node<'_, '_>,
    base: i32,
    size: i32,
    parent_height: i32,
    context: &LayoutContext<'_>,
) -> i32 {
    if let Some(top) = int_attribute(node, "top") {
        return base + scale_value(top, context.dpi.scale);
    }
    let inset = insets_for_node(node, "inset", context);
    if let Some(top) = int_attribute(node, "inset-top") {
        return base + scale_value(top, context.dpi.scale);
    }
    if let Some(bottom) = int_attribute(node, "bottom") {
        return base + parent_height - scale_value(bottom, context.dpi.scale) - size;
    }
    if let Some(bottom) = int_attribute(node, "inset-bottom") {
        return base + parent_height - scale_value(bottom, context.dpi.scale) - size;
    }
    if node.attribute("inset").is_some() {
        return base + inset.top;
    }
    base
}

/// Resolves `[label](target)` markup to a URL the shell can open.
///
/// A target that is already a URL or an absolute path is used as is. A bare
/// name such as `agreement` is looked up in the project's `links` table, which
/// keeps the localizable text free of raw URLs. The historical `agreement` and
/// `policy` names map onto the reference project's keys.
pub(crate) fn resolve_link_target(target: &str, context: &LayoutContext<'_>) -> Option<String> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") || trimmed.starts_with("mailto:") {
        return Some(trimmed.to_string());
    }
    config_link(trimmed, context.config).or_else(|| {
        let fallback = match trimmed {
            "agreement" => "terms_of_service",
            "policy" => "privacy_policy",
            _ => return None,
        };
        config_link(fallback, context.config)
    })
}

fn config_link(key: &str, config: &serde_json::Value) -> Option<String> {
    config["links"]
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

/// The TextInput a `pick_directory` control edits.
///
/// A control may name its target, otherwise the layout's first writable
/// TextInput is used, because a page normally has exactly one path field.
pub(crate) fn pick_directory_target(
    node: roxmltree::Node<'_, '_>,
    interaction: &InteractionState,
) -> Option<String> {
    if let Some(id) = node.attribute("target") {
        return Some(id.to_string());
    }
    let document = node.document();
    document
        .descendants()
        .filter(|candidate| candidate.has_tag_name("TextInput"))
        .find(|candidate| candidate.attribute("readonly") != Some("true"))
        .or_else(|| {
            document
                .descendants()
                .find(|candidate| candidate.has_tag_name("TextInput"))
        })
        .and_then(|candidate| candidate.attribute("id").map(str::to_string))
        .or_else(|| interaction.text_input_values.keys().next().cloned())
}

fn parse_panel_action(action: &str) -> Option<(&str, bool)> {
    let value = action.strip_prefix("toggle_panel:")?;
    let (id, mode) = value.rsplit_once(':')?;
    match mode {
        "show" => Some((id, true)),
        "hide" => Some((id, false)),
        _ => None,
    }
}

/// Whether a container positions its own children. The page-level pass walks a
/// flat node list, so anything below such a container must be skipped there.
fn renders_own_children(node: roxmltree::Node<'_, '_>) -> bool {
    node.has_tag_name("HBox")
        || node.has_tag_name("VBox")
        || node.has_tag_name("Content")
        || node.has_tag_name("Box")
}

fn is_inside_render_container(node: roxmltree::Node<'_, '_>) -> bool {
    let mut ancestor = node.parent();
    while let Some(current) = ancestor {
        if renders_own_children(current) {
            return true;
        }
        ancestor = current.parent();
    }
    false
}

pub(crate) fn push_action(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    actions: &mut Vec<ActionRegion>,
    focus_regions: &mut Vec<FocusRegion>,
    context: &LayoutContext<'_>,
) {
    let interaction = context.interaction;
    // A button the page is holding back is still drawn on the page, so it is
    // recorded with the controls around it and marked as one that cannot be used
    // yet: a user who cannot see the page has to be able to hear that the button
    // is there and that it is waiting for something. What it would do is not
    // recorded, because a page that takes a click the button will not answer is
    // a page that lies about itself, and the keyboard has no business landing on
    // it either.
    let enabled =
        !node.has_tag_name("Button") || button_enabled(node, interaction, &context.fields);
    let action = if node.has_tag_name("Checkbox") {
        node.attribute("id").map(|id| WindowAction::ToggleCheckbox {
            id: id.to_string(),
            checked: checkbox_checked(node, interaction),
        })
    } else if node.has_tag_name("RadioButton") {
        // A radio answers for its group: `group` names the choice, and
        // `value` is the row this button stands for.
        node.attribute("group")
            .zip(node.attribute("value"))
            .map(|(group, value)| WindowAction::ChooseOption {
                id: group.to_string(),
                value: value.to_string(),
            })
    } else if let Some((id, visible)) = node.attribute("action").and_then(parse_panel_action) {
        Some(WindowAction::SetPanelVisibility {
            id: id.to_string(),
            visible,
        })
    } else {
        match node.attribute("action") {
            Some("minimize") => Some(WindowAction::Minimize),
            Some("close") => Some(WindowAction::Close),
            Some("close_confirm") => Some(WindowAction::CloseConfirm),
            Some("cancel") => Some(WindowAction::Cancel),
            Some("pick_directory") => pick_directory_target(node, interaction)
                .map(|id| WindowAction::PickDirectory { id }),
            // `open_url:` takes either a `links` key or a URL written out in
            // full, so a layout can link somewhere the config does not name.
            Some(action) if action.starts_with("open_url:") => {
                let target = action.trim_start_matches("open_url:");
                resolve_link_target(target, context).map(WindowAction::OpenLink)
            }
            Some("switch_language") => Some(WindowAction::ToggleSelectMenu {
                id: select_id(node),
            }),
            // A project that declares more than one page walks them with
            // these, so a licence page or an options page needs no script.
            Some("next") => Some(WindowAction::NextPage),
            Some("back") => Some(WindowAction::PreviousPage),
            // Dialog buttons belong to a dialog layout, so they only ever appear
            // while that dialog is open.
            Some("dialog_ok") => Some(WindowAction::DialogOk),
            Some("dialog_cancel") => Some(WindowAction::DialogCancel),
            Some("install") => Some(WindowAction::Install),
            Some("uninstall") => Some(WindowAction::Uninstall),
            Some("launch_app") => Some(WindowAction::LaunchApp),
            // The finish page closes the wizard; `finish` is that same action
            // under the name the example layouts use.
            Some("finish") => Some(WindowAction::Close),
            // A select that declares no action is still a select: the options
            // it lists are a choice the page offers.
            None if node.has_tag_name("Select") => Some(WindowAction::ToggleSelectMenu {
                id: select_id(node),
            }),
            _ => None,
        }
    };
    if let Some(action) = action {
        let left = rect.left;
        let top = rect.top;
        let right = rect.left + rect.width;
        let bottom = rect.top + rect.height;
        // What carries an action is what the keyboard can land on, and it is
        // recorded here because this is where the layout knows both the control
        // and where it put it -- in the order the page itself is walked.
        if let Some(id) = node.attribute("id") {
            focus_regions.push(FocusRegion {
                id: id.to_string(),
                kind: control_kind(node, &action),
                name: control_name(node, context),
                action: Some(action.clone()),
                enabled,
                left,
                top,
                right,
                bottom,
            });
        }
        // Only a control the page is offering takes a click or a hover: one it
        // is holding back is on the page to be described, not to be used.
        if enabled {
            actions.push(ActionRegion {
                action,
                left,
                top,
                right,
                bottom,
            });
        }
    }
}

/// What a control on a page is, as the layout's own tags describe it.
fn control_kind(node: roxmltree::Node<'_, '_>, action: &WindowAction) -> ControlKind {
    if node.has_tag_name("Checkbox") {
        ControlKind::Checkbox
    } else if node.has_tag_name("RadioButton") {
        ControlKind::Radio
    } else if matches!(action, WindowAction::ToggleSelectMenu { .. }) {
        // `switch_language` opens a select's menu, so it names a select too.
        ControlKind::Select
    } else if matches!(action, WindowAction::OpenLink(_)) {
        ControlKind::Link
    } else {
        ControlKind::Button
    }
}

/// The words a control draws, which is what a screen reader calls it.
///
/// A control whose label is artwork, or drawn somewhere else on the page, has no
/// words of its own to be read: `accessible-name` is what it is called then. It
/// wins over the words whenever it is there, because a button that declares both
/// has said which of them a client should hear.
pub(crate) fn control_name(node: roxmltree::Node<'_, '_>, context: &LayoutContext<'_>) -> String {
    if let Some(declared) = node.attribute("accessible-name") {
        return resolve_text(declared, context.translations);
    }
    if node.has_tag_name("TextInput") {
        // A field's words are its value, and the bridge reads that as the
        // value: its name is a label beside it, which is found where it sits.
        return String::new();
    }
    if let Some((text, _)) = text_for_node(node, context.translations) {
        // A layout writes a link as `[words](target)`, and the page draws the
        // words: a client is told those, not the markup around them.
        return visible_text(&text);
    }
    if node.has_tag_name("Select") {
        // A select draws the option it shows rather than words of its own.
        return select_text(node, context).unwrap_or_default();
    }
    String::new()
}

/// Whether a text field holds a value the project accepts, and what to say
/// when it does not.
#[derive(Clone)]
pub(crate) struct FieldState {
    /// True while the value breaks none of the rules the field declares.
    pub(crate) valid: bool,
    /// The locale key of the rule the value breaks first, as the layout wrote
    /// it (`@key`), so the label showing the hint can look it up.
    pub(crate) message: Option<String>,
}

/// Reads the rules every text field on the page declares, against the value it
/// holds right now.
///
/// The rules live in the layout and the value in the interaction, so this runs
/// once per render: a keystroke rebuilds the page, and a button that waits for
/// the field sees the value it was waiting for.
fn collect_field_states(
    page: roxmltree::Node<'_, '_>,
    interaction: &InteractionState,
    config: &serde_json::Value,
) -> HashMap<String, FieldState> {
    page.descendants()
        .filter(|node| node.has_tag_name("TextInput"))
        .filter_map(|node| {
            let id = node.attribute("id")?;
            let value = text_input_value(node, interaction, config).unwrap_or_default();
            Some((id.to_string(), field_state(node, &value)))
        })
        .collect()
}

/// Checks one field's value against the rules its attributes declare.
///
/// A field that declares nothing is always valid. So is an optional field that
/// is empty: `min-length` and `pattern` speak about a value the user chose to
/// give, and `required` is how a project asks for one at all.
pub(crate) fn field_state(node: roxmltree::Node<'_, '_>, value: &str) -> FieldState {
    let required = node
        .attribute("required")
        .is_some_and(|flag| flag != "false");
    let characters = value.chars().count();
    let broken = if value.is_empty() {
        required.then_some("required-message")
    } else if node
        .attribute("min-length")
        .and_then(|minimum| minimum.parse().ok())
        .is_some_and(|minimum| characters < minimum)
    {
        Some("min-length-message")
    } else if node
        .attribute("max-length")
        .and_then(|maximum| maximum.parse().ok())
        .is_some_and(|maximum| characters > maximum)
    {
        Some("max-length-message")
    } else if node
        .attribute("pattern")
        .is_some_and(|mask| !mask_matches(mask, value))
    {
        Some("pattern-message")
    } else {
        None
    };
    FieldState {
        valid: broken.is_none(),
        message: broken
            .and_then(|attribute| node.attribute(attribute))
            .map(str::to_string),
    }
}

/// Whether a value fits a mask, character by character.
///
/// The mask is not a regular expression: `*` stands for any run of characters,
/// including none, `?` for exactly one, and every other character for itself.
/// The whole value has to match, so `?.exe` accepts a two-character name with
/// that extension and nothing else.
pub(crate) fn mask_matches(mask: &str, value: &str) -> bool {
    let mask: Vec<char> = mask.chars().collect();
    let value: Vec<char> = value.chars().collect();
    let (mut m, mut v) = (0usize, 0usize);
    // Where the last `*` stood and how much of the value it had swallowed, so
    // a mismatch hands it one more character instead of starting over.
    let mut star: Option<(usize, usize)> = None;
    while v < value.len() {
        if m < mask.len() && (mask[m] == '?' || mask[m] == value[v]) {
            m += 1;
            v += 1;
        } else if m < mask.len() && mask[m] == '*' {
            star = Some((m, v));
            m += 1;
        } else if let Some((star_mask, star_value)) = star {
            m = star_mask + 1;
            v = star_value + 1;
            star = Some((star_mask, star_value + 1));
        } else {
            return false;
        }
    }
    mask[m..].iter().all(|character| *character == '*')
}

pub(crate) fn button_enabled(
    node: roxmltree::Node<'_, '_>,
    interaction: &InteractionState,
    fields: &HashMap<String, FieldState>,
) -> bool {
    if node.attribute("enabled") == Some("false") {
        return false;
    }
    if let Some(condition) = node.attribute("enabled-when") {
        return evaluate_ui_condition(condition, interaction, fields);
    }
    true
}

fn evaluate_ui_condition(
    condition: &str,
    interaction: &InteractionState,
    fields: &HashMap<String, FieldState>,
) -> bool {
    // A control may wait for more than one thing: the conditions are listed one
    // after another, separated by commas, and every one of them has to hold. A
    // stray comma leaves an empty condition behind, which holds the control
    // back rather than passing for a rule that was met.
    condition
        .split(',')
        .all(|part| condition_holds(part.trim(), interaction, fields))
}

/// Whether one `id:state` condition holds.
fn condition_holds(
    condition: &str,
    interaction: &InteractionState,
    fields: &HashMap<String, FieldState>,
) -> bool {
    let Some((id, expected)) = condition.rsplit_once(':') else {
        return false;
    };
    // A field the page does not declare is one nothing keeps valid, so it is
    // invalid rather than valid: a condition naming the wrong control holds the
    // button back instead of letting a click through, as it does for the other
    // states above.
    let field_valid = fields.get(id).is_some_and(|field| field.valid);
    // A select and a radio group are named by the value that has to hold,
    // which is read before the fixed states below: those name what a checkbox
    // or a panel answers, and a choice that matches none of them falls through
    // to them as it always has.
    if interaction
        .choices
        .get(id)
        .is_some_and(|chosen| chosen == expected)
    {
        return true;
    }
    match expected {
        "checked" => interaction
            .checkbox_states
            .get(id)
            .copied()
            .unwrap_or(false),
        "unchecked" => !interaction
            .checkbox_states
            .get(id)
            .copied()
            .unwrap_or(false),
        "visible" => interaction
            .panel_visibility
            .get(id)
            .copied()
            .unwrap_or(false),
        "hidden" => !interaction
            .panel_visibility
            .get(id)
            .copied()
            .unwrap_or(false),
        "valid" => field_valid,
        "invalid" => !field_valid,
        _ => false,
    }
}

pub(crate) fn button_image<'a>(
    node: roxmltree::Node<'a, 'a>,
    interaction: &InteractionState,
    fields: &HashMap<String, FieldState>,
) -> Option<&'a str> {
    let enabled = button_enabled(node, interaction, fields);
    let id = node.attribute("id");
    let attribute = if !enabled {
        "disabled-image"
    } else if id.is_some_and(|id| interaction.pressed_control.as_deref() == Some(id)) {
        "pressed-image"
    } else if id.is_some_and(|id| interaction.hovered_control.as_deref() == Some(id)) {
        "hover-image"
    } else {
        "normal-image"
    };
    node.attribute(attribute)
        .or_else(|| node.attribute("normal-image"))
}

pub(crate) fn push_hover_region(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    regions: &mut Vec<HoverRegion>,
) {
    if !node.has_tag_name("Button") || !button_enabled(node, context.interaction, &context.fields) {
        return;
    }
    let Some(id) = node.attribute("id") else {
        return;
    };
    if node.attribute("hover-image").is_none() && node.attribute("pressed-image").is_none() {
        return;
    }
    regions.push(HoverRegion {
        id: id.to_string(),
        left: rect.left,
        top: rect.top,
        right: rect.left + rect.width,
        bottom: rect.top + rect.height,
    });
}

fn checkbox_checked(node: roxmltree::Node<'_, '_>, interaction: &InteractionState) -> bool {
    node.attribute("id")
        .and_then(|id| interaction.checkbox_states.get(id))
        .copied()
        .unwrap_or_else(|| node.attribute("checked") == Some("true"))
}

/// Whether a radio button is the one its group holds.
///
/// A radio answers for its group rather than for itself: the layout may mark
/// one `checked="true"` as the default, and the first click replaces that for
/// the whole group.
fn radio_checked(node: roxmltree::Node<'_, '_>, interaction: &InteractionState) -> bool {
    let (Some(group), Some(value)) = (node.attribute("group"), node.attribute("value")) else {
        return false;
    };
    match interaction.choices.get(group) {
        Some(chosen) => chosen == value,
        None => node.attribute("checked") == Some("true"),
    }
}

/// Whether a toggle control is on: a checkbox answers for itself, a radio
/// button for the value its group holds.
fn toggle_checked(node: roxmltree::Node<'_, '_>, interaction: &InteractionState) -> bool {
    if node.has_tag_name("RadioButton") {
        radio_checked(node, interaction)
    } else {
        checkbox_checked(node, interaction)
    }
}

/// Name of the control whose menu is open.
///
/// A `switch_language` select may be written without an id, and its menu still
/// has to be told apart from a project's own, so the language control has a
/// name of its own.
const LANGUAGE_SELECT: &str = "@language";

fn select_id(node: roxmltree::Node<'_, '_>) -> String {
    node.attribute("id").unwrap_or(LANGUAGE_SELECT).to_string()
}

/// Whether a select's rows are the languages the project ships.
fn select_language_menu(node: roxmltree::Node<'_, '_>) -> bool {
    node.attribute("action") == Some("switch_language")
}

/// Draws a select: its own background, outline and arrow, and the menu of
/// options it offers while that menu is open.
///
/// The language control and a project's own select share this code and differ
/// in two places: what a row is worth -- a locale to switch to, or a value to
/// record -- and which row counts as the one in use.
fn render_select(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) -> Result<()> {
    let id = select_id(node);
    let language = select_language_menu(node);
    let menu_open = context.open_select == Some(id.as_str());
    // Background first, then the outline, so the ring sits on top of the fill
    // and grows inwards from the control edge.
    let radius = scale_value(
        int_attribute(node, "border-radius").unwrap_or(0),
        context.dpi.scale,
    );
    if let Some(background) = node.attribute("background") {
        let background = context.colour(contrast::Role::Control, background);
        push_solid_layer(&mut output.layers, rect, &background, radius)?;
    }
    push_node_border(node, rect, context, &mut output.layers)?;
    let arrow_source = if menu_open {
        node.attribute("dropdown-open-image")
            .or_else(|| node.attribute("dropdown-image"))
    } else {
        node.attribute("dropdown-image")
    };
    if let Some(source) = arrow_source {
        let width = scaled_float_attribute(node, "dropdown-image-width", 8.0, context.dpi);
        let height = scaled_float_attribute(node, "dropdown-image-height", 5.0, context.dpi);
        let right_padding = scale_value(10, context.dpi.scale);
        push_styled_layer(
            context.files,
            &mut output.layers,
            ImageStyle::plain(source),
            LayerRect {
                left: rect.left + rect.width - width - right_padding,
                top: rect.top + (rect.height - height) / 2,
                width,
                height,
            },
            context.dpi,
        )?;
    }
    if !menu_open {
        return Ok(());
    }

    let options: Vec<_> = node
        .children()
        .filter(|child| child.has_tag_name("Option") && !is_hidden(*child, context.interaction))
        .collect();
    let values: Vec<String> = options
        .iter()
        .map(|option| option.attribute("value").unwrap_or_default().to_string())
        .collect();
    // The row the menu marks as in use: the locale the runtime is reading for
    // the language control, and the value the user picked for a project's own.
    let chosen = if language {
        Some(context.locale.to_string())
    } else {
        context.interaction.choices.get(&id).cloned()
    };
    let popup_width = scale_value(
        int_attribute(node, "popup-width")
            .unwrap_or_else(|| (rect.width as f32 / context.dpi.scale).round() as i32),
        context.dpi.scale,
    );
    let row_height = scale_value(
        int_attribute(node, "popup-row-height").unwrap_or(26),
        context.dpi.scale,
    );
    let padding = scale_value(
        int_attribute(node, "popup-padding").unwrap_or(0),
        context.dpi.scale,
    );
    let popup = LayerRect {
        left: rect.left + rect.width - popup_width,
        top: rect.top + rect.height + scale_value(4, context.dpi.scale),
        width: popup_width,
        height: row_height * i32::try_from(options.len()).unwrap_or(0) + padding * 2,
    };
    push_solid_layer(
        &mut output.overlay_layers,
        popup,
        &context.colour(
            contrast::Role::Surface,
            node.attribute("popup-background").unwrap_or("#FF303F4B"),
        ),
        scale_value(4, context.dpi.scale),
    )?;
    for (index, option) in options.into_iter().enumerate() {
        let row = LayerRect {
            left: popup.left + padding,
            top: popup.top + padding + row_height * index as i32,
            width: popup.width - padding * 2,
            height: row_height,
        };
        let value = option.attribute("value").unwrap_or_default();
        let highlighted = context.interaction.highlighted_option == Some(index);
        // A keyboard highlight wins over the current choice, so arrow keys stay
        // visible while they walk past the selected entry.
        //
        // A scheme names one colour for both, so the two are told apart by what
        // they are: the row the keyboard is on is where the user is, and takes
        // the highlight, while the row in use is a state of the control and
        // takes the colour of a control face.
        let (background, role) = if highlighted {
            (
                node.attribute("popup-highlight-background")
                    .or_else(|| node.attribute("popup-selected-background"))
                    .unwrap_or("#FF495A68"),
                contrast::Role::Highlight,
            )
        } else if chosen.as_deref() == Some(value) {
            (
                node.attribute("popup-selected-background")
                    .unwrap_or("#FF42515E"),
                contrast::Role::Control,
            )
        } else {
            ("", contrast::Role::Control)
        };
        if !background.is_empty() {
            let background = context.colour(role, background);
            push_solid_layer(
                &mut output.overlay_layers,
                row,
                &background,
                scale_value(3, context.dpi.scale),
            )?;
        }
        // Text on the row the keyboard is on stands on the highlight, so it
        // takes the colour the scheme keeps for that, or it would be drawn in
        // the background's own colour and disappear into the band.
        let text_role = if highlighted {
            contrast::Role::HighlightText
        } else {
            contrast::Role::Text
        };
        output.overlay_texts.push(TextLayer {
            runs: vec![TextRun {
                text: option
                    .attribute("text")
                    .map(|text| resolve_text(text, context.translations))
                    .unwrap_or_else(|| value.to_string()),
                color: parse_color(
                    &context.colour(text_role, node.attribute("color").unwrap_or("#FFFFFFFF")),
                ),
                link: None,
            }],
            left: row.left + scale_value(10, context.dpi.scale),
            top: row.top,
            width: row.width - scale_value(20, context.dpi.scale),
            height: row.height,
            font_size: scale_value(
                int_attribute(node, "font-size").unwrap_or(12),
                context.dpi.scale,
            )
            .max(1),
            bold: false,
            alignment: TextAlignment::Left,
            wrap: false,
            clip: None,
        });
        let action = if language {
            WindowAction::SelectLanguage(value.to_string())
        } else {
            WindowAction::ChooseOption {
                id: id.clone(),
                value: value.to_string(),
            }
        };
        output.actions.push(ActionRegion {
            action,
            left: row.left,
            top: row.top,
            right: row.left + row.width,
            bottom: row.top + row.height,
        });
    }
    // A menu is drawn over the page rather than inside the control, and Windows
    // draws a line around a list of its own. A layout names no line for a popup,
    // so under a scheme the line is drawn here: without it the menu would sit
    // unseen on a page the scheme paints in the same colour.
    if let Some(palette) = &context.contrast {
        push_border_layer(
            &mut output.overlay_layers,
            popup,
            &palette.colour(contrast::Role::Line),
            scale_value(1, context.dpi.scale),
            scale_value(4, context.dpi.scale),
        )?;
    }
    // What the window needs to walk these rows with the keyboard, kept beside
    // the pixels the menu just drew.
    let chosen_row = chosen
        .as_deref()
        .and_then(|chosen| values.iter().position(|value| value == chosen));
    output.menu = Some(MenuUi {
        select: id,
        language,
        values,
        chosen: chosen_row,
    });
    Ok(())
}

/// Which colour the words of a node belong to.
///
/// A label stands on the page itself, while the words of a button or a select
/// stand on the control's own face, and a scheme is free to name a colour for
/// each: the high contrast themes that ship with Windows draw a button's label
/// in a colour of its own.
fn text_role(node: roxmltree::Node<'_, '_>) -> contrast::Role {
    if node.has_tag_name("Button") || node.has_tag_name("Select") {
        contrast::Role::ControlText
    } else {
        contrast::Role::Text
    }
}

pub(crate) fn push_node_text(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) {
    let Some((text, alignment)) = resolved_text_for_node(node, context) else {
        return;
    };
    let color = parse_color(&context.colour(
        text_role(node),
        node.attribute("color").unwrap_or("#FFFFFFFF"),
    ));
    // A link is the one run of text that has to stand out from the words around
    // it, so it takes the highlight colour the scheme keeps for the one thing
    // the user is meant to pick out.
    let link_color = node
        .attribute("linkcolor")
        .map(|declared| parse_color(&context.colour(contrast::Role::Highlight, declared)));
    output.texts.push(TextLayer {
        runs: parse_text_runs(&text, color, link_color),
        left: rect.left,
        top: rect.top,
        width: rect.width,
        height: rect.height,
        font_size: scale_value(
            int_attribute(node, "font-size").unwrap_or(12),
            context.dpi.scale,
        )
        .max(1),
        bold: node.attribute("font-weight") == Some("bold"),
        alignment,
        wrap: node.has_tag_name("Checkbox")
            || node.has_tag_name("RadioButton")
            || node.attribute("wrap") == Some("true"),
        clip: None,
    });
    // Link markup only becomes clickable when the layout asks for a link colour,
    // which is how a project opts a label into clickable text.
    let layer = output.texts.last_mut().expect("text layer was just pushed");
    for run in &mut layer.runs {
        if let Some(target) = run.link.take() {
            run.link = resolve_link_target(&target, context);
        }
    }
    let layer = output.texts.last().expect("text layer was just pushed");
    output.text_hits.extend(unsafe { text_layer_hits(layer) });
    // Words the page binds to something other than itself are what a user who
    // cannot see it has to be told, and they are not controls: nothing about
    // them answers the keyboard. `status` is the line a running task
    // publishes; a hint is the rule a field's value breaks, which the page draws
    // only while it is broken -- `resolved_text_for_node` returns nothing
    // otherwise -- so it appears and disappears with the message.
    let live = match node.attribute("value-source") {
        Some("status") => Some((LiveRegionKind::Status, None)),
        Some(source) => source
            .strip_prefix("field-error:")
            .map(|field| (LiveRegionKind::Hint, Some(field.to_string()))),
        None => None,
    };
    if let Some((kind, field)) = live {
        output.live_regions.push(LiveRegion {
            kind,
            field,
            text,
            left: rect.left,
            top: rect.top,
            right: rect.left + rect.width,
            bottom: rect.top + rect.height,
        });
    }
}

/// Records a writable text field, so a click can put the caret in it.
///
/// A field is recorded even while it holds nothing. An empty field is exactly
/// the one a user has to click into to fill in, and the rules a page declares
/// about the value are what a button waits for; a field that could not be
/// reached until it already had text would never get any.
fn push_text_input(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) {
    if !node.has_tag_name("TextInput") || is_readonly_text_input(node) {
        return;
    }
    let id = node.attribute("id").unwrap_or_default().to_string();
    // A field the user can type into holds a place in the Tab order like any
    // other control. It carries no action, because what a key does there is
    // type: the caret is what answers it.
    if !id.is_empty() {
        output.focus_regions.push(FocusRegion {
            id: id.clone(),
            kind: ControlKind::TextInput,
            // A field's words are a label beside it, which the bridge finds by
            // looking where the field sits; what a field *holds* is its value,
            // not its name, and a screen reader has to hear the two apart.
            name: String::new(),
            action: None,
            // A field the page draws is a field the user can type into, which is
            // what `push_text_input` is called for at all.
            enabled: true,
            left: rect.left,
            top: rect.top,
            right: rect.left + rect.width,
            bottom: rect.top + rect.height,
        });
    }
    output.text_inputs.push(TextInputRegion {
        id,
        text: text_input_value(node, context.interaction, context.config).unwrap_or_default(),
        // What a user types is read on the page like any other words, and the
        // caret is drawn in the same colour so it is never lost in the text.
        color: parse_color(&context.colour(
            contrast::Role::Text,
            node.attribute("color").unwrap_or("#FFFFFFFF"),
        )),
        font_size: scale_value(
            int_attribute(node, "font-size").unwrap_or(12),
            context.dpi.scale,
        )
        .max(1),
        bold: node.attribute("font-weight") == Some("bold"),
        left: rect.left,
        top: rect.top,
        width: rect.width,
        height: rect.height,
        clip: None,
    });
}

/// A `readonly` field shows a value the user cannot type into.
fn is_readonly_text_input(node: roxmltree::Node<'_, '_>) -> bool {
    node.attribute("readonly")
        .is_some_and(|value| value != "false")
}

/// The text a `Select` shows while its menu is closed.
///
/// The language control shows the locale in use; a project's own select shows
/// the value the user picked, or the first option it declares while nobody has
/// picked one. An option the layout gives no `text` reads as its value, which
/// is how a language list written without one still shows.
fn select_text(node: roxmltree::Node<'_, '_>, context: &LayoutContext<'_>) -> Option<String> {
    let id = select_id(node);
    let wanted = if select_language_menu(node) {
        Some(context.locale.to_string())
    } else {
        context.interaction.choices.get(&id).cloned()
    };
    let options: Vec<_> = node
        .children()
        .filter(|child| child.has_tag_name("Option") && !is_hidden(*child, context.interaction))
        .collect();
    let option = wanted
        .as_deref()
        .and_then(|value| {
            options
                .iter()
                .find(|option| option.attribute("value") == Some(value))
                .copied()
        })
        .or_else(|| options.first().copied())?;
    Some(match option.attribute("text") {
        Some(text) => resolve_text(text, context.translations),
        None => option.attribute("value").unwrap_or_default().to_string(),
    })
}

pub(crate) fn resolved_text_for_node(
    node: roxmltree::Node<'_, '_>,
    context: &LayoutContext<'_>,
) -> Option<(String, TextAlignment)> {
    if node.has_tag_name("TextInput") {
        return text_input_value(node, context.interaction, context.config)
            .map(|value| (value, TextAlignment::Left));
    }
    if node.has_tag_name("Select") {
        return select_text(node, context).map(|text| (text, declared_text_alignment(node)));
    }
    // A hint names the field it explains and draws the words of the rule the
    // value breaks first -- nothing at all while the value is acceptable.
    if let Some(id) = node
        .attribute("value-source")
        .and_then(|source| source.strip_prefix("field-error:"))
    {
        let key = context
            .fields
            .get(id)
            .and_then(|field| field.message.clone())?;
        let message = key
            .strip_prefix('@')
            .and_then(|key| context.translations.get(key))
            .cloned()
            .unwrap_or(key);
        return Some((message, declared_text_alignment(node)));
    }
    let (mut text, alignment) = text_for_node(node, context.translations)?;
    if let Some(source) = node.attribute("value-source") {
        // `dialog:...` comes from the dialog that is open. A dialog layout is
        // authored once and used for every question, so its text comes from the
        // dialog rather than from the layout or the locale table.
        if let Some(role) = source.strip_prefix("dialog:") {
            let resolved = context
                .interaction
                .dialog
                .as_ref()
                .and_then(|dialog| match role {
                    "message" => Some(dialog.message.clone()),
                    "accept" => Some(dialog.accept_label.clone()),
                    "dismiss" => Some(dialog.dismiss_label.clone()),
                    _ => None,
                });
            if let Some(resolved) = resolved {
                return Some((resolved, alignment));
            }
            return None;
        }
        // `status` replaces the authored placeholder with what the running task
        // published. A project script names its own steps, so its literal text
        // wins; otherwise the published locale key is looked up.
        if source == "status" {
            let published = context
                .interaction
                .status_text
                .clone()
                .or_else(|| {
                    context
                        .interaction
                        .status_key
                        .as_deref()
                        .and_then(|key| context.translations.get(key))
                        .cloned()
                })
                .unwrap_or(text);
            return Some((published, alignment));
        }
        let value = resolve_value_source(source, node.attribute("value-format"), context)
            .unwrap_or_else(|| "--".to_string());
        text.push_str(&value);
    }
    Some((text, alignment))
}

fn text_input_value(
    node: roxmltree::Node<'_, '_>,
    interaction: &InteractionState,
    config: &serde_json::Value,
) -> Option<String> {
    node.attribute("id")
        .and_then(|id| interaction.text_input_values.get(id))
        .cloned()
        .or_else(|| node.attribute("value").map(str::to_string))
        .or_else(|| {
            node.attribute("value-source")
                .and_then(|source| source.strip_prefix("config:"))
                .and_then(|path| config_value_as_string(config, path))
        })
}

pub(crate) fn resolve_value_source(
    source: &str,
    format: Option<&str>,
    context: &LayoutContext<'_>,
) -> Option<String> {
    let value = if let Some(path) = source.strip_prefix("config:") {
        config_value(context.config, path).cloned()
    } else if let Some(control_id) = source.strip_prefix("disk-free:") {
        let path = context.interaction.text_input_values.get(control_id)?;
        disk_free_bytes(Path::new(path)).map(serde_json::Value::from)
    } else {
        None
    }?;
    match format {
        Some("size-mb") => value
            .as_u64()
            .and_then(|megabytes| megabytes.checked_mul(1024 * 1024))
            .map(format_size_bytes),
        Some("size") => value.as_u64().map(format_size_bytes),
        _ => json_value_as_string(&value),
    }
}

fn config_value<'a>(config: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    path.split('.')
        .try_fold(config, |value, key| value.get(key))
}

pub(crate) fn config_value_as_string(config: &serde_json::Value, path: &str) -> Option<String> {
    config_value(config, path).and_then(json_value_as_string)
}

fn json_value_as_string(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(value) => Some(value.clone()),
        serde_json::Value::Number(value) => Some(value.to_string()),
        serde_json::Value::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

pub(crate) fn disk_free_bytes(path: &Path) -> Option<u64> {
    let root = disk_root(path)?;
    query_disk_free_bytes(&root).ok()
}

pub(crate) fn disk_root(path: &Path) -> Option<PathBuf> {
    use std::path::Component;

    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    let mut root = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => root.push(component.as_os_str()),
            _ => break,
        }
    }
    if root.as_os_str().is_empty() {
        return None;
    }
    Some(root)
}

pub(crate) fn query_disk_free_bytes(root: &Path) -> windows::core::Result<u64> {
    let directory = HSTRING::from(root.to_string_lossy().as_ref());
    let mut available = 0u64;
    unsafe {
        GetDiskFreeSpaceExW(&directory, Some(&mut available), None, None)?;
    }
    Ok(available)
}

pub(crate) fn format_size_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    const GIB: u64 = 1024 * MIB;
    const TIB: u64 = 1024 * GIB;
    if bytes >= TIB {
        format!("{:.1} TB", bytes as f64 / TIB as f64)
    } else if bytes >= GIB {
        format!("{:.1} GB", bytes as f64 / GIB as f64)
    } else if bytes >= MIB {
        format!("{} MB", bytes / MIB)
    } else if bytes >= KIB {
        format!("{} KB", bytes / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// The flow direction a container declares. Containers without `layout` are
/// horizontal, matching the first implementation slice.
pub(crate) fn flow_axis(node: roxmltree::Node<'_, '_>) -> Option<FlowAxis> {
    match node.tag_name().name() {
        "HBox" => Some(FlowAxis::Horizontal),
        "VBox" => Some(FlowAxis::Vertical),
        "Content" => match node.attribute("layout") {
            Some("vertical") => Some(FlowAxis::Vertical),
            _ => Some(FlowAxis::Horizontal),
        },
        _ => None,
    }
}

/// Lays out a flow container: padding inset, then children in order along the
/// main axis with flex sizing, gaps, `justify-content` and `align-items`.
/// Width of the scrollbar a scrollable container draws, at 96 DPI.
const SCROLLBAR_WIDTH: i32 = 8;
/// Shortest a scrollbar thumb may get, at 96 DPI, so it stays usable in a list
/// that holds far more than it shows.
const SCROLLBAR_MIN_THUMB: i32 = 24;
/// Colours of a scrollbar's track and of the thumb inside it, which a container
/// may override with `scrollbar-background` and `scrollbar-thumb-background`.
const SCROLLBAR_TRACK_COLOR: &str = "#40FFFFFF";
const SCROLLBAR_THUMB_COLOR: &str = "#A8FFFFFF";
/// How far one wheel notch moves a scrollable container, at 96 DPI.
pub(crate) const SCROLL_STEP: i32 = 48;
/// Wheel delta Windows counts as one notch.
pub(crate) const WHEEL_DELTA: i32 = 120;

/// The id a container scrolls under, when the layout asks it to.
///
/// A container that asks to scroll without an id has no name to keep a position
/// under, so it stays a plain container rather than quietly sharing one
/// position with every other nameless list on the page.
fn scrollable_id(node: roxmltree::Node<'_, '_>) -> Option<String> {
    if !matches!(node.attribute("scrollable"), Some("true" | "yes" | "1")) {
        return None;
    }
    node.attribute("id").map(str::to_string)
}

/// How long each list of drawn output was, so a container can cut what its own
/// children added without touching what was there before them.
#[derive(Clone, Copy)]
struct OutputMarks {
    layers: usize,
    texts: usize,
    overlay_layers: usize,
    overlay_texts: usize,
    actions: usize,
    text_hits: usize,
    text_inputs: usize,
    hover_regions: usize,
}

impl LayoutOutput {
    fn marks(&self) -> OutputMarks {
        OutputMarks {
            layers: self.layers.len(),
            texts: self.texts.len(),
            overlay_layers: self.overlay_layers.len(),
            overlay_texts: self.overlay_texts.len(),
            actions: self.actions.len(),
            text_hits: self.text_hits.len(),
            text_inputs: self.text_inputs.len(),
            hover_regions: self.hover_regions.len(),
        }
    }

    /// Cuts everything drawn since `marks` to `viewport`.
    ///
    /// A container that scrolls shows one window onto its children, so a row it
    /// has moved past its own edge is neither drawn nor clicked: this cut is
    /// what keeps a button scrolled out of sight from answering a click aimed
    /// at the page behind it.
    fn clip_since(&mut self, marks: OutputMarks, viewport: LayerRect) {
        clip_layers(&mut self.layers, marks.layers, viewport);
        clip_layers(&mut self.overlay_layers, marks.overlay_layers, viewport);
        clip_texts(&mut self.texts, marks.texts, viewport);
        clip_texts(&mut self.overlay_texts, marks.overlay_texts, viewport);
        clip_actions(&mut self.actions, marks.actions, viewport);
        clip_hover_regions(&mut self.hover_regions, marks.hover_regions, viewport);
        clip_text_hits(&mut self.text_hits, marks.text_hits, viewport);
        clip_text_inputs(&mut self.text_inputs, marks.text_inputs, viewport);
    }
}

fn clip_layers(layers: &mut Vec<ImageLayer>, from: usize, viewport: LayerRect) {
    let mut kept = Vec::with_capacity(layers.len() - from);
    for mut layer in layers.drain(from..) {
        let rect = LayerRect {
            left: layer.left,
            top: layer.top,
            width: layer.width,
            height: layer.height,
        };
        let Some(cut) = layer.clip.unwrap_or(rect).intersect(viewport) else {
            continue;
        };
        layer.clip = Some(cut);
        kept.push(layer);
    }
    layers.extend(kept);
}

fn clip_texts(texts: &mut Vec<TextLayer>, from: usize, viewport: LayerRect) {
    let mut kept = Vec::with_capacity(texts.len() - from);
    for mut text in texts.drain(from..) {
        let rect = LayerRect {
            left: text.left,
            top: text.top,
            width: text.width,
            height: text.height,
        };
        let Some(cut) = text.clip.unwrap_or(rect).intersect(viewport) else {
            continue;
        };
        text.clip = Some(cut);
        kept.push(text);
    }
    texts.extend(kept);
}

fn clip_actions(actions: &mut Vec<ActionRegion>, from: usize, viewport: LayerRect) {
    let mut kept = Vec::with_capacity(actions.len() - from);
    for region in actions.drain(from..) {
        let rect = LayerRect {
            left: region.left,
            top: region.top,
            width: region.right - region.left,
            height: region.bottom - region.top,
        };
        let Some(cut) = rect.intersect(viewport) else {
            continue;
        };
        kept.push(ActionRegion {
            action: region.action,
            left: cut.left,
            top: cut.top,
            right: cut.right(),
            bottom: cut.bottom(),
        });
    }
    actions.extend(kept);
}

fn clip_hover_regions(regions: &mut Vec<HoverRegion>, from: usize, viewport: LayerRect) {
    let mut kept = Vec::with_capacity(regions.len() - from);
    for region in regions.drain(from..) {
        let rect = LayerRect {
            left: region.left,
            top: region.top,
            width: region.right - region.left,
            height: region.bottom - region.top,
        };
        let Some(cut) = rect.intersect(viewport) else {
            continue;
        };
        kept.push(HoverRegion {
            id: region.id,
            left: cut.left,
            top: cut.top,
            right: cut.right(),
            bottom: cut.bottom(),
        });
    }
    regions.extend(kept);
}

fn clip_text_hits(hits: &mut Vec<TextHit>, from: usize, viewport: LayerRect) {
    let mut kept = Vec::with_capacity(hits.len() - from);
    for hit in hits.drain(from..) {
        let rect = LayerRect {
            left: hit.left,
            top: hit.top,
            width: hit.right - hit.left,
            height: hit.bottom - hit.top,
        };
        let Some(cut) = rect.intersect(viewport) else {
            continue;
        };
        kept.push(TextHit {
            action: hit.action,
            left: cut.left,
            top: cut.top,
            right: cut.right(),
            bottom: cut.bottom(),
        });
    }
    hits.extend(kept);
}

fn clip_text_inputs(fields: &mut Vec<TextInputRegion>, from: usize, viewport: LayerRect) {
    let mut kept = Vec::with_capacity(fields.len() - from);
    for mut field in fields.drain(from..) {
        let rect = LayerRect {
            left: field.left,
            top: field.top,
            width: field.width,
            height: field.height,
        };
        let Some(cut) = field.clip.unwrap_or(rect).intersect(viewport) else {
            continue;
        };
        field.clip = Some(cut);
        kept.push(field);
    }
    fields.extend(kept);
}

/// The strip a scrollable container draws its scrollbar in, at the trailing
/// edge of the view the container shows.
fn scrollbar_track(axis: FlowAxis, viewport: LayerRect, scale: f32) -> LayerRect {
    let width = scale_value(SCROLLBAR_WIDTH, scale);
    match axis {
        FlowAxis::Vertical => LayerRect {
            left: viewport.right() - width,
            top: viewport.top,
            width,
            height: viewport.height,
        },
        FlowAxis::Horizontal => LayerRect {
            left: viewport.left,
            top: viewport.bottom() - width,
            width: viewport.width,
            height: width,
        },
    }
}

/// Where the thumb stands inside its track for a given offset.
///
/// The thumb is as long as the share of the list the view shows, and it travels
/// the rest of the track as the offset covers the rest of the list, so the bar
/// says where the window is rather than how much there is.
fn scrollbar_thumb(
    axis: FlowAxis,
    track: LayerRect,
    viewport_main: i32,
    content: i32,
    offset: i32,
    scale: f32,
) -> LayerRect {
    let track_main = axis.main(track);
    let shortest = scale_value(SCROLLBAR_MIN_THUMB, scale).min(track_main);
    let share = if content > 0 {
        (viewport_main as f32 / content as f32) * track_main as f32
    } else {
        track_main as f32
    };
    let thumb_main = (share.round() as i32).clamp(shortest, track_main);
    let travel = track_main - thumb_main;
    let overflow = (content - viewport_main).max(0);
    let travelled = if overflow > 0 {
        (travel as f32 * offset as f32 / overflow as f32).round() as i32
    } else {
        0
    }
    .clamp(0, travel);
    match axis {
        FlowAxis::Vertical => LayerRect {
            left: track.left,
            top: track.top + travelled,
            width: track.width,
            height: thumb_main,
        },
        FlowAxis::Horizontal => LayerRect {
            left: track.left + travelled,
            top: track.top,
            width: thumb_main,
            height: track.height,
        },
    }
}

/// The two parts of a track a click pages the view through: the part before the
/// thumb moves back, the part after it moves on. Either is absent when the thumb
/// reaches that end.
fn scrollbar_pages(
    axis: FlowAxis,
    track: LayerRect,
    thumb: LayerRect,
) -> (Option<LayerRect>, Option<LayerRect>) {
    let part = |start: i32, end: i32| {
        (end > start).then(|| match axis {
            FlowAxis::Vertical => LayerRect {
                top: start,
                height: end - start,
                ..track
            },
            FlowAxis::Horizontal => LayerRect {
                left: start,
                width: end - start,
                ..track
            },
        })
    };
    match axis {
        FlowAxis::Vertical => (
            part(track.top, thumb.top),
            part(thumb.bottom(), track.bottom()),
        ),
        FlowAxis::Horizontal => (
            part(track.left, thumb.left),
            part(thumb.right(), track.right()),
        ),
    }
}

pub(crate) fn render_flow(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    axis: FlowAxis,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) -> Result<()> {
    let padding = insets_for_node(node, "padding", context);
    let content = LayerRect {
        left: rect.left + padding.left,
        top: rect.top + padding.top,
        width: (rect.width - padding.horizontal()).max(0),
        height: (rect.height - padding.vertical()).max(0),
    };
    let children: Vec<_> = node
        .children()
        .filter(|child| child.is_element() && !is_hidden(*child, context.interaction))
        .collect();
    if children.is_empty() {
        return Ok(());
    }
    let gap = scale_value(
        int_attribute(node, "item-spacing")
            .or_else(|| int_attribute(node, "gap"))
            .unwrap_or(0),
        context.dpi.scale,
    );
    // The room the container itself has. A container that scrolls lays its
    // children out beside that room rather than inside it, so the two are told
    // apart from here on.
    let room = axis.main(content);
    let items: Vec<_> = children
        .iter()
        .map(|child| flow_item_for_node(*child, axis, room, context))
        .collect();
    let cross_sizes: Vec<i32> = children
        .iter()
        .map(|child| cross_size_for_node(*child, axis, axis.cross(content), context))
        .collect();
    // A container that does not wrap keeps every item on one line, which is what
    // free space is shared across.
    let lines = if wraps(node) {
        wrap_lines(&items, room, gap)
    } else {
        vec![(0..items.len()).collect()]
    };
    let single_line = lines.len() == 1 && !wraps(node);
    // A container that scrolls shows one window onto its children: it lays them
    // out at the size each one claims on its own and lets the run grow past the
    // room it has, which is what there is to scroll through. A wrapping
    // container keeps deciding its own line breaks, so it stays a plain one.
    let scrolling = scrollable_id(node).filter(|_| single_line);
    let available_main = match scrolling {
        Some(_) => {
            items.iter().map(|item| item.basis_size()).sum::<i32>()
                + gap * i32::try_from(items.len().saturating_sub(1)).unwrap_or(0)
        }
        None => room,
    };
    // What each line holds is worked out before anything is drawn, because a
    // container that scrolls has to know how much it holds before it can say how
    // far it is scrolled.
    let planned: Vec<(Vec<usize>, Vec<i32>)> = lines
        .into_iter()
        .map(|line| {
            let line_items: Vec<FlowItem> = line.iter().map(|index| items[*index]).collect();
            let sizes = flow_widths(&line_items, available_main, gap);
            (line, sizes)
        })
        .collect();
    let held = planned
        .iter()
        .map(|(line, sizes)| {
            sizes.iter().sum::<i32>()
                + gap * i32::try_from(line.len().saturating_sub(1)).unwrap_or(0)
        })
        .sum::<i32>();
    // How far down its run the container is scrolled, never past the end of it.
    let scroll = scrolling.map(|id| {
        let offset = context
            .interaction
            .scroll_offsets
            .get(&id)
            .copied()
            .unwrap_or(0)
            .clamp(0, (held - room).max(0));
        (id, offset)
    });
    let marks = output.marks();
    let mut cross_cursor = 0;
    for (line, sizes) in planned {
        let used: i32 = sizes.iter().sum::<i32>()
            + gap * i32::try_from(line.len().saturating_sub(1)).unwrap_or(0);
        // `justify-content` places the whole run inside the leftover space; HBox
        // and Content spell the same idea `horizontal-align`.
        let offset = match main_alignment(node, axis) {
            Some("center") => (available_main - used) / 2,
            Some("end" | "right") => available_main - used,
            _ => 0,
        }
        .max(0);
        // A line of a wrapping container is only as tall as its tallest item, so
        // the next line starts right below it. A container that does not wrap
        // aligns inside its own cross extent, as it always has.
        let line_cross = if single_line {
            axis.cross(content)
        } else {
            line.iter()
                .map(|index| cross_sizes[*index])
                .max()
                .unwrap_or(0)
        };
        let mut cursor = offset;
        for (position, index) in line.iter().enumerate() {
            let child = children[*index];
            let margin = insets_for_node(child, "margin", context);
            let outer_main = sizes[position];
            let main = (outer_main - margin.along(axis)).max(0);
            let cross = cross_sizes[*index];
            // `align-self` overrides the container's `align-items` for one item.
            let cross_offset = match cross_alignment_for_item(child, node, axis) {
                Some("center") => (line_cross - cross) / 2,
                Some("end" | "bottom" | "right") => line_cross - cross,
                _ => 0,
            };
            let placed = axis.place(content, main, cross);
            let placed = axis.shift(placed, cursor + margin_main_start(margin, axis));
            let placed = axis.shift_cross(
                placed,
                cross_cursor + cross_offset.max(0) + margin_cross_start(margin, axis),
            );
            if main > 0 && cross > 0 {
                let placed = match &scroll {
                    Some((_, offset)) => axis.shift(placed, -offset),
                    None => placed,
                };
                render_flow_item(child, placed, context, output)?;
            }
            cursor += outer_main + gap;
        }
        cross_cursor += line_cross + gap;
    }
    if let Some((id, offset)) = scroll {
        // Everything the children drew is cut to the view the container shows,
        // so a row the user scrolled past is neither drawn nor clicked.
        output.clip_since(marks, content);
        // A container may name the colours of its own bar; Windows keeps a
        // colour for a scrollbar's track as well, which is what a scheme names
        // in place of either.
        let track_colour = node
            .attribute("scrollbar-background")
            .unwrap_or(SCROLLBAR_TRACK_COLOR);
        let thumb_colour = node
            .attribute("scrollbar-thumb-background")
            .unwrap_or(SCROLLBAR_THUMB_COLOR);
        let track = (held > room).then(|| scrollbar_track(axis, content, context.dpi.scale));
        let thumb =
            track.map(|track| scrollbar_thumb(axis, track, room, held, offset, context.dpi.scale));
        if let (Some(track), Some(thumb)) = (track, thumb) {
            push_solid_layer(
                &mut output.overlay_layers,
                track,
                &context.colour(contrast::Role::Scrollbar, track_colour),
                scale_value(3, context.dpi.scale),
            )?;
            push_solid_layer(
                &mut output.overlay_layers,
                thumb,
                &context.colour(contrast::Role::Control, thumb_colour),
                scale_value(3, context.dpi.scale),
            )?;
            // A click on the track outside the thumb moves the view by one of
            // its own pages, which is what makes the bar usable without dragging
            // the thumb.
            let (before, after) = scrollbar_pages(axis, track, thumb);
            for (forward, page) in [(false, before), (true, after)] {
                let Some(page) = page else { continue };
                output.actions.push(ActionRegion {
                    action: WindowAction::ScrollPage {
                        id: id.clone(),
                        forward,
                    },
                    left: page.left,
                    top: page.top,
                    right: page.right(),
                    bottom: page.bottom(),
                });
            }
        }
        output.scroll_views.push(ScrollView {
            id,
            axis,
            area: rect,
            viewport: content,
            content: held,
            offset,
        });
    }
    Ok(())
}

/// Whether a container asks its items to move onto another line when they run
/// out of room.
pub(crate) fn wraps(node: roxmltree::Node<'_, '_>) -> bool {
    matches!(
        node.attribute("flex-wrap"),
        Some("true" | "wrap" | "wrap-reverse")
    )
}

/// Splits items into the lines a wrapping container draws them on.
///
/// Items are added while they still fit and the item that no longer does starts
/// the next line, which is the behaviour a row of cards or tags needs. The size
/// used here is the one an item claims before free space is shared out, because
/// that is the room it needs to stay on the current line.
pub(crate) fn wrap_lines(items: &[FlowItem], available_main: i32, gap: i32) -> Vec<Vec<usize>> {
    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut used = 0;
    for (index, item) in items.iter().enumerate() {
        let natural = item.basis_size();
        let with_gap = if current.is_empty() {
            natural
        } else {
            used + gap + natural
        };
        if !current.is_empty() && with_gap > available_main {
            lines.push(std::mem::take(&mut current));
            used = natural;
        } else {
            used = with_gap;
        }
        current.push(index);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Main-axis alignment for a container, accepting the spelling each tag uses.
pub(crate) fn main_alignment<'a>(node: roxmltree::Node<'a, '_>, axis: FlowAxis) -> Option<&'a str> {
    match axis {
        FlowAxis::Horizontal => node
            .attribute("justify-content")
            .or_else(|| node.attribute("horizontal-align")),
        FlowAxis::Vertical => node.attribute("justify-content"),
    }
}

/// Cross-axis alignment for one item: its own `align-self` when set, otherwise
/// the container's `align-items`.
pub(crate) fn cross_alignment_for_item<'a>(
    child: roxmltree::Node<'a, '_>,
    container: roxmltree::Node<'a, '_>,
    axis: FlowAxis,
) -> Option<&'a str> {
    child
        .attribute("align-self")
        .or_else(|| cross_alignment(container, axis))
}

/// Cross-axis alignment for a container, accepting the spelling each tag uses.
pub(crate) fn cross_alignment<'a>(
    node: roxmltree::Node<'a, '_>,
    axis: FlowAxis,
) -> Option<&'a str> {
    match axis {
        FlowAxis::Horizontal => node
            .attribute("align-items")
            .or_else(|| node.attribute("vertical-align")),
        FlowAxis::Vertical => node
            .attribute("align-items")
            .or_else(|| node.attribute("horizontal-align")),
    }
}

fn margin_main_start(margin: Insets, axis: FlowAxis) -> i32 {
    match axis {
        FlowAxis::Horizontal => margin.left,
        FlowAxis::Vertical => margin.top,
    }
}

fn margin_cross_start(margin: Insets, axis: FlowAxis) -> i32 {
    match axis {
        FlowAxis::Horizontal => margin.top,
        FlowAxis::Vertical => margin.left,
    }
}

/// The main-axis size an item claims, including its margins. Items without an
/// explicit or intrinsic size rely on `flex-grow`, as `Spacer` does.
pub(crate) fn flow_item_for_node(
    node: roxmltree::Node<'_, '_>,
    axis: FlowAxis,
    available_main: i32,
    context: &LayoutContext<'_>,
) -> FlowItem {
    let margin = insets_for_node(node, "margin", context);
    let padding = insets_for_node(node, "padding", context);
    let inset = padding.along(axis) + margin.along(axis);
    let explicit = size_attribute(node, main_axis_attribute(axis), available_main, context);
    let intrinsic = intrinsic_size(node, axis, context);
    let flex_grow = float_attribute(node, "flex-grow").unwrap_or(0.0);
    // `flex-basis` is the size an item starts from before free space is shared
    // out, so an item that declares it keeps growing instead of freezing at the
    // basis the way a plain width would.
    let basis = size_attribute(node, "flex-basis", available_main, context);
    let (fixed_width, flex_basis) = match basis {
        Some(basis) => (
            (flex_grow <= 0.0).then(|| basis + inset),
            (basis + inset).max(0),
        ),
        None => (explicit.or(intrinsic).map(|value| value + inset), 0),
    };
    let min_attribute = match axis {
        FlowAxis::Horizontal => "min-width",
        FlowAxis::Vertical => "min-height",
    };
    FlowItem {
        fixed_width,
        flex_grow,
        flex_shrink: float_attribute(node, "flex-shrink").unwrap_or(1.0),
        min_width: size_attribute(node, min_attribute, available_main, context).unwrap_or(0),
        flex_basis,
    }
}

fn main_axis_attribute(axis: FlowAxis) -> &'static str {
    match axis {
        FlowAxis::Horizontal => "width",
        FlowAxis::Vertical => "height",
    }
}

fn cross_axis_attribute(axis: FlowAxis) -> &'static str {
    match axis {
        FlowAxis::Horizontal => "height",
        FlowAxis::Vertical => "width",
    }
}

/// The content size a text control claims when measuring `axis`. Text measures
/// by width horizontally and by its line box vertically.
fn intrinsic_size(
    node: roxmltree::Node<'_, '_>,
    axis: FlowAxis,
    context: &LayoutContext<'_>,
) -> Option<i32> {
    // A nested container reports the extent its own children need, so an outer
    // flow can size it without the layout declaring a fixed size.
    if renders_own_children(node) {
        return Some(container_intrinsic_size(node, axis, context));
    }
    if !has_intrinsic_text(node) {
        return None;
    }
    match axis {
        FlowAxis::Vertical => Some(text_intrinsic_height(node, context)),
        FlowAxis::Horizontal => resolved_text_for_node(node, context).map(|(text, _)| {
            let font_size = scale_value(
                int_attribute(node, "font-size").unwrap_or(12),
                context.dpi.scale,
            );
            let text_width = measure_layout_text_width(
                &text,
                font_size,
                node.attribute("font-weight") == Some("bold"),
            );
            let image_and_gap = if node.has_tag_name("Checkbox") || node.has_tag_name("RadioButton")
            {
                node.attribute("checked-image")
                    .or_else(|| node.attribute("unchecked-image"))
                    .map(parse_image_style)
                    .and_then(|style| style.destination)
                    .map(|rect| scale_value(rect.left + rect.width + 8, context.dpi.scale))
                    .unwrap_or_else(|| scale_value(20, context.dpi.scale))
            } else {
                0
            };
            let width = text_width + image_and_gap;
            int_attribute(node, "max-width")
                .map(|maximum| width.min(scale_value(maximum, context.dpi.scale)))
                .unwrap_or(width)
        }),
    }
}

/// The height a text control needs: its line box, or the wrapped line count
/// when the layout asks it to wrap inside a declared width.
fn text_intrinsic_height(node: roxmltree::Node<'_, '_>, context: &LayoutContext<'_>) -> i32 {
    let line_height = line_height_for_node(node, context);
    if node.attribute("wrap") != Some("true") {
        return line_height;
    }
    let Some(width) = size_attribute(node, "width", 0, context).filter(|width| *width > 0) else {
        return line_height;
    };
    let Some((text, _)) = resolved_text_for_node(node, context) else {
        return line_height;
    };
    let font_size = scale_value(
        int_attribute(node, "font-size").unwrap_or(12),
        context.dpi.scale,
    );
    let bold = node.attribute("font-weight") == Some("bold");
    let lines = wrapped_line_count(&visible_text(&text), font_size, bold, width);
    line_height * lines
}

/// The extent a container needs for `axis`, measured from its children.
///
/// Along its own flow direction the children add up with their gaps; across it
/// the largest child wins. Padding is added on both sides, which is what lets a
/// nested panel size itself from the controls it holds.
pub(crate) fn container_intrinsic_size(
    node: roxmltree::Node<'_, '_>,
    axis: FlowAxis,
    context: &LayoutContext<'_>,
) -> i32 {
    let padding = insets_for_node(node, "padding", context);
    (container_intrinsic_content(node, axis, context) + padding.along(axis)).max(0)
}

/// The extent a container's children need along `axis`, without its own padding.
///
/// Keeping the two apart is what lets a container be measured as a child of
/// another container without counting its padding twice.
fn container_intrinsic_content(
    node: roxmltree::Node<'_, '_>,
    axis: FlowAxis,
    context: &LayoutContext<'_>,
) -> i32 {
    let children: Vec<_> = node
        .children()
        .filter(|child| child.is_element() && !is_hidden(*child, context.interaction))
        .collect();
    if children.is_empty() {
        return 0;
    }
    // The extent the container declares for itself on the axis being measured,
    // which is the base a percentage child resolves against.
    let declared_along_axis =
        size_attribute(node, main_axis_attribute(axis), 0, context).unwrap_or(0);
    if flow_axis(node) == Some(axis) {
        let gap = scale_value(
            int_attribute(node, "item-spacing")
                .or_else(|| int_attribute(node, "gap"))
                .unwrap_or(0),
            context.dpi.scale,
        );
        let items: Vec<FlowItem> = children
            .iter()
            .map(|child| flow_item_for_node(*child, axis, declared_along_axis, context))
            .collect();
        if wraps(node) && declared_along_axis > 0 {
            // A wrapping container is only as wide as its widest line, which is
            // what an outer flow needs to place it.
            wrap_lines(&items, declared_along_axis, gap)
                .iter()
                .map(|line| {
                    let widths: i32 = line.iter().map(|index| items[*index].basis_size()).sum();
                    widths + gap * i32::try_from(line.len().saturating_sub(1)).unwrap_or(0)
                })
                .max()
                .unwrap_or(0)
        } else {
            let widths: i32 = items.iter().map(|item| item.basis_size()).sum();
            widths + gap * i32::try_from(children.len().saturating_sub(1)).unwrap_or(0)
        }
    } else {
        // The container flows across the axis being measured, so its extent on
        // that axis is the largest extent its children ask for along it. Asking
        // for a child's size across the container's flow instead would measure
        // the wrong edge, which is what used to collapse a dialog row.
        children
            .iter()
            .map(|child| outer_extent_along(*child, axis, declared_along_axis, context))
            .max()
            .unwrap_or(0)
    }
}

/// The extent a child claims along `axis`, padding and margin included.
///
/// A child that declares an extent keeps it, a child that does not falls back to
/// the extent its own content needs — a label's line box, a nested container's
/// children — and a child with neither contributes nothing. Nothing here
/// stretches to its container, because the container's extent is exactly what
/// this is measuring.
fn outer_extent_along(
    child: roxmltree::Node<'_, '_>,
    axis: FlowAxis,
    base: i32,
    context: &LayoutContext<'_>,
) -> i32 {
    let content = size_attribute(child, main_axis_attribute(axis), base, context).or_else(|| {
        if renders_own_children(child) {
            // A container reports its children, not its own padding, which is
            // added below so it is counted exactly once.
            Some(container_intrinsic_content(child, axis, context))
        } else {
            intrinsic_size(child, axis, context)
        }
    });
    let Some(content) = content else {
        return 0;
    };
    let insets = insets_for_node(child, "padding", context).along(axis)
        + insets_for_node(child, "margin", context).along(axis);
    (content + insets).max(0)
}

/// The height a dialog needs for the content it is about to show.
///
/// A dialog declares a height, but the text it holds is chosen at runtime from
/// the product's translations: a longer question wraps onto another line, and
/// the answers underneath would then be pushed past the card's bottom edge.
/// The declared height is therefore a minimum, and a layout whose content asks
/// for more gets it, so no translation can push a button out of the frame.
///
/// Children that are placed absolutely, or hidden for this question, take no
/// room and are not measured.
fn dialog_intrinsic_height(
    page: roxmltree::Node<'_, '_>,
    declared: i32,
    context: &LayoutContext<'_>,
) -> i32 {
    page.children()
        .filter(|child| {
            child.is_element()
                && !is_hidden(*child, context.interaction)
                && child.attribute("position") != Some("absolute")
        })
        .map(|child| match child.attribute("height") {
            // A child that fills the page would only repeat the page's own
            // extent when asked for its height, so its content is measured
            // instead. That is exactly the case a long question overflows.
            Some(raw) if raw.trim().ends_with('%') => {
                if renders_own_children(child) {
                    container_intrinsic_size(child, FlowAxis::Vertical, context)
                } else {
                    intrinsic_size(child, FlowAxis::Vertical, context).unwrap_or(0)
                }
            }
            _ => outer_extent_along(child, FlowAxis::Vertical, declared, context),
        })
        .max()
        .unwrap_or(0)
        .max(declared)
}

fn has_intrinsic_text(node: roxmltree::Node<'_, '_>) -> bool {
    node.tag_name().name() == "Checkbox"
        || node.tag_name().name() == "RadioButton"
        || node.tag_name().name() == "Label"
        || node.tag_name().name() == "Button"
}

fn line_height_for_node(node: roxmltree::Node<'_, '_>, context: &LayoutContext<'_>) -> i32 {
    let font_size = scale_value(
        int_attribute(node, "font-size").unwrap_or(12),
        context.dpi.scale,
    );
    (font_size as f32 * 1.4).round() as i32
}

/// The cross-axis size of an item: explicit if declared, otherwise its content
/// size, otherwise the container's own extent (the default stretch).
fn cross_size_for_node(
    node: roxmltree::Node<'_, '_>,
    axis: FlowAxis,
    available_cross: i32,
    context: &LayoutContext<'_>,
) -> i32 {
    if let Some(explicit) =
        size_attribute(node, cross_axis_attribute(axis), available_cross, context)
    {
        return explicit;
    }
    if let Some(intrinsic) = intrinsic_size(node, axis.cross_measure(), context) {
        return intrinsic.min(available_cross.max(0));
    }
    available_cross
}

/// Reads an extent that may be a pixel count or a percentage of the parent.
pub(crate) fn size_attribute(
    node: roxmltree::Node<'_, '_>,
    name: &str,
    base: i32,
    context: &LayoutContext<'_>,
) -> Option<i32> {
    let raw = node.attribute(name)?.trim();
    if let Some(percent) = raw.strip_suffix('%') {
        let percent: f32 = percent.trim().parse().ok()?;
        return Some((base as f32 * percent / 100.0).round() as i32);
    }
    let value: i32 = raw.parse().ok()?;
    Some(scale_value(value, context.dpi.scale))
}

/// Parses the one-to-four-value `padding`/`margin` shorthand, in device pixels.
pub(crate) fn insets_for_node(
    node: roxmltree::Node<'_, '_>,
    name: &str,
    context: &LayoutContext<'_>,
) -> Insets {
    let mut insets = Insets::default();
    if let Some(raw) = node.attribute(name) {
        let values: Vec<i32> = raw
            .split_whitespace()
            .filter_map(|value| value.parse::<i32>().ok())
            .map(|value| scale_value(value, context.dpi.scale))
            .collect();
        match values.as_slice() {
            [all] => {
                insets = Insets {
                    left: *all,
                    top: *all,
                    right: *all,
                    bottom: *all,
                }
            }
            [vertical, horizontal] => {
                insets = Insets {
                    left: *horizontal,
                    top: *vertical,
                    right: *horizontal,
                    bottom: *vertical,
                }
            }
            [top, horizontal, bottom] => {
                insets = Insets {
                    left: *horizontal,
                    top: *top,
                    right: *horizontal,
                    bottom: *bottom,
                }
            }
            [top, right, bottom, left] => {
                insets = Insets {
                    left: *left,
                    top: *top,
                    right: *right,
                    bottom: *bottom,
                }
            }
            _ => {}
        }
    }
    // `margin-top` and friends override the shorthand, standing alone the way
    // the example layouts write them.
    if let Some(value) = edge_attribute(node, name, "top", context) {
        insets.top = value;
    }
    if let Some(value) = edge_attribute(node, name, "right", context) {
        insets.right = value;
    }
    if let Some(value) = edge_attribute(node, name, "bottom", context) {
        insets.bottom = value;
    }
    if let Some(value) = edge_attribute(node, name, "left", context) {
        insets.left = value;
    }
    insets
}

fn edge_attribute(
    node: roxmltree::Node<'_, '_>,
    name: &str,
    side: &str,
    context: &LayoutContext<'_>,
) -> Option<i32> {
    let attribute = format!("{name}-{side}");
    int_attribute(node, &attribute).map(|value| scale_value(value, context.dpi.scale))
}

/// Shrinks `rect` by `insets` on each edge.
fn inset_rect(rect: LayerRect, insets: Insets) -> LayerRect {
    LayerRect {
        left: rect.left + insets.left,
        top: rect.top + insets.top,
        width: rect.width - insets.horizontal(),
        height: rect.height - insets.vertical(),
    }
}

/// Draws a checkbox or a radio button: its state image, its click region, and
/// the text the layout places beside that image.
///
/// The flow and the absolute path both need this. A checkbox that was given
/// coordinates used to reach neither the image nor the click region, so it drew
/// as a caption that could not be toggled, which is what the shipped uninstall
/// page's keep-data box had become. A radio button shares the path and differs
/// only in which image its state picks.
fn render_toggle(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) -> Result<()> {
    let checked = toggle_checked(node, context.interaction);
    let image = if checked {
        node.attribute("checked-image")
    } else {
        node.attribute("unchecked-image")
    };
    let mut text_left = rect.left;
    if let Some(value) = image {
        let mut style = parse_image_style(value);
        if let Some(destination) = style.destination {
            text_left += scale_value(destination.left + destination.width + 8, context.dpi.scale);
            let logical_control_height = rect.height as f32 / context.dpi.scale;
            style.destination = Some(LayerRect {
                top: ((logical_control_height - destination.height as f32) / 2.0)
                    .round()
                    .max(0.0) as i32,
                ..destination
            });
        }
        push_styled_layer(context.files, &mut output.layers, style, rect, context.dpi)?;
    }
    push_action(
        node,
        rect,
        &mut output.actions,
        &mut output.focus_regions,
        context,
    );
    push_node_text(
        node,
        LayerRect {
            left: text_left,
            top: rect.top,
            width: (rect.left + rect.width - text_left).max(0),
            height: rect.height,
        },
        context,
        output,
    );
    Ok(())
}

pub(crate) fn render_flow_item(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) -> Result<()> {
    // A leaf control's own padding insets what it draws, but not its place in
    // the flow, which the parent already accounted for. Containers and `Box`
    // apply their own padding where they lay out their children.
    let rect = if flow_axis(node).is_none() && !node.has_tag_name("Box") {
        let inset = inset_rect(rect, insets_for_node(node, "padding", context));
        if inset.width <= 0 || inset.height <= 0 {
            return Ok(());
        }
        inset
    } else {
        rect
    };
    match node.tag_name().name() {
        "Checkbox" | "RadioButton" => render_toggle(node, rect, context, output)?,
        "Button" => {
            push_action(
                node,
                rect,
                &mut output.actions,
                &mut output.focus_regions,
                context,
            );
            push_hover_region(node, rect, context, &mut output.hover_regions);
            if let Some(value) = button_image(node, context.interaction, &context.fields) {
                push_styled_layer(
                    context.files,
                    &mut output.layers,
                    parse_image_style(value),
                    rect,
                    context.dpi,
                )?;
            }
            push_node_text(node, rect, context, output);
            if let Some(content) = node.children().find(|child| {
                child.has_tag_name("Content") && !is_hidden(*child, context.interaction)
            }) {
                render_flow(content, rect, FlowAxis::Horizontal, context, output)?;
            }
        }
        "Label" => {
            push_action(
                node,
                rect,
                &mut output.actions,
                &mut output.focus_regions,
                context,
            );
            push_hover_region(node, rect, context, &mut output.hover_regions);
            push_node_text(node, rect, context, output);
        }
        "Select" => {
            push_action(
                node,
                rect,
                &mut output.actions,
                &mut output.focus_regions,
                context,
            );
            push_hover_region(node, rect, context, &mut output.hover_regions);
            push_node_text(node, rect, context, output);
            render_select(node, rect, context, output)?;
        }
        "TextInput" => {
            push_node_text(node, rect, context, output);
            push_text_input(node, rect, context, output);
        }
        "ProgressBar" => render_progress_bar(node, rect, context, output)?,
        "Image" | "Icon" => {
            push_action(
                node,
                rect,
                &mut output.actions,
                &mut output.focus_regions,
                context,
            );
            push_hover_region(node, rect, context, &mut output.hover_regions);
            if let Some(source) = node.attribute("src") {
                push_styled_layer(
                    context.files,
                    &mut output.layers,
                    ImageStyle::plain(source),
                    rect,
                    context.dpi,
                )?;
            }
        }
        "Box" | "Divider" => render_box_contents(node, rect, context, output)?,
        _ => {
            if let Some(axis) = flow_axis(node) {
                render_flow(node, rect, axis, context, output)?;
            }
        }
    }
    Ok(())
}

fn render_box_contents(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) -> Result<()> {
    if let Some(background) = node.attribute("background") {
        // A box is a surface a page lays a control or a card onto, so it is
        // painted with the colour a scheme keeps for a control face.
        let background = context.colour(contrast::Role::Control, background);
        push_solid_layer(
            &mut output.layers,
            rect,
            &background,
            scale_value(
                int_attribute(node, "border-radius").unwrap_or(0),
                context.dpi.scale,
            ),
        )?;
    }
    push_node_border(node, rect, context, &mut output.layers)?;
    let padding = insets_for_node(node, "padding", context);
    let content = LayerRect {
        left: rect.left + padding.left,
        top: rect.top + padding.top,
        width: (rect.width - padding.horizontal()).max(0),
        height: (rect.height - padding.vertical()).max(0),
    };
    for child in node
        .children()
        .filter(|child| child.is_element() && !is_hidden(*child, context.interaction))
    {
        let width = size_attribute(child, "width", content.width, context).unwrap_or(0);
        let height = size_attribute(child, "height", content.height, context).unwrap_or(0);
        // Children without `position="absolute"` are centered, which is how the
        // example's single-child wrappers declare their content boxes.
        let (left, top) = if child.attribute("position") == Some("absolute") {
            (
                anchored_left(child, content.left, width, content.width, context),
                anchored_top(child, content.top, height, content.height, context),
            )
        } else {
            (
                content.left + (content.width - width) / 2,
                content.top + (content.height - height) / 2,
            )
        };
        if width <= 0 || height <= 0 {
            continue;
        }
        render_flow_item(
            child,
            LayerRect {
                left,
                top,
                width,
                height,
            },
            context,
            output,
        )?;
    }
    Ok(())
}

pub(crate) fn flow_widths(items: &[FlowItem], available_width: i32, gap: i32) -> Vec<i32> {
    let gap_width = gap * i32::try_from(items.len().saturating_sub(1)).unwrap_or(0);
    let fixed_width = items
        .iter()
        .filter_map(|item| item.fixed_width)
        .sum::<i32>();
    let available_for_items = (available_width - gap_width).max(0);
    if fixed_width > available_for_items {
        let overflow = fixed_width - available_for_items;
        let total_capacity = items
            .iter()
            .map(|item| {
                item.fixed_width
                    .map(|width| {
                        ((width - item.min_width).max(0) as f32 * item.flex_shrink.max(0.0)).round()
                            as i32
                    })
                    .unwrap_or(0)
            })
            .sum::<i32>();
        let last_shrinkable = items.iter().rposition(|item| {
            item.fixed_width.is_some_and(|width| width > item.min_width) && item.flex_shrink > 0.0
        });
        let mut reduced = 0;
        return items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let Some(width) = item.fixed_width else {
                    // A flexible item that overflows still keeps the basis it
                    // asked for; it simply gets no share of the free space.
                    return item.flex_basis;
                };
                let capacity = ((width - item.min_width).max(0) as f32 * item.flex_shrink.max(0.0))
                    .round() as i32;
                if capacity == 0 || total_capacity == 0 {
                    return width;
                }
                let reduction = if Some(index) == last_shrinkable {
                    (overflow - reduced).min(capacity)
                } else {
                    ((overflow as f32 * capacity as f32 / total_capacity as f32).round() as i32)
                        .min(capacity)
                        .min(overflow - reduced)
                };
                reduced += reduction;
                width - reduction
            })
            .collect();
    }
    // Basis sizes are reserved before free space is shared, which is what lets
    // `flex-basis` and `flex-grow` work together.
    let basis_total = items
        .iter()
        .filter(|item| item.fixed_width.is_none())
        .map(|item| item.flex_basis)
        .sum::<i32>();
    let remaining = available_for_items - fixed_width - basis_total;
    let total_flex = items
        .iter()
        .filter(|item| item.fixed_width.is_none())
        .map(|item| item.flex_grow.max(0.0))
        .sum::<f32>();
    let last_flexible = items
        .iter()
        .rposition(|item| item.fixed_width.is_none() && item.flex_grow > 0.0);
    let mut distributed = 0;
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            if let Some(width) = item.fixed_width {
                return width;
            }
            if total_flex <= 0.0 || item.flex_grow <= 0.0 {
                return item.flex_basis;
            }
            let share = if Some(index) == last_flexible {
                (remaining - distributed).max(0)
            } else {
                ((remaining as f32 * item.flex_grow / total_flex).round() as i32)
                    .min((remaining - distributed).max(0))
            };
            distributed += share;
            item.flex_basis + share
        })
        .collect()
}

/// Text a node draws from the layout itself.
///
/// A select is not read here: it shows one of its options, and which one
/// depends on what the user has picked, so `select_text` answers for it.
fn text_for_node(
    node: roxmltree::Node<'_, '_>,
    translations: &HashMap<String, String>,
) -> Option<(String, TextAlignment)> {
    let raw = match node.tag_name().name() {
        "Button" | "Checkbox" | "RadioButton" | "Label" => {
            node.attribute("text").or_else(|| node.attribute("value"))?
        }
        _ => return None,
    };
    Some((
        resolve_text(raw, translations),
        declared_text_alignment(node),
    ))
}

/// Text a layout writes, with an `@key` looked up in the locale table.
///
/// A key no language file holds stays as it was written, which is what makes a
/// missing translation visible instead of blank.
fn resolve_text(raw: &str, translations: &HashMap<String, String>) -> String {
    raw.strip_prefix('@')
        .and_then(|key| translations.get(key))
        .cloned()
        .unwrap_or_else(|| raw.to_string())
}

/// The alignment a text element asks for: `textalign` (or `text-align`), with a
/// button centring its own text unless it says otherwise.
fn declared_text_alignment(node: roxmltree::Node<'_, '_>) -> TextAlignment {
    match node
        .attribute("textalign")
        .or_else(|| node.attribute("text-align"))
    {
        Some("center") => TextAlignment::Center,
        Some("right") => TextAlignment::Right,
        _ if node.has_tag_name("Button") => TextAlignment::Center,
        _ => TextAlignment::Left,
    }
}

pub(crate) fn int_attribute(node: roxmltree::Node<'_, '_>, name: &str) -> Option<i32> {
    node.attribute(name)?.parse().ok()
}

fn float_attribute(node: roxmltree::Node<'_, '_>, name: &str) -> Option<f32> {
    node.attribute(name)?.parse().ok()
}

fn scaled_float_attribute(
    node: roxmltree::Node<'_, '_>,
    name: &str,
    default: f32,
    dpi: DpiContext,
) -> i32 {
    (float_attribute(node, name).unwrap_or(default) * dpi.scale).round() as i32
}

pub(crate) fn scale_value(value: i32, scale: f32) -> i32 {
    (value as f32 * scale).round() as i32
}
