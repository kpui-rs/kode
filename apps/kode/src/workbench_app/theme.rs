// @author kongweiguang
#![deny(unsafe_code)]

//! Compatibility bridge projecting `crate::theme::KodeThemeId` into `kpui::kit::ThemeColor`.

pub(crate) mod json_import;
pub(crate) mod plugin_palette;
pub(crate) mod system_theme;

pub(crate) use self::plugin_palette::{KodeThemeSlots, active_palette_for_state};

use kpui::kit::ThemeColor;
use kpui::prelude::{Color, Palette};

use crate::theme::KodeThemeId;
use crate::theme::compat_colors::compat_accent_tints;
#[cfg(test)]
use crate::theme::compat_colors::rgb;
use crate::theme::kode_theme_presets::kode_dark_tokens;
use crate::theme::kode_theme_presets_light::kode_light_tokens;
use crate::theme::kode_themes::KodeThemeTokens;

/// Projects any of the 12 built-in `KodeThemeId` variants into `ThemeColors`.
pub(crate) const fn theme_colors_for_preset(preset: KodeThemeId) -> ThemeColors {
    from_kode_tokens(preset.tokens())
}

/// Builds the 64-slot `Palette` for any of the 12 built-in `KodeThemeId` variants.
pub(crate) fn palette_for_preset(preset: KodeThemeId) -> Palette {
    preset.build_palette().to_kpui_theme_color().to_palette()
}

/// Runtime-selectable workbench appearance polarity. Unknown values fall back to Dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum UiTheme {
    #[default]
    Dark,
    Light,
}

impl UiTheme {
    /// Returns the stable route and persistence representation.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::Dark => 0,
            Self::Light => 1,
        }
    }

    /// Decodes a route value without panicking on future or corrupted input.
    pub(crate) const fn from_raw(raw: u64) -> Self {
        match raw {
            1 => Self::Light,
            _ => Self::Dark,
        }
    }

    /// Maps this polarity to its canonical built-in Kode theme preset.
    pub(crate) const fn preset(self) -> KodeThemeId {
        match self {
            Self::Dark => KodeThemeId::KodeDark,
            Self::Light => KodeThemeId::KodeLight,
        }
    }

    /// Returns the complete token table derived from the canonical Kode v5 preset.
    pub(crate) const fn colors(self) -> ThemeColors {
        match self {
            Self::Dark => DARK,
            Self::Light => LIGHT,
        }
    }

    /// Returns the canonical 64-slot `kpui::kit::ThemeColor` table for this appearance.
    #[allow(dead_code, reason = "Retained theme helper after D6 moved initial palette read to palette_for_preset")]
    pub(crate) fn theme_color(self) -> ThemeColor {
        self.preset().build_palette().to_kpui_theme_color()
    }

    /// Builds the runtime palette strictly from `kpui::kit::ThemeColor` slots `0..64`.
    #[allow(dead_code, reason = "Retained theme helper after D6 moved initial palette read to palette_for_preset")]
    pub(crate) fn palette(self) -> Palette {
        self.theme_color().to_palette()
    }
}

/// Color facade backed by the single-source `crate::theme` Kode v5 preset tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ThemeColors {
    pub(crate) frame: Color,
    pub(crate) dock: Color,
    pub(crate) card: Color,
    pub(crate) card_elevated: Color,
    pub(crate) active_line: Color,
    /// Neutral focused list-row selection (rectangular, never an accent pill).
    pub(crate) active_row: Color,
    /// Softer neutral list selection used when focus leaves the list.
    pub(crate) list_selected_unfocused: Color,
    /// Weakest neutral list hover step, below unfocused selection.
    pub(crate) list_hover: Color,
    pub(crate) hover_row: Color,
    pub(crate) active_surface: Color,
    pub(crate) stripe_active_bg: Color,
    pub(crate) stripe_active_hover: Color,
    pub(crate) stripe_active_fg: Color,
    pub(crate) popup: Color,
    pub(crate) popup_border: Color,
    pub(crate) input_bg: Color,
    pub(crate) input_border: Color,
    pub(crate) border_hover: Color,
    pub(crate) divider: Color,
    pub(crate) text_body: Color,
    pub(crate) text_muted: Color,
    pub(crate) text_dim: Color,
    pub(crate) gutter_dim: Color,
    pub(crate) gutter_active: Color,
    pub(crate) accent: Color,
    pub(crate) accent_fill: Color,
    pub(crate) accent_hover: Color,
    pub(crate) accent_active: Color,
    pub(crate) accent_soft: Color,
    pub(crate) selection_bg: Color,
    pub(crate) selection_fg: Color,
    pub(crate) syn_comment: Color,
    pub(crate) syn_keyword: Color,
    pub(crate) syn_type: Color,
    pub(crate) syn_fn: Color,
    pub(crate) syn_string: Color,
    pub(crate) syn_num: Color,
    /// Tag ink projected from the `SyntaxPalette.attr` slot; annotations stay body-colored.
    pub(crate) syn_tag: Color,
    pub(crate) err: Color,
    pub(crate) warn: Color,
    pub(crate) git_a: Color,
    pub(crate) git_m: Color,
    pub(crate) git_d: Color,
    pub(crate) danger_bg: Color,
    pub(crate) close_hover: Color,
    pub(crate) tab_underline: Color,
    pub(crate) switch_off: Color,
    pub(crate) switch_on: Color,
    pub(crate) project_badges: [(Color, Color); 8],
}

/// Projects raw canonical Kode v5 tokens into the flat compatibility `ThemeColors` view.
const fn from_kode_tokens(t: KodeThemeTokens) -> ThemeColors {
    let tints = compat_accent_tints(t);
    ThemeColors {
        frame: t.frame,
        dock: t.chrome,
        card: t.card,
        card_elevated: t.popup,
        active_line: t.caret_row,
        active_row: t.list_selected_focused,
        list_selected_unfocused: t.list_selected_unfocused,
        list_hover: t.list_hover,
        hover_row: t.list_hover,
        active_surface: tints.active_surface,
        stripe_active_bg: t.stripe_active_bg,
        stripe_active_hover: t.stripe_active_hover,
        stripe_active_fg: t.text,
        popup: t.popup,
        popup_border: t.border,
        input_bg: t.input_bg,
        input_border: t.border,
        border_hover: t.accent,
        divider: t.divider,
        text_body: t.text,
        text_muted: t.muted,
        text_dim: t.dim,
        gutter_dim: t.gutter_idle,
        gutter_active: t.gutter_cur,
        accent: t.accent,
        accent_fill: t.accent_fill,
        accent_hover: tints.accent_hover,
        accent_active: tints.accent_active,
        accent_soft: tints.accent_soft,
        selection_bg: t.selected,
        selection_fg: t.ident,
        syn_comment: t.syntax.cmt,
        syn_keyword: t.syntax.kw,
        syn_type: t.syntax.ty,
        syn_fn: t.syntax.fn_name,
        syn_string: t.syntax.str_lit,
        syn_num: t.syntax.num,
        // The canonical JSONC `attr` slot now carries tag ink after annotations moved to body.
        syn_tag: t.syntax.attr,
        err: t.error,
        warn: t.warning,
        git_a: t.git_add,
        git_m: t.git_mod,
        git_d: t.git_del,
        danger_bg: t.close_hover,
        close_hover: t.close_hover,
        tab_underline: t.tab_underline,
        switch_off: t.border,
        switch_on: t.accent_fill,
        project_badges: if t.dark {
            crate::theme::project_badges::DARK
        } else {
            crate::theme::project_badges::LIGHT
        },
    }
}

/// Flagship `Kode Dark` tokens projected from `crate::theme::kode_theme_presets`.
pub(crate) const DARK: ThemeColors = from_kode_tokens(kode_dark_tokens());

/// Flagship `Kode Light` tokens projected from `crate::theme::kode_theme_presets`.
pub(crate) const LIGHT: ThemeColors = from_kode_tokens(kode_light_tokens());

#[cfg(test)]
mod tests {
    use super::*;

    /// Keeps active stripe surfaces neutral and their ink readable in every built-in preset.
    #[test]
    fn stripe_active_tokens_keep_neutral_surface_and_accessible_ink() {
        assert_eq!(DARK.stripe_active_bg, rgb(0x45, 0x47, 0x4C));
        assert_eq!(DARK.stripe_active_hover, rgb(0x51, 0x53, 0x59));
        assert_eq!(LIGHT.stripe_active_bg, rgb(0xDD, 0xE0, 0xE6));
        assert_eq!(LIGHT.stripe_active_hover, rgb(0xD1, 0xD5, 0xDD));

        for preset in KodeThemeId::ALL {
            let colors = theme_colors_for_preset(preset);
            assert!(
                contrast_ratio(colors.stripe_active_fg, colors.stripe_active_bg) >= 4.5,
                "stripe foreground lacks contrast in {preset:?}"
            );
        }
    }

    /// Enforces WCAG AA (>= 4.5:1) readability on dock/terminal tabs and core surfaces
    /// across all 8 built-in themes so light active terminal tabs never vanish.
    #[test]
    fn all_builtin_themes_meet_wcag_aa_contrast_on_tabs_and_surfaces() {
        for preset in KodeThemeId::ALL {
            let c = theme_colors_for_preset(preset);
            let pairs = [
                ("active_tab_vs_dock", c.text_body, c.dock),
                ("inactive_tab_vs_dock", c.text_muted, c.dock),
                ("body_vs_card", c.text_body, c.card),
                ("body_vs_popup", c.text_body, c.popup),
                ("muted_vs_card", c.text_muted, c.card),
            ];
            for (name, fg, bg) in pairs {
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{preset:?} {name} contrast {ratio:.2}:1 is below WCAG AA 4.5:1"
                );
            }
        }
    }

    /// Computes WCAG contrast from opaque sRGB foreground and background colors.
    fn contrast_ratio(foreground: Color, background: Color) -> f32 {
        let fg = relative_luminance(foreground);
        let bg = relative_luminance(background);
        (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05)
    }

    /// Converts an opaque sRGB color to relative luminance for contrast assertions.
    fn relative_luminance(color: Color) -> f32 {
        let [red, green, blue, _] = color.to_rgba8_premul();
        let linear = |channel: u8| {
            let srgb = f32::from(channel) / 255.0;
            if srgb <= 0.04045 {
                srgb / 12.92
            } else {
                ((srgb + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
    }

    #[test]
    fn dark_and_light_tokens_match_canonical_kode_v5_ssot() {
        assert_eq!(DARK.frame, rgb(0x31, 0x32, 0x33));
        assert_eq!(DARK.dock, rgb(0x32, 0x33, 0x33));
        assert_eq!(DARK.card, rgb(0x29, 0x2A, 0x30));
        assert_eq!(DARK.active_row, rgb(0x45, 0x47, 0x4C));
        assert_eq!(DARK.list_selected_unfocused, rgb(0x3B, 0x3D, 0x41));
        assert_eq!(DARK.list_hover, rgb(0x36, 0x37, 0x3B));
        assert_eq!(DARK.selection_bg, rgb(0x2D, 0x45, 0x68));
        assert_eq!(DARK.close_hover, rgb(0xFC, 0x47, 0x41));
        assert_eq!(LIGHT.frame, rgb(0xEA, 0xEB, 0xEF));
        assert_eq!(LIGHT.dock, rgb(0xF4, 0xF5, 0xF7));
        assert_eq!(LIGHT.card, rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(LIGHT.active_row, rgb(0xD4, 0xE0, 0xF5));
        assert_ne!(DARK.active_row, DARK.selection_bg);
        assert_ne!(LIGHT.active_row, LIGHT.selection_bg);
        assert_ne!(DARK, LIGHT);
        assert_ne!(UiTheme::Dark.palette(), UiTheme::Light.palette());
    }

    /// Keeps every dark and light project badge foreground above the readable contrast threshold.
    #[test]
    fn every_project_badge_palette_pair_has_readable_contrast() {
        for preset in KodeThemeId::ALL {
            let colors = theme_colors_for_preset(preset);
            for (background, foreground) in colors.project_badges {
                assert!(contrast_ratio(foreground, background) >= 4.5);
            }
        }
    }

    #[test]
    fn every_runtime_palette_populates_all_64_theme_color_slots() {
        for theme in [UiTheme::Dark, UiTheme::Light] {
            let palette = theme.palette();
            let tc = theme.theme_color();
            for slot in 0..64_u16 {
                let id = kpui::kit::ThemeTokenId(slot);
                assert_eq!(palette.get(id), tc.slot(id));
            }
        }
    }

    /// Guards E0-011 at the emission boundary: Markdown H1 must use the theme heading token.
    #[test]
    fn markdown_preview_heading_uses_theme_heading_token() {
        let source = include_str!("emit/preview/markdown.rs");
        assert!(
            source.contains("preview_styles.heading1"),
            "Markdown H1 must use the theme-derived wrapping heading style"
        );
        assert!(
            !source.contains("styles.text.white"),
            "Markdown H1 must never reuse the literal on-accent white style"
        );
        let styles_src = include_str!("chrome/layout/preview_styles.rs");
        assert!(
            styles_src.contains("heading1: wrapped_text(setup, colors.text_body")
                || (styles_src.contains("let fg = colors.text_body;")
                    && styles_src.contains("heading1: wrapped(setup, fg,")),
            "preview_styles::heading1 must derive from colors.text_body"
        );
        assert!(
            !styles_src.contains("Color::WHITE"),
            "preview_styles must never hardcode literal white"
        );
    }

    /// Ensures legacy custom JSONC themes that omit the new list-selection keys still load cleanly.
    #[test]
    fn legacy_custom_theme_without_list_keys_inherits_base_list_steps() {
        let dark = KodeThemeId::KodeDark.build_palette();
        let legacy_dark = r##"{
          "name": "Legacy Dark",
          "base": "kode-dark",
          "colors": { "card": "#20222A", "chrome": "#2A2B2D" },
        }"##;
        let parsed = crate::theme::parse_custom_theme_jsonc(legacy_dark, &dark)
            .unwrap_or_else(|e| panic!("legacy dark JSONC failed: {e}"));
        assert!(
            parsed.warnings.is_empty(),
            "unexpected warnings: {:?}",
            parsed.warnings
        );
        assert_eq!(
            parsed.palette.raw.card,
            Color::from_rgba8_unpremultiplied(0x20, 0x22, 0x2A, 255)
        );
        assert_eq!(
            parsed.palette.raw.list_selected_focused,
            dark.raw.list_selected_focused
        );
        assert_eq!(
            parsed.palette.raw.list_selected_unfocused,
            dark.raw.list_selected_unfocused
        );
        assert_eq!(parsed.palette.raw.list_hover, dark.raw.list_hover);

        let light = KodeThemeId::KodeLight.build_palette();
        let legacy_light =
            r##"{ "name": "Legacy Light", "dark": false, "colors": { "card": "#FAFAFA" } }"##;
        let parsed_light = crate::theme::parse_custom_theme_jsonc(legacy_light, &light)
            .unwrap_or_else(|e| panic!("legacy light JSONC failed: {e}"));
        assert!(
            parsed_light.warnings.is_empty(),
            "unexpected warnings: {:?}",
            parsed_light.warnings
        );
        assert_eq!(
            parsed_light.palette.raw.list_selected_focused,
            light.raw.list_selected_focused
        );
        assert_eq!(parsed_light.palette.raw.list_hover, light.raw.list_hover);
    }

    /// Repeats theme switches across all 12 variants and proves no stale colors survive.
    #[test]
    fn twenty_theme_switches_leave_zero_stale_colors() {
        let mut manager = crate::theme::ThemeManager::new(KodeThemeId::KodeDark);
        let initial_rev = manager.revision();
        let mut switches = 0_u64;
        for _round in 0..20 {
            for id in KodeThemeId::ALL {
                manager.select_builtin(id);
                switches += 1;
                assert_eq!(
                    manager.active().as_ref(),
                    &id.build_palette(),
                    "stale palette after switching to {}",
                    id.variant_name()
                );
                assert_eq!(manager.revision(), initial_rev + switches);
            }
        }
        // Final switch must leave Kode Dark bit-for-bit identical to a fresh build.
        manager.select_builtin(KodeThemeId::KodeDark);
        assert_eq!(
            manager.active().as_ref(),
            &KodeThemeId::KodeDark.build_palette()
        );
    }
}
