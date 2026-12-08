//! Win32 GDI/WIC rendering, image layer construction, color/style parsing,
//! and text layout/measurement for the installer and uninstaller runtime.

use crate::{
    DpiContext, LayoutContext, LayoutOutput, LiveRegion, LiveRegionKind, RuntimeUi, WindowAction,
    contrast, int_attribute, scale_value, shell,
};
use anyhow::{Context, Result};
use std::collections::HashMap;
use windows::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BitBlt,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_LEFT,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FW_BOLD, FW_NORMAL,
    GdiAlphaBlend, GetDC, GetTextExtentPoint32W, HDC, HFONT, IntersectClipRect, OUT_DEFAULT_PRECIS,
    ReleaseDC, RestoreDC, SRCCOPY, SaveDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, IWICPalette,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::w;

pub(crate) struct NativeImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
}

pub(crate) struct ImageLayer {
    pub(crate) image: NativeImage,
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
    /// Region of `image` to draw. `None` draws the whole image; a progress bar
    /// fills by shrinking this region.
    pub(crate) source: Option<LayerRect>,
    pub(crate) alpha: u8,
    /// View the layer is cut to, for content inside a scrollable container.
    /// `None` draws the layer wherever it was placed.
    pub(crate) clip: Option<LayerRect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LayerRect {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
}

impl LayerRect {
    pub(crate) fn right(self) -> i32 {
        self.left + self.width
    }

    pub(crate) fn bottom(self) -> i32 {
        self.top + self.height
    }

    /// Whether a point falls inside, with the trailing edges excluded the way a
    /// hit region is.
    pub(crate) fn contains(self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right() && y >= self.top && y < self.bottom()
    }

    /// The part two rectangles share, or `None` when they do not meet.
    pub(crate) fn intersect(self, other: LayerRect) -> Option<LayerRect> {
        let left = self.left.max(other.left);
        let top = self.top.max(other.top);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        (right > left && bottom > top).then(|| LayerRect {
            left,
            top,
            width: right - left,
            height: bottom - top,
        })
    }
}

pub(crate) struct TextLayer {
    pub(crate) runs: Vec<TextRun>,
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) font_size: i32,
    pub(crate) bold: bool,
    pub(crate) alignment: TextAlignment,
    pub(crate) wrap: bool,
    /// View the text is cut to, for content inside a scrollable container.
    pub(crate) clip: Option<LayerRect>,
}

pub(crate) struct TextRun {
    pub(crate) text: String,
    pub(crate) color: COLORREF,
    /// Repository URL a rendered Markdown link points at, when the run came
    /// from `[label](target)` markup. Clicking such a run opens the target.
    pub(crate) link: Option<String>,
}

#[derive(Clone, Copy)]
pub(crate) enum TextAlignment {
    Left,
    Center,
    Right,
}

/// A clickable span inside a text layer.
pub(crate) struct TextHit {
    pub(crate) action: WindowAction,
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

pub(crate) struct ImageStyle<'a> {
    pub(crate) source: &'a str,
    pub(crate) destination: Option<LayerRect>,
    pub(crate) alpha: u8,
}

impl ImageStyle<'_> {
    pub(crate) fn plain(source: &str) -> ImageStyle<'_> {
        ImageStyle {
            source,
            destination: None,
            alpha: 255,
        }
    }
}

/// Counts the lines `text` occupies when wrapped at `width`.
///
/// The runtime breaks between any two characters, so this counts the same way
/// and mixed CJK and Latin text measures the same here as when it is drawn.
pub(crate) fn wrapped_line_count(text: &str, font_size: i32, bold: bool, width: i32) -> i32 {
    let mut lines = 1;
    let mut line_width = 0;
    for character in text.chars() {
        if character == '\n' {
            lines += 1;
            line_width = 0;
            continue;
        }
        let measured = measure_layout_text_width(&character.to_string(), font_size, bold);
        if line_width > 0 && line_width + measured > width {
            lines += 1;
            line_width = 0;
        }
        line_width += measured;
    }
    lines
}

pub(crate) fn estimate_text_width(text: &str, font_size: i32) -> i32 {
    visible_text(text)
        .chars()
        .map(|character| {
            if character as u32 > 0x2e80 {
                font_size as f32
            } else {
                font_size as f32 * 0.55
            }
        })
        .sum::<f32>()
        .ceil() as i32
}

pub(crate) fn visible_text(text: &str) -> String {
    parse_text_runs(text, COLORREF(0), Some(COLORREF(0)))
        .into_iter()
        .map(|run| run.text)
        .collect()
}

pub(crate) fn measure_layout_text_width(text: &str, font_size: i32, bold: bool) -> i32 {
    let visible = visible_text(text);
    // SAFETY: Acquires the screen DC and a temporary font handle, restores the
    // previous font selection, and releases both handles before returning.
    unsafe {
        let dc = GetDC(None);
        if dc.is_invalid() {
            return estimate_text_width(&visible, font_size);
        }
        let font = create_ui_font(font_size, bold);
        if font.is_invalid() {
            let _ = ReleaseDC(None, dc);
            return estimate_text_width(&visible, font_size);
        }
        let previous = SelectObject(dc, font.into());
        let utf16: Vec<u16> = visible.encode_utf16().collect();
        let width = measure_text_width(dc, &utf16) + (font_size / 8).max(2);
        let _ = SelectObject(dc, previous);
        let _ = DeleteObject(font.into());
        let _ = ReleaseDC(None, dc);
        width
    }
}

pub(crate) fn parse_text_runs(
    text: &str,
    color: COLORREF,
    link_color: Option<COLORREF>,
) -> Vec<TextRun> {
    let Some(link_color) = link_color else {
        return vec![TextRun {
            text: text.to_string(),
            color,
            link: None,
        }];
    };
    let mut runs = Vec::new();
    let mut remaining = text;
    while let Some(open) = remaining.find('[') {
        let label_start = open + 1;
        let Some(label_end_relative) = remaining[label_start..].find("](") else {
            break;
        };
        let label_end = label_start + label_end_relative;
        let target_start = label_end + 2;
        let Some(target_end_relative) = remaining[target_start..].find(')') else {
            break;
        };
        let target_end = target_start + target_end_relative;
        if open > 0 {
            runs.push(TextRun {
                text: remaining[..open].to_string(),
                color,
                link: None,
            });
        }
        runs.push(TextRun {
            text: remaining[label_start..label_end].to_string(),
            color: link_color,
            link: Some(remaining[target_start..target_end].to_string()),
        });
        remaining = &remaining[target_end + 1..];
    }
    if !remaining.is_empty() {
        runs.push(TextRun {
            text: remaining.to_string(),
            color,
            link: None,
        });
    }
    if runs.is_empty() {
        runs.push(TextRun {
            text: text.to_string(),
            color,
            link: None,
        });
    }
    runs
}

pub(crate) fn parse_color(value: &str) -> COLORREF {
    let (_, red, green, blue) = parse_argb(value);
    COLORREF(red as u32 | ((green as u32) << 8) | ((blue as u32) << 16))
}

pub(crate) fn parse_argb(value: &str) -> (u8, u8, u8, u8) {
    let hex = value.trim_start_matches('#');
    let parsed = u32::from_str_radix(hex, 16).unwrap_or(0xFFFF_FFFF);
    match hex.len() {
        8 => (
            (parsed >> 24) as u8,
            (parsed >> 16) as u8,
            (parsed >> 8) as u8,
            parsed as u8,
        ),
        6 => (255, (parsed >> 16) as u8, (parsed >> 8) as u8, parsed as u8),
        _ => (255, 255, 255, 255),
    }
}

pub(crate) fn parse_image_style(value: &str) -> ImageStyle<'_> {
    let source = style_attribute(value, "file").unwrap_or(value);
    let destination = style_attribute(value, "dest").and_then(parse_style_rect);
    let alpha = style_attribute(value, "fade")
        .and_then(|raw| raw.parse::<u8>().ok())
        .unwrap_or(255);
    ImageStyle {
        source,
        destination,
        alpha,
    }
}

fn style_attribute<'a>(value: &'a str, name: &str) -> Option<&'a str> {
    let marker = format!("{name}='");
    let rest = value.split_once(&marker)?.1;
    rest.split_once('\'').map(|(attribute, _)| attribute)
}

fn parse_style_rect(value: &str) -> Option<LayerRect> {
    let mut values = value.split(',').map(|item| item.trim().parse::<i32>());
    let left = values.next()?.ok()?;
    let top = values.next()?.ok()?;
    let right = values.next()?.ok()?;
    let bottom = values.next()?.ok()?;
    if values.next().is_some() || right <= left || bottom <= top {
        return None;
    }
    Some(LayerRect {
        left,
        top,
        width: right - left,
        height: bottom - top,
    })
}

pub(crate) fn resolve_asset_path<'a>(
    files: &'a HashMap<String, Vec<u8>>,
    source: &str,
    use_2x: bool,
) -> Option<&'a str> {
    let (stem, extension) = match source.rsplit_once('.') {
        Some((stem, extension)) if !extension.contains(['/', '\\']) => (stem, Some(extension)),
        _ => (source, None),
    };
    let base_stem = stem.strip_suffix("@2x").unwrap_or(stem);
    let suffix = extension
        .map(|value| format!(".{value}"))
        .unwrap_or_default();
    let base = format!("{base_stem}{suffix}");
    let high_dpi = format!("{base_stem}@2x{suffix}");
    let preferred = if use_2x { &high_dpi } else { &base };
    let fallback = if use_2x { &base } else { &high_dpi };
    files
        .get_key_value(preferred)
        .or_else(|| files.get_key_value(fallback))
        .map(|(path, _)| path.as_str())
}

pub(crate) fn push_styled_layer(
    files: &HashMap<String, Vec<u8>>,
    layers: &mut Vec<ImageLayer>,
    style: ImageStyle<'_>,
    control_rect: LayerRect,
    dpi: DpiContext,
) -> Result<()> {
    let rect = if let Some(destination) = style.destination {
        LayerRect {
            left: control_rect.left + scale_value(destination.left, dpi.scale),
            top: control_rect.top + scale_value(destination.top, dpi.scale),
            width: scale_value(destination.width, dpi.scale),
            height: scale_value(destination.height, dpi.scale),
        }
    } else {
        control_rect
    };
    push_layer(files, layers, style.source, rect, dpi.use_2x, style.alpha)
}

pub(crate) fn push_solid_layer(
    layers: &mut Vec<ImageLayer>,
    rect: LayerRect,
    color: &str,
    radius: i32,
) -> Result<()> {
    let width = u32::try_from(rect.width).context("solid layer width must be positive")?;
    let height = u32::try_from(rect.height).context("solid layer height must be positive")?;
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .context("solid layer size overflow")?;
    let mut pixels = vec![
        0u8;
        pixel_count
            .checked_mul(4)
            .context("solid layer size overflow")?
    ];
    let (alpha, red, green, blue) = parse_argb(color);
    let premultiply = |component: u8| ((component as u16 * alpha as u16) / 255) as u8;
    let radius = radius.min(rect.width / 2).min(rect.height / 2).max(0);
    for y in 0..rect.height {
        for x in 0..rect.width {
            if !inside_rounded_rect(x, y, rect.width, rect.height, radius) {
                continue;
            }
            let offset = ((y as usize * width as usize) + x as usize) * 4;
            pixels[offset] = premultiply(blue);
            pixels[offset + 1] = premultiply(green);
            pixels[offset + 2] = premultiply(red);
            pixels[offset + 3] = alpha;
        }
    }
    layers.push(ImageLayer {
        image: NativeImage {
            width,
            height,
            pixels,
        },
        left: rect.left,
        top: rect.top,
        width: rect.width,
        height: rect.height,
        source: None,
        alpha: 255,
        clip: None,
    });
    Ok(())
}

/// Paints the outline a control declares, if it declares one.
///
/// Returned before any work when `border-color` is absent, so controls that do
/// not want an outline pay nothing for the feature.
pub(crate) fn push_node_border(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    layers: &mut Vec<ImageLayer>,
) -> Result<()> {
    let Some(color) = node.attribute("border-color") else {
        return Ok(());
    };
    let width = int_attribute(node, "border-width").unwrap_or(1);
    if width <= 0 {
        return Ok(());
    }
    let radius = scale_value(
        int_attribute(node, "border-radius").unwrap_or(0),
        context.dpi.scale,
    );
    let color = context.colour(contrast::Role::Line, color);
    push_border_layer(
        layers,
        rect,
        &color,
        scale_value(width, context.dpi.scale),
        radius,
    )
}

/// Draws a rounded-rectangle outline.
///
/// The ring is a solid layer whose pixels survive only between the outer and
/// the inner rounded rectangle, so it blends with the same code path as fills
/// and needs no extra drawing primitive.
pub(crate) fn push_border_layer(
    layers: &mut Vec<ImageLayer>,
    rect: LayerRect,
    color: &str,
    width: i32,
    radius: i32,
) -> Result<()> {
    let width = width.max(1).min(rect.width / 2).min(rect.height / 2);
    if width <= 0 || rect.width <= 0 || rect.height <= 0 {
        return Ok(());
    }
    let pixel_width = u32::try_from(rect.width).context("border width must be positive")?;
    let pixel_height = u32::try_from(rect.height).context("border height must be positive")?;
    let pixel_count = (pixel_width as usize)
        .checked_mul(pixel_height as usize)
        .context("border size overflow")?;
    let mut pixels = vec![0u8; pixel_count.checked_mul(4).context("border size overflow")?];
    let (alpha, red, green, blue) = parse_argb(color);
    let premultiply = |component: u8| ((component as u16 * alpha as u16) / 255) as u8;
    let outer_radius = radius.min(rect.width / 2).min(rect.height / 2).max(0);
    let inner_width = rect.width - width * 2;
    let inner_height = rect.height - width * 2;
    let inner_radius = (outer_radius - width).max(0);
    for y in 0..rect.height {
        for x in 0..rect.width {
            if !inside_rounded_rect(x, y, rect.width, rect.height, outer_radius) {
                continue;
            }
            // The inner rectangle is tested in its own coordinates, which is
            // why the bounds are checked before the corner test.
            let inner_x = x - width;
            let inner_y = y - width;
            if inner_width > 0
                && inner_height > 0
                && inner_x >= 0
                && inner_y >= 0
                && inner_x < inner_width
                && inner_y < inner_height
                && inside_rounded_rect(inner_x, inner_y, inner_width, inner_height, inner_radius)
            {
                continue;
            }
            let offset = ((y as usize * pixel_width as usize) + x as usize) * 4;
            pixels[offset] = premultiply(blue);
            pixels[offset + 1] = premultiply(green);
            pixels[offset + 2] = premultiply(red);
            pixels[offset + 3] = alpha;
        }
    }
    layers.push(ImageLayer {
        image: NativeImage {
            width: pixel_width,
            height: pixel_height,
            pixels,
        },
        left: rect.left,
        top: rect.top,
        width: rect.width,
        height: rect.height,
        source: None,
        alpha: 255,
        clip: None,
    });
    Ok(())
}

/// Paints the ring around the control the keyboard is on, if it has one.
///
/// The ring is drawn over the control's own rectangle, so it follows the layout
/// at any scale and needs no room of its own. It is dotted rather than solid
/// because a control can draw a border of its own, and a second solid line laid
/// over the first says nothing about where the keyboard is. Under a scheme it
/// takes the highlight colour, which is the one a user is sure to have picked to
/// be seen against their own background.
pub(crate) fn push_focus_ring(
    output: &mut LayoutOutput,
    page: roxmltree::Node<'_, '_>,
    context: &LayoutContext<'_>,
) -> Result<()> {
    let Some(focused) = context.interaction.focused_control.as_deref() else {
        return Ok(());
    };
    // The page is laid out again whenever the ring moves, so the regions on
    // screen are the ones this render just recorded: a control the new page does
    // not have leaves nothing to draw, which is what makes Tab a no-op there. A
    // control the page has switched off since the ring landed on it draws no ring
    // either, because the keyboard is not on a button that answers nothing.
    let rect = {
        let Some(region) = output
            .focus_regions
            .iter()
            .find(|region| region.enabled && region.id == focused)
        else {
            return Ok(());
        };
        LayerRect {
            left: region.left,
            top: region.top,
            width: region.right - region.left,
            height: region.bottom - region.top,
        }
    };
    push_focus_ring_layer(
        &mut output.layers,
        rect,
        &context.colour(contrast::Role::Highlight, &focus_ring_color(page, focused)),
    )
}

/// The colour of the ring: what the focused control asks for, then what the page
/// it sits on asks for, then the accent the wizard draws its focus with.
fn focus_ring_color(page: roxmltree::Node<'_, '_>, id: &str) -> String {
    // The accent a project gets when it names no colour of its own.
    const FOCUS_COLOR: &str = "#FF1F6FEB";

    page.document()
        .descendants()
        .find(|node| node.is_element() && node.attribute("id") == Some(id))
        .and_then(|control| control.attribute("focus-color"))
        .or_else(|| page.attribute("focus-color"))
        .unwrap_or(FOCUS_COLOR)
        .to_string()
}

/// Draws the dotted outline of the focus ring as one layer.
///
/// Every other pixel of every edge is left transparent, which is what makes a
/// one-pixel line read as a ring at any scale: the pixels are layout pixels, so
/// a display that scales the page scales the dots with it.
fn push_focus_ring_layer(layers: &mut Vec<ImageLayer>, rect: LayerRect, color: &str) -> Result<()> {
    if rect.width <= 0 || rect.height <= 0 {
        return Ok(());
    }
    let pixel_width = u32::try_from(rect.width).context("focus ring width must be positive")?;
    let pixel_height = u32::try_from(rect.height).context("focus ring height must be positive")?;
    let pixel_count = (pixel_width as usize)
        .checked_mul(pixel_height as usize)
        .context("focus ring size overflow")?;
    let mut pixels = vec![
        0u8;
        pixel_count
            .checked_mul(4)
            .context("focus ring size overflow")?
    ];
    let (alpha, red, green, blue) = parse_argb(color);
    let premultiply = |component: u8| ((component as u16 * alpha as u16) / 255) as u8;
    for y in 0..rect.height {
        for x in 0..rect.width {
            let dotted = if y == 0 || y == rect.height - 1 {
                x % 2 == 0
            } else if x == 0 || x == rect.width - 1 {
                y % 2 == 0
            } else {
                continue;
            };
            if !dotted {
                continue;
            }
            let offset = ((y as usize * pixel_width as usize) + x as usize) * 4;
            pixels[offset] = premultiply(blue);
            pixels[offset + 1] = premultiply(green);
            pixels[offset + 2] = premultiply(red);
            pixels[offset + 3] = alpha;
        }
    }
    layers.push(ImageLayer {
        image: NativeImage {
            width: pixel_width,
            height: pixel_height,
            pixels,
        },
        left: rect.left,
        top: rect.top,
        width: rect.width,
        height: rect.height,
        source: None,
        alpha: 255,
        clip: None,
    });
    Ok(())
}

/// Draws a progress bar: a rounded track, then the filled portion on top.
///
/// `bar-image` is authored as a single full-width sprite, so the filled part is
/// drawn by clipping the sprite to the completed share of the control.
pub(crate) fn render_progress_bar(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) -> Result<()> {
    let radius = scale_value(
        int_attribute(node, "border-radius").unwrap_or(0),
        context.dpi.scale,
    );
    if let Some(background) = node.attribute("background") {
        // The track is the control's own face; the part that is filled is the
        // project's artwork, which keeps the colours it was drawn with.
        let background = context.colour(contrast::Role::Control, background);
        push_solid_layer(&mut output.layers, rect, &background, radius)?;
    }
    let authored = int_attribute(node, "progress").unwrap_or(0).clamp(0, 100) as u8;
    let progress = context.interaction.progress_for(authored);
    // How far the task has come is what a client reads off this bar, and the
    // percentage is what it says: the bar itself is a sprite.
    output.live_regions.push(LiveRegion {
        kind: LiveRegionKind::Progress,
        field: None,
        text: progress.to_string(),
        left: rect.left,
        top: rect.top,
        right: rect.left + rect.width,
        bottom: rect.top + rect.height,
    });
    let filled = (rect.width as i64 * progress as i64 / 100) as i32;
    if filled <= 0 {
        return Ok(());
    }
    let Some(source) = node.attribute("bar-image") else {
        return Ok(());
    };
    let resolved = resolve_asset_path(context.files, source, context.dpi.use_2x)
        .with_context(|| format!("layout asset missing from native bundle: {source}"))?;
    let encoded = context
        .files
        .get(resolved)
        .expect("resolved asset path must exist");
    let image = decode_image(encoded)?;
    // Clip the sprite horizontally so the bar fills left to right.
    let source_width =
        ((image.width as i64 * progress as i64) / 100).clamp(1, image.width as i64) as i32;
    let source_height = image.height as i32;
    output.layers.push(ImageLayer {
        image,
        left: rect.left,
        top: rect.top,
        width: filled,
        height: rect.height,
        source: Some(LayerRect {
            left: 0,
            top: 0,
            width: source_width,
            height: source_height,
        }),
        alpha: 255,
        clip: None,
    });
    Ok(())
}

fn inside_rounded_rect(x: i32, y: i32, width: i32, height: i32, radius: i32) -> bool {
    if radius <= 0 {
        return true;
    }
    let center_x = if x < radius {
        radius
    } else if x >= width - radius {
        width - radius - 1
    } else {
        x
    };
    let center_y = if y < radius {
        radius
    } else if y >= height - radius {
        height - radius - 1
    } else {
        y
    };
    let delta_x = x - center_x;
    let delta_y = y - center_y;
    delta_x * delta_x + delta_y * delta_y <= radius * radius
}

pub(crate) fn push_layer(
    files: &HashMap<String, Vec<u8>>,
    layers: &mut Vec<ImageLayer>,
    source: &str,
    rect: LayerRect,
    use_2x: bool,
    alpha: u8,
) -> Result<()> {
    let resolved = resolve_asset_path(files, source, use_2x)
        .with_context(|| format!("layout asset missing from native bundle: {source}"))?;
    let encoded = files.get(resolved).expect("resolved asset path must exist");
    layers.push(ImageLayer {
        image: decode_image(encoded)?,
        left: rect.left,
        top: rect.top,
        width: rect.width,
        height: rect.height,
        source: None,
        alpha,
        clip: None,
    });
    Ok(())
}

pub(crate) fn decode_image(encoded: &[u8]) -> Result<NativeImage> {
    let _guard = shell::ComGuard::try_init_apartment()?;
    // SAFETY: COM apartment is initialized by _guard; WIC COM interfaces are
    // created and used on this thread, and CopyPixels writes into an allocated
    // width * height * 4 buffer with checked arithmetic.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(encoded)?;
        let decoder = factory.CreateDecoderFromStream(
            &stream,
            std::ptr::null(),
            WICDecodeMetadataCacheOnLoad,
        )?;
        let frame = decoder.GetFrame(0)?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut width = 0;
        let mut height = 0;
        converter.GetSize(&mut width, &mut height)?;
        let stride = width.checked_mul(4).context("bitmap stride overflow")?;
        let size = stride.checked_mul(height).context("bitmap size overflow")? as usize;
        let mut pixels = vec![0; size];
        converter.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
        Ok(NativeImage {
            width,
            height,
            pixels,
        })
    }
}

/// Paints the current runtime UI frame into `destination` via an off-screen backbuffer.
///
/// # Safety
/// `destination` must be a valid Win32 `HDC` for the lifetime of this call.
pub(crate) unsafe fn paint_ui_frame(destination: HDC, client: &RECT, ui: &RuntimeUi) {
    unsafe {
        let width = client.right - client.left;
        let height = client.bottom - client.top;
        let backbuffer = CreateCompatibleDC(Some(destination));
        if backbuffer.is_invalid() {
            draw_ui_frame(destination, ui);
            return;
        }
        let bitmap = CreateCompatibleBitmap(destination, width, height);
        if bitmap.is_invalid() {
            let _ = DeleteDC(backbuffer);
            draw_ui_frame(destination, ui);
            return;
        }
        let previous = SelectObject(backbuffer, bitmap.into());
        draw_ui_frame(backbuffer, ui);
        let _ = BitBlt(
            destination,
            0,
            0,
            width,
            height,
            Some(backbuffer),
            0,
            0,
            SRCCOPY,
        );
        let _ = SelectObject(backbuffer, previous);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(backbuffer);
    }
}

/// Runs `draw` with the device context cut to `clip`.
///
/// A scrollable container shows one window onto its children, and that window is
/// drawn rather than approximated: this cut is what keeps the part a user
/// scrolled past out of the frame.
unsafe fn with_clip(destination: HDC, clip: LayerRect, draw: impl FnOnce()) {
    unsafe {
        let saved = SaveDC(destination);
        let _ = IntersectClipRect(
            destination,
            clip.left,
            clip.top,
            clip.right(),
            clip.bottom(),
        );
        draw();
        if saved != 0 {
            let _ = RestoreDC(destination, saved);
        }
    }
}

unsafe fn draw_layers(destination: HDC, layers: &[ImageLayer]) {
    unsafe {
        for layer in layers {
            match layer.clip {
                Some(clip) => with_clip(destination, clip, || draw_layer(destination, layer)),
                None => draw_layer(destination, layer),
            }
        }
    }
}

unsafe fn draw_texts(destination: HDC, texts: &[TextLayer]) {
    unsafe {
        for text in texts {
            match text.clip {
                Some(clip) => with_clip(destination, clip, || draw_text(destination, text)),
                None => draw_text(destination, text),
            }
        }
    }
}

unsafe fn draw_ui_frame(destination: HDC, ui: &RuntimeUi) {
    unsafe {
        draw_layers(destination, &ui.layers);
        // Selection bands sit above the page art but under the glyphs they cover.
        draw_layers(destination, &ui.selection);
        draw_texts(destination, &ui.texts);
        draw_layers(destination, &ui.overlay_layers);
        draw_texts(destination, &ui.overlay_texts);
        if ui.caret_drawn
            && let Some(caret) = &ui.caret
        {
            draw_layers(destination, std::slice::from_ref(caret));
        }
    }
}

unsafe fn draw_text(destination: HDC, layer: &TextLayer) {
    unsafe {
        let font = create_ui_font(layer.font_size, layer.bold);
        if font.is_invalid() {
            return;
        }
        let previous = SelectObject(destination, font.into());
        let _ = SetBkMode(destination, TRANSPARENT);
        if layer.wrap {
            draw_wrapped_text(destination, layer);
        } else {
            draw_single_line_text(destination, layer);
        }
        let _ = SelectObject(destination, previous);
        let _ = DeleteObject(font.into());
    }
}

pub(crate) unsafe fn create_ui_font(font_size: i32, bold: bool) -> HFONT {
    unsafe {
        CreateFontW(
            -font_size,
            0,
            0,
            0,
            if bold {
                FW_BOLD.0 as i32
            } else {
                FW_NORMAL.0 as i32
            },
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32,
            w!("Microsoft YaHei"),
        )
    }
}

/// A run of glyphs measured but not yet placed on a wrapped line: colour, link
/// target, encoded text, and advance width.
type MeasuredRun = (COLORREF, Option<String>, Vec<u16>, i32);

/// One run positioned on screen. Drawing and hit testing both consume this, so
/// a click always lands on the run the user sees.
struct PositionedRun {
    pub(crate) color: COLORREF,
    text: Vec<u16>,
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
    pub(crate) link: Option<String>,
}

/// Lays out the runs of a text layer into screen positions.
///
/// A layer that wraps breaks at the layer width, one character at a time, which
/// is what mixed CJK and Latin text needs. A single-line layer keeps its runs on
/// one row and aligns the row inside the layer.
unsafe fn layout_text_runs(destination: HDC, layer: &TextLayer) -> Vec<PositionedRun> {
    unsafe {
        if layer.wrap {
            layout_wrapped_runs(destination, layer)
        } else {
            layout_single_line_runs(destination, layer)
        }
    }
}

unsafe fn layout_single_line_runs(destination: HDC, layer: &TextLayer) -> Vec<PositionedRun> {
    unsafe {
        let mut measured = Vec::with_capacity(layer.runs.len());
        let mut total_width = 0;
        for run in &layer.runs {
            let text: Vec<u16> = run.text.encode_utf16().collect();
            let width = measure_text_width(destination, &text);
            total_width += width;
            measured.push((run, text, width));
        }
        let mut left = match layer.alignment {
            TextAlignment::Left => layer.left,
            TextAlignment::Center => layer.left + (layer.width - total_width) / 2,
            TextAlignment::Right => layer.left + layer.width - total_width,
        };
        let mut positioned = Vec::with_capacity(measured.len());
        for (run, text, width) in measured {
            if left >= layer.left + layer.width {
                break;
            }
            let right = (left + width).min(layer.left + layer.width);
            positioned.push(PositionedRun {
                color: run.color,
                text,
                left,
                top: layer.top,
                right,
                bottom: layer.top + layer.height,
                link: run.link.clone(),
            });
            left += width;
        }
        positioned
    }
}

unsafe fn layout_wrapped_runs(destination: HDC, layer: &TextLayer) -> Vec<PositionedRun> {
    unsafe {
        let mut lines: Vec<Vec<MeasuredRun>> = vec![Vec::new()];
        let mut line_widths = vec![0i32];
        for run in &layer.runs {
            for character in run.text.chars() {
                if character == '\n' {
                    lines.push(Vec::new());
                    line_widths.push(0);
                    continue;
                }
                let text: Vec<u16> = character.to_string().encode_utf16().collect();
                let width = measure_text_width(destination, &text);
                let line_index = lines.len() - 1;
                if line_widths[line_index] + width > layer.width && !lines[line_index].is_empty() {
                    lines.push(Vec::new());
                    line_widths.push(0);
                }
                let line_index = lines.len() - 1;
                line_widths[line_index] += width;
                lines[line_index].push((run.color, run.link.clone(), text, width));
            }
        }
        let line_height = (layer.font_size * 3 / 2).max(layer.font_size);
        let total_height = line_height * i32::try_from(lines.len()).unwrap_or(1);
        let mut top = layer.top + (layer.height - total_height).max(0) / 2;
        let mut positioned = Vec::new();
        for (line, line_width) in lines.into_iter().zip(line_widths) {
            if top >= layer.top + layer.height {
                break;
            }
            let mut left = match layer.alignment {
                TextAlignment::Left => layer.left,
                TextAlignment::Center => layer.left + (layer.width - line_width) / 2,
                TextAlignment::Right => layer.left + layer.width - line_width,
            };
            for (color, link, text, width) in line {
                positioned.push(PositionedRun {
                    color,
                    text,
                    left,
                    top,
                    right: left + width,
                    bottom: (top + line_height).min(layer.top + layer.height),
                    link,
                });
                left += width;
            }
            top += line_height;
        }
        positioned
    }
}

/// Clickable spans of a text layer, in layer-rectangle coordinates.
///
/// Wrapped text lays a link out one glyph at a time, so neighbouring glyphs of
/// the same target are merged back into one region. That keeps the highlight
/// and the hit test aligned with the words the user sees.
pub(crate) unsafe fn text_layer_hits(layer: &TextLayer) -> Vec<TextHit> {
    unsafe {
        if !layer.runs.iter().any(|run| run.link.is_some()) {
            return Vec::new();
        }
        let dc = GetDC(None);
        if dc.is_invalid() {
            return Vec::new();
        }
        let font = create_ui_font(layer.font_size, layer.bold);
        let hits = if font.is_invalid() {
            Vec::new()
        } else {
            let previous = SelectObject(dc, font.into());
            let mut hits: Vec<TextHit> = Vec::new();
            for run in layout_text_runs(dc, layer) {
                let Some(target) = run.link else {
                    continue;
                };
                match hits.last_mut() {
                    // Same target, same line, touching boxes: extend the region.
                    Some(previous)
                        if previous.right == run.left
                            && previous.bottom == run.bottom
                            && matches!(&previous.action, WindowAction::OpenLink(previous_target) if *previous_target == target) =>
                    {
                        previous.right = run.right;
                    }
                    _ => hits.push(TextHit {
                        action: WindowAction::OpenLink(target),
                        left: run.left,
                        top: run.top,
                        right: run.right,
                        bottom: run.bottom,
                    }),
                }
            }
            let _ = SelectObject(dc, previous);
            hits
        };
        if !font.is_invalid() {
            let _ = DeleteObject(font.into());
        }
        let _ = ReleaseDC(None, dc);
        hits
    }
}

unsafe fn draw_single_line_text(destination: HDC, layer: &TextLayer) {
    unsafe {
        for run in layout_text_runs(destination, layer) {
            draw_positioned_run(destination, layer, &run);
        }
    }
}

unsafe fn draw_wrapped_text(destination: HDC, layer: &TextLayer) {
    unsafe {
        for run in layout_text_runs(destination, layer) {
            draw_positioned_run(destination, layer, &run);
        }
    }
}

unsafe fn draw_positioned_run(destination: HDC, layer: &TextLayer, run: &PositionedRun) {
    unsafe {
        // Nothing to draw, and nothing that may be handed to Windows: a run with no
        // characters is what an empty field draws, and the pointer an empty buffer
        // has is a dangling one, which `DrawTextW` dereferences on its way to laying
        // text out. That is a crash inside user32, and it is not a rare state: an
        // empty field is the one every field starts in and the one clearing it
        // leaves behind. The call is skipped rather than made with nothing.
        if run.text.is_empty() {
            return;
        }
        if run.left >= layer.left + layer.width {
            return;
        }
        let _ = SetTextColor(destination, run.color);
        let mut text = run.text.clone();
        let mut bounds = RECT {
            left: run.left,
            top: run.top,
            right: layer.left + layer.width,
            bottom: run.bottom,
        };
        let _ = DrawTextW(
            destination,
            &mut text,
            &mut bounds,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
}

pub(crate) unsafe fn measure_text_width(destination: HDC, text: &[u16]) -> i32 {
    unsafe {
        let mut size = SIZE::default();
        if GetTextExtentPoint32W(destination, text, &mut size).as_bool() {
            size.cx.max(0)
        } else {
            0
        }
    }
}

unsafe fn draw_layer(destination: HDC, layer: &ImageLayer) {
    unsafe {
        let source = CreateCompatibleDC(Some(destination));
        if source.is_invalid() {
            return;
        }
        let bitmap_info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: layer.image.width as i32,
                biHeight: -(layer.image.height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(
            Some(destination),
            &bitmap_info,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        ) else {
            let _ = DeleteDC(source);
            return;
        };
        let expected_len = (layer.image.width as usize)
            .saturating_mul(layer.image.height as usize)
            .saturating_mul(4);
        if bits.is_null() || expected_len == 0 || layer.image.pixels.len() != expected_len {
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(source);
            return;
        }
        // SAFETY: CreateDIBSection succeeded with a 32-bpp top-down DIB of
        // width * height * 4 bytes, bits is non-null, and pixels.len() matches.
        std::ptr::copy_nonoverlapping(layer.image.pixels.as_ptr(), bits.cast(), expected_len);
        let previous = SelectObject(source, bitmap.into());
        let (source_x, source_y, source_width, source_height) = match layer.source {
            Some(region) => (region.left, region.top, region.width, region.height),
            None => (0, 0, layer.image.width as i32, layer.image.height as i32),
        };
        let _ = GdiAlphaBlend(
            destination,
            layer.left,
            layer.top,
            layer.width,
            layer.height,
            source,
            source_x,
            source_y,
            source_width,
            source_height,
            BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: layer.alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            },
        );
        let _ = SelectObject(source, previous);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(source);
    }
}
