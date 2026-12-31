// @author kongweiguang
#![deny(unsafe_code)]

//! Pure indent-guide depth and column-ruler geometry helpers for editor rows.
//!
//! Keeps vertical guide computation decoupled from rendering so rulers and indent guides
//! align identically across ASCII, tabs, and `2×`-wide CJK monospace grids.

/// Default vertical ruler column (classic 80-column guide when `editor.rulers` is unset).
#[allow(
    dead_code,
    reason = "Consumed by editor row guides and live overlay tests"
)]
pub(crate) const DEFAULT_RULER_COLUMN: usize = 80;
/// Base gutter width fallback when `cell_width_px` is invalid or non-positive.
pub(crate) const GUTTER_BASE_WIDTH_PX: f32 = 61.0;
/// Fixed horizontal space reserved for fold chevron (`16px`), Git bar (`7px`), two `6px` gaps,
/// and right inset (`12px`) so line numbers never touch or crowd fold chevrons.
pub(crate) const GUTTER_CHROME_WIDTH_PX: f32 = 16.0 + 7.0 + 24.0;

/// Returns the fixed horizontal width reserved for the line-number digit column.
///
/// Computed once from `total_lines.max(1)` (minimum 3 digits) so every row `1..=total_lines`
/// occupies identical width and neither line numbers nor the blame gutter ever step horizontally
/// across digit boundaries such as `9 -> 10` or `99 -> 100`.
#[must_use]
pub(crate) fn line_number_col_width_px(total_lines: u64, cell_width_px: f32) -> f32 {
    if !cell_width_px.is_finite() || cell_width_px <= 0.0 {
        return GUTTER_BASE_WIDTH_PX - GUTTER_CHROME_WIDTH_PX;
    }
    let digits = decimal_digits(total_lines.max(1)).max(3) as f32;
    (digits * cell_width_px).ceil()
}

/// Returns the line-number gutter width for `total_lines` and the measured cell width.
///
/// Scales dynamically with `cell_width_px` for every digit bucket (minimum 3 digits) so larger
/// code fonts (`16px`–`24px`) never crowd or clip line numbers, while staying constant during
/// ordinary scrolling and caret movement within the same digit bucket.
#[must_use]
pub(crate) fn gutter_width_px(total_lines: u64, cell_width_px: f32) -> f32 {
    if !cell_width_px.is_finite() || cell_width_px <= 0.0 {
        return GUTTER_BASE_WIDTH_PX;
    }
    let digits = decimal_digits(total_lines.max(1)).max(3) as f32;
    (digits * cell_width_px + GUTTER_CHROME_WIDTH_PX).round()
}

fn decimal_digits(mut value: u64) -> usize {
    let mut digits = 1_usize;
    while value >= 10 {
        value /= 10;
        digits += 1;
    }
    digits
}

/// Computes 0-based indent-guide column positions for one editor line.
///
/// Tabs advance to the next multiple of `tab_size`; empty lines return no guides so the
/// caller can inherit surrounding block depth only when desired.
#[allow(
    dead_code,
    reason = "Consumed by editor guide overlay emission and tests"
)]
#[must_use]
pub(crate) fn compute_indent_guide_columns(line: &str, tab_size: usize) -> Vec<usize> {
    let step = tab_size.max(1);
    let mut cols = 0_usize;
    let mut has_content = false;
    for ch in line.chars() {
        match ch {
            ' ' => cols = cols.saturating_add(1),
            '\t' => cols = (cols / step + 1).saturating_mul(step),
            _ => {
                has_content = true;
                break;
            }
        }
    }
    if !has_content || cols < step {
        return Vec::new();
    }
    let levels = cols / step;
    (1..levels).map(|level| level * step).collect()
}

/// Returns whether a line's display width crosses or reaches the configured vertical ruler column.
#[allow(dead_code, reason = "Consumed by editor ruler indicator and tests")]
#[must_use]
pub(crate) fn exceeds_ruler_column(display_cols: usize, ruler_col: usize) -> bool {
    ruler_col > 0 && display_cols >= ruler_col
}

/// Computes per-row indent guides with active emphasis restricted to the enclosing scope.
#[must_use]
pub(crate) fn compute_visible_indent_guides(
    lines: &[&str],
    cursor_line_idx: usize,
    tab_spaces: usize,
) -> Vec<Vec<super::folding_minimap::IndentGuide>> {
    kode_editor::compute_indent_guides_with_active_scope(lines, cursor_line_idx, tab_spaces)
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|mark| super::folding_minimap::IndentGuide {
                    column: mark.column,
                    active: mark.active,
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indent_guide_columns_track_spaces_and_tabs() {
        assert_eq!(
            compute_indent_guide_columns("fn a() {}", 4),
            Vec::<usize>::new()
        );
        assert_eq!(
            compute_indent_guide_columns("    let x = 1;", 4),
            Vec::<usize>::new()
        );
        assert_eq!(
            compute_indent_guide_columns("        let y = 2;", 4),
            vec![4]
        );
        assert_eq!(compute_indent_guide_columns("\t\t\tinner()", 4), vec![4, 8]);
        assert_eq!(
            compute_indent_guide_columns("      six_spaces", 2),
            vec![2, 4]
        );
        assert_eq!(
            compute_indent_guide_columns("        ", 4),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn ruler_column_boundary_matches_expected_width() {
        assert!(!exceeds_ruler_column(79, DEFAULT_RULER_COLUMN));
        assert!(exceeds_ruler_column(80, DEFAULT_RULER_COLUMN));
        assert!(!exceeds_ruler_column(120, 0));
    }

    #[test]
    fn gutter_width_only_changes_on_digit_bucket_crossing() {
        // Stable within the 3-digit bucket and scales with cell_width_px across all font sizes.
        assert_eq!(gutter_width_px(1, 8.0), 3.0 * 8.0 + GUTTER_CHROME_WIDTH_PX);
        assert_eq!(gutter_width_px(999, 8.0), 3.0 * 8.0 + GUTTER_CHROME_WIDTH_PX);
        assert_eq!(gutter_width_px(1_000, 8.0), 4.0 * 8.0 + GUTTER_CHROME_WIDTH_PX);
        assert_eq!(gutter_width_px(9_999, 8.0), 4.0 * 8.0 + GUTTER_CHROME_WIDTH_PX);
        assert_eq!(gutter_width_px(10_000, 8.0), 5.0 * 8.0 + GUTTER_CHROME_WIDTH_PX);
        assert_eq!(gutter_width_px(100_000, 8.0), 6.0 * 8.0 + GUTTER_CHROME_WIDTH_PX);
        // Large fonts (e.g. 24px -> ~14px cell) expand proportionally instead of clipping.
        assert!(gutter_width_px(1_000, 14.0) > gutter_width_px(1_000, 8.0) + 20.0);
        // Invalid cell widths fall back to the base width instead of producing NaN.
        assert_eq!(gutter_width_px(10_000, f32::NAN), GUTTER_BASE_WIDTH_PX);
    }

    #[test]
    fn line_number_col_width_is_constant_across_digit_steps_and_fits_gutter_chrome() {
        for cell_w in [6.0_f32, 7.2, 7.8, 8.4, 9.6, 12.0, 14.5] {
            assert_eq!(
                line_number_col_width_px(1, cell_w),
                line_number_col_width_px(9, cell_w)
            );
            assert_eq!(
                line_number_col_width_px(9, cell_w),
                line_number_col_width_px(10, cell_w)
            );
            assert_eq!(
                line_number_col_width_px(10, cell_w),
                line_number_col_width_px(23, cell_w)
            );
            assert_eq!(
                line_number_col_width_px(23, cell_w),
                line_number_col_width_px(999, cell_w)
            );
            assert_eq!(
                line_number_col_width_px(1_000, cell_w),
                line_number_col_width_px(9_999, cell_w)
            );
            for lines in [1_u64, 9, 10, 23, 99, 100, 999, 1_000, 20_000, 1_000_000] {
                let col_w = line_number_col_width_px(lines, cell_w);
                let total = gutter_width_px(lines, cell_w);
                // Fixed right padding (4) + git (7) + fold (16) + 3 inter-slot gaps (18) = 45px.
                assert!(
                    total >= col_w + 45.0,
                    "lines={lines} cell_w={cell_w}: total={total} < col_w+45={}",
                    col_w + 45.0
                );
            }
        }
    }

    fn write_guide_bracket_fixture(tag: &str) -> (std::path::PathBuf, &'static str) {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-w51-{tag}-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let src = concat!(
            "fn demo() {\n",
            "    let a = \"}\";\n",
            "    /* } */\n",
            "    let b = 1;\n",
            "    let c = 2;\n",
            "    let d = 3;\n",
            "    let e = a;\n",
            "    let _ = (b, c, d, e);\n",
            "}\n",
        );
        std::fs::write(dir.join("main.rs"), src).unwrap_or_else(|e| panic!("write: {e}"));
        (dir, src)
    }

    #[test]
    fn ctrl_shift_m_jumps_matching_brackets_and_records_nav_history() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use kpui::platform::PlatformEvent;
        use kpui::prelude::WindowId;

        use crate::workbench_app::controller::KodeWorkbench;
        use crate::workbench_app::input::handle_platform_event;
        use crate::workbench_app::messages::WorkbenchState;
        use crate::workbench_app::shell_state::ActiveInput;

        const MOD_SHIFT: u16 = 1;
        const MOD_CONTROL: u16 = 2;
        const MOD_ALT: u16 = 4;
        let (dir, src) = write_guide_bracket_fixture("jump");
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        wb.open_file("main.rs").unwrap_or_else(|e| panic!("open: {e}"));
        let open_pos = src.find('{').unwrap_or(0) as u64;
        let close_pos = src.rfind('}').unwrap_or(0) as u64;
        wb.place_cursor_at_byte(open_pos, false);
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
        state.shell.active_input = ActiveInput::Editor;
        state.shell.w6.explorer_tree_focused = false;
        crate::workbench_app::input::tabs::nav::reset_nav_order_for_test();

        let key = |vk: u32, mods: u16| PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: vk,
            pressed: true,
            modifiers: mods,
        };
        assert!(handle_platform_event(&mut state, &key(0x4D, MOD_CONTROL | MOD_SHIFT)));
        assert_eq!(state.shell.suppress_ctrl_char, Some('m'));
        assert_eq!(state.controller.borrow().active_view_state().offset, close_pos);
        assert_eq!(state.controller.borrow().cursor_line_1based(), 9);
        assert!(handle_platform_event(&mut state, &key(0x4D, MOD_CONTROL | MOD_SHIFT)));
        assert_eq!(state.controller.borrow().active_view_state().offset, open_pos);
        assert!(handle_platform_event(&mut state, &key(0x4D, MOD_CONTROL | MOD_SHIFT)));
        assert_eq!(state.controller.borrow().active_view_state().offset, close_pos);
        assert!(handle_platform_event(&mut state, &key(0x25, MOD_CONTROL | MOD_ALT)));
        assert_eq!(state.controller.borrow().cursor_line_1based(), 1);
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn active_indent_guide_is_distinct_from_inactive_in_dark_and_light_themes() {
        use kpui::prelude::{ColorVal, HeadlessHost, NodeKey, Px, Size, StateMask, WindowId};

        use crate::theme::KodeThemeId;
        use crate::workbench_app::messages::WorkbenchMsg;
        use crate::workbench_app::shell_state::SettingsState;
        use crate::workbench_app::theme::{UiTheme, palette_for_preset, theme_colors_for_preset};

        let (dir, src) = write_guide_bracket_fixture("theme");
        let mut session = crate::fixture::create_workbench_runtime_with_settings(
            &kode_core::WorkbenchSettings::new(),
            SettingsState::default(),
            HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime: {e}"));
        let id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("main.rs");
        session.dispatch_message(WorkbenchMsg::OpenFile(id)).unwrap_or_else(|e| panic!("open: {e}"));
        {
            let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
            let inner = src.find("let b = 1;").unwrap_or(0) as u64;
            st.0.controller.borrow_mut().place_cursor_at_byte(inner, false);
        }
        let active_row = kode_editor::visual_row_node_key(NodeKey::from_str("kode/editor/surface").child(10), 4, 0);
        for (ui_theme, preset) in [(UiTheme::Dark, KodeThemeId::KodeDark), (UiTheme::Light, KodeThemeId::KodeLight)] {
            session.dispatch_message(WorkbenchMsg::SetTheme(ui_theme)).unwrap_or_else(|e| panic!("{preset:?}: {e}"));
            session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
            let palette = palette_for_preset(preset);
            let slot = session
                .runtime
                .kernel()
                .committed_scope_slots(session.scopes.editor)
                .and_then(|slots| slots.iter().find(|s| s.key == active_row.child(3).child(100)).copied())
                .unwrap_or_else(|| panic!("{preset:?}: missing active indent guide slot"));
            let resolved = session.runtime.style_table().resolve(slot.style, StateMask::NONE, &palette).unwrap_or_else(|e| panic!("resolve: {e:?}"));
            let colors = theme_colors_for_preset(preset);
            let inactive_bg = ColorVal::literal(kpui::kit::with_alpha(colors.text_muted, 0.14)).resolve(&palette).unwrap_or_else(|e| panic!("{e:?}"));
            let active_bg = ColorVal::literal(kpui::kit::with_alpha(colors.text_muted, 0.34)).resolve(&palette).unwrap_or_else(|e| panic!("{e:?}"));
            assert_eq!(resolved.background(), active_bg, "{preset:?} must emit active guide tint");
            assert_ne!(resolved.background(), inactive_bg, "{preset:?} active and inactive guides must differ");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
