// @author kongweiguang
#![deny(unsafe_code)]

//! Comprehensive Light-mode WCAG AA contrast audit tests across all 6 built-in Light themes.
//!
//! Covers Side-by-Side Diff (`>>`, `☐`/`☑`, line/moved tints), inline merge conflict bands,
//! editor link accent ink (`syntax.markdown_link()`), Git Log context menu rows, and Reset
//! Current Branch modal states.

use kpui::kit::contrast_ratio;
use kpui::prelude::Color;

use super::KodeThemeId;
use crate::workbench_app::theme::theme_colors_for_preset;

/// Matches `emit::diff::overview_marks::MOVED_FILL_LIGHT` (`#EAE2F8`).
const MOVED_FILL_LIGHT: Color = Color::from_rgba8_unpremultiplied(0xEA, 0xE2, 0xF8, 0xFF);

/// Alpha-composites straight `fg` at byte `alpha` (`0..=255`) over opaque `bg`.
fn composite_over(fg: Color, alpha: u8, bg: Color) -> Color {
    let a = f32::from(alpha) / 255.0;
    let [fr, fg_c, fb, _] = fg.to_rgba8_premul();
    let [br, bg_c, bb, _] = bg.to_rgba8_premul();
    let blend = |f: u8, b: u8| -> u8 {
        (f32::from(f) * a + f32::from(b) * (1.0 - a))
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color::from_rgba8_unpremultiplied(blend(fr, br), blend(fg_c, bg_c), blend(fb, bb), 255)
}

/// Checks `fg` against `bg` and panics with an actionable diagnostic when below `min_ratio`.
fn assert_wcag(theme: &str, label: &str, fg: Color, bg: Color, min_ratio: f32) {
    let ratio = contrast_ratio(fg, bg);
    assert!(
        ratio >= min_ratio,
        "{theme}: {label} contrast {ratio:.2}:1 < {min_ratio:.1}:1"
    );
}

/// Verifies all 6 Light themes meet WCAG AA on Side-by-Side Diff bands, inline merge conflict
/// tints (`diff_half_pane_{add,del,mod}`), moved rows, and `DiffShade::line` ramps.
#[test]
fn all_six_light_themes_meet_wcag_aa_on_diff_and_conflict_bands() {
    let light_themes = KodeThemeId::for_polarity(false);
    assert_eq!(light_themes.len(), 6);

    for id in light_themes {
        let name = id.variant_name();
        let palette = id.build_palette();
        let raw = palette.raw;
        let card = raw.card;

        // Match exact runtime alphas from `chrome/layout/git_diff.rs` (reused by `conflict_bar`).
        let add_bg = composite_over(raw.git_add, 34, card);
        let del_bg = composite_over(raw.git_del, 34, card);
        let mod_bg = composite_over(raw.git_mod, 28, card);
        let moved_bg = composite_over(MOVED_FILL_LIGHT, (0.78_f32 * 255.0).round() as u8, card);

        let surfaces = [
            ("card", card),
            ("caret_row", raw.caret_row),
            ("add_bg", add_bg),
            ("del_bg", del_bg),
            ("mod_bg", mod_bg),
            ("moved_bg", moved_bg),
            ("diff_shade_add", palette.diff_add.line),
            ("diff_shade_del", palette.diff_del.line),
            ("diff_shade_mod", palette.diff_mod.line),
        ];

        let syntax_slots = [
            ("kw", raw.syntax.kw),
            ("str", raw.syntax.str_lit),
            ("ty", raw.syntax.ty),
            ("field", raw.syntax.field),
            ("iface", raw.syntax.iface),
            ("fn", raw.syntax.fn_name),
            ("num", raw.syntax.num),
            ("const", raw.syntax.const_val),
            ("attr", raw.syntax.attr),
            ("builtin", raw.syntax.builtin),
            ("macro", raw.syntax.macro_name),
            ("cmt", raw.syntax.cmt),
        ];

        for (bg_name, bg) in surfaces {
            assert_wcag(name, &format!("text/{bg_name}"), raw.text, bg, 4.5);
            assert_wcag(name, &format!("muted/{bg_name}"), raw.muted, bg, 4.5);
            assert_wcag(name, &format!("dim/{bg_name}"), raw.dim, bg, 4.5);
            assert_wcag(name, &format!("gutter_idle/{bg_name}"), raw.gutter_idle, bg, 4.5);
            for (slot, fg) in syntax_slots {
                assert_wcag(name, &format!("syntax.{slot}/{bg_name}"), fg, bg, 4.5);
            }
        }
    }
}

/// Verifies Side-by-Side Diff `>>` arrows and `☐`/`☑` staging checkboxes pass WCAG AA
/// (controls `>= 3.0:1`, checkmarks/text `>= 4.5:1`) across all 6 Light themes and diff bands.
#[test]
fn all_six_light_themes_meet_wcag_on_diff_arrows_and_checkboxes() {
    for id in KodeThemeId::for_polarity(false) {
        let name = id.variant_name();
        let colors = theme_colors_for_preset(id);
        let arrow_fg = colors.text_body;
        let (checked_fill, hunk_cb_border, check_fg) =
            (colors.accent_fill, colors.text_body, Color::WHITE);
        let bands = [
            ("card", colors.card),
            ("add_bg", composite_over(colors.git_a, 34, colors.card)),
            ("del_bg", composite_over(colors.git_d, 34, colors.card)),
            ("mod_bg", composite_over(colors.git_m, 28, colors.card)),
        ];

        assert_wcag(name, "checked_checkmark/accent_fill", check_fg, checked_fill, 4.5);
        for (bg_name, bg) in bands {
            assert_wcag(name, &format!("hunk_arrow/{bg_name}"), arrow_fg, bg, 4.5);
            assert_wcag(name, &format!("hunk_cb_border/{bg_name}"), hunk_cb_border, bg, 3.0);
            assert_wcag(name, &format!("checked_fill/{bg_name}"), checked_fill, bg, 3.0);
            assert_wcag(name, &format!("inline_cb_border/{bg_name}"), colors.text_muted, bg, 3.0);
            let readonly_border = composite_over(
                colors.text_muted,
                (0.78_f32 * 255.0).round() as u8,
                bg,
            );
            assert_wcag(name, &format!("readonly_cb_border/{bg_name}"), readonly_border, bg, 3.0);
        }
    }
}

/// Verifies `Ctrl+Hover` / Markdown link accent ink (`colors.accent` bound to
/// `syntax.markdown_link()`) passes `>= 4.5:1` over editor canvas, active line, and selection.
#[test]
fn all_six_light_themes_meet_wcag_aa_on_editor_link_ink() {
    for id in KodeThemeId::for_polarity(false) {
        let name = id.variant_name();
        let raw = id.tokens();
        assert_wcag(name, "link_accent/card", raw.accent, raw.card, 4.5);
        assert_wcag(name, "link_accent/caret_row", raw.accent, raw.caret_row, 4.5);
        assert_wcag(name, "link_accent/selected", raw.accent, raw.selected, 4.5);
    }
}

/// Verifies Git Log 13-item context menu and Reset Current Branch modal (`Soft`/`Mixed`/`Hard`/
/// `Keep`) labels, shortcuts, descriptions, radio indicators, warning boxes, and buttons pass
/// WCAG AA across all 6 Light themes in both resting and hovered states.
#[test]
fn all_six_light_themes_meet_wcag_aa_on_git_log_menu_and_reset_modal() {
    for id in KodeThemeId::for_polarity(false) {
        let name = id.variant_name();
        let raw = id.tokens();
        let surfaces = [
            ("popup", raw.popup),
            ("card", raw.card),
            ("list_selected_focused", raw.list_selected_focused),
            ("list_hover", raw.list_hover),
        ];

        for (bg_name, bg) in surfaces {
            assert_wcag(name, &format!("menu_or_modal_text/{bg_name}"), raw.text, bg, 4.5);
            assert_wcag(name, &format!("menu_icon_or_summary/{bg_name}"), raw.muted, bg, 4.5);
            assert_wcag(name, &format!("shortcut_or_desc/{bg_name}"), raw.dim, bg, 4.5);
            assert_wcag(name, &format!("radio_selected_accent/{bg_name}"), raw.accent, bg, 4.5);
            assert_wcag(name, &format!("reset_hard_error/{bg_name}"), raw.error, bg, 4.5);
            assert_wcag(name, &format!("reset_hard_warning/{bg_name}"), raw.warning, bg, 4.5);
        }

        // Primary confirm button (`Soft`/`Mixed`/`Keep`) keeps white ink readable on `accent_fill`.
        assert_wcag(name, "reset_primary_btn_white/accent_fill", Color::WHITE, raw.accent_fill, 4.5);
        // Destructive menu separator stays distinct from the popup canvas without overpowering rows.
        assert_wcag(name, "menu_separator/popup", raw.divider, raw.popup, 1.25);
    }
}
