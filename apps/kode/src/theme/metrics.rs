// @author kongweiguang
#![deny(unsafe_code)]

//! Compatibility re-export of Kode v5 logical pixel geometry, type scales, and timings.
//!
//! All values are defined once in [`crate::workbench_app::chrome::tokens`].

pub(crate) use crate::workbench_app::chrome::tokens::{
    BLAME_HOVER_DELAY_MS, BROWSE_DELAY_MS, BUTTON_GAP, CODE_FONT, CODE_FONT_MAX, CODE_FONT_MIN,
    CODE_FONT_PRESETS, CODE_LINE_HEIGHT, COPIED_PILL_MS, DEFAULT_WINDOW_H, DEFAULT_WINDOW_W,
    DOCK_TAB_HEIGHT, DOCK_TAB_UNDERLINE, EDITOR_MIN_H, EDITOR_MIN_W, END_MARGIN, GIT_LOG_DEFAULT,
    GIT_LOG_MIN, ICON_GRID_PX, ICON_STROKE_PX, LEFT_DOCK, LEFT_DOCK_MAX, LEFT_DOCK_MIN,
    LSP_HOVER_DELAY_MS, META_FONT, MIN_THUMB, MIN_WINDOW_H, MIN_WINDOW_W, PANEL_GAP, RADIUS_CARD,
    RADIUS_PANEL, RADIUS_POPUP, RADIUS_ROW, RADIUS_SELECTION, RIGHT_DOCK, RIGHT_DOCK_MAX,
    RIGHT_DOCK_MIN, SCROLLBAR_HIT, SEARCH_DELAY_MS, SPLITTER_HIT_PX, SPLITTER_LINE_PX,
    STATUS_HEIGHT, STATUS_PILL_H, STRIPE_BTN, STRIPE_W, TAB_FADE, TAB_GAP, TAB_HEIGHT, TAB_MAX_W,
    TAB_MIN_W, TAB_UNDERLINE, TERMINAL_DEFAULT, TERMINAL_MIN, THUMB_HOVER, THUMB_IDLE,
    TOOLTIP_DELAY_MS, TOP_BAR, TOP_BAR_END, TREE_INDENT, TREE_ROW, UI_FONT, WATCH_COALESCE_MS,
    WIN_BTN, WIN_CONTROLS_W, WIN_RIGHT_INSET, WIN_RIGHT_INSET_MAXIMIZED,
};

/// Returns the canonical editor row height for a logical code font size.
///
/// The 20/13 ratio preserves the 20px baseline at the default 13px code font while keeping rows
/// at least 12px tall for unusually small configured fonts.
pub(crate) fn code_line_height_px(font_size_px: f32) -> f32 {
    (font_size_px * (20.0 / 13.0)).round().max(12.0)
}

#[cfg(test)]
mod tests {
    use super::code_line_height_px;

    #[test]
    fn code_line_height_uses_the_idea_baseline_ratio_and_minimum() {
        assert_eq!(code_line_height_px(13.0), 20.0);
        assert_eq!(code_line_height_px(16.0), 25.0);
        assert_eq!(code_line_height_px(1.0), 12.0);
    }
}
