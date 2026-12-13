//! Shared `gpui-kit` accent palette helpers used by the GPUI wizard runtime.
//!
//! Kept platform-independent under `#[cfg(feature = "gpui-ui")]` so theme
//! derivation and contrast rules compile and can be unit-tested on non-Windows
//! hosts alongside Windows release builds.

use gpui_kit::component::theme::{Colorize, Theme};
use gpui_kit::{App, Hsla, rgb, white};

pub(crate) fn accent_foreground(accent_hex: u32) -> Hsla {
    let r = ((accent_hex >> 16) & 0xFF) as f32 / 255.0;
    let g = ((accent_hex >> 8) & 0xFF) as f32 / 255.0;
    let b = (accent_hex & 0xFF) as f32 / 255.0;
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if luminance > 0.78 {
        rgb(0x111827).into()
    } else {
        white()
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn apply_accent_theme(cx: &mut App, accent_hex: Option<u32>) {
    let Some(hex) = accent_hex else {
        return;
    };
    let primary: Hsla = rgb(hex).into();
    let hover = primary.darken(0.08);
    let active = primary.darken(0.16);
    let foreground = accent_foreground(hex);
    let link_hover = primary.lighten(0.12);
    // Use `Theme::update` rather than `Theme::global_mut` so `gpui-component`
    // reconciles `theme.tokens.*` (`tokens.primary`, `tokens.button_primary`,
    // `tokens.progress_bar`, etc.) with the edited palette colors.
    Theme::update(cx, |theme| {
        theme.colors.primary = primary;
        theme.colors.primary_hover = hover;
        theme.colors.primary_active = active;
        theme.colors.primary_foreground = foreground;
        theme.colors.button_primary = primary;
        theme.colors.button_primary_hover = hover;
        theme.colors.button_primary_active = active;
        theme.colors.button_primary_foreground = foreground;
        theme.colors.progress_bar = primary;
        theme.colors.ring = primary;
        theme.colors.link = primary;
        theme.colors.link_hover = link_hover;
        theme.colors.link_active = active;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_foreground_picks_white_for_brand_teal_and_dark_for_bright_yellow() {
        assert_eq!(accent_foreground(0x00C4B2), white());
        assert_eq!(accent_foreground(0x15C5CE), white());
        assert_eq!(accent_foreground(0x2563EB), white());
        assert_eq!(accent_foreground(0xFFF3B0), Hsla::from(rgb(0x111827)));
    }
}
