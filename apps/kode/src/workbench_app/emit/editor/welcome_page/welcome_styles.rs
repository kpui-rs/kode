// @author kongweiguang
#![deny(unsafe_code)]

//! Minimalist centered Welcome page metrics and semantic style handles.
//!
//! Layout follows a clean two-column Start / Recent composition centered inside the editor
//! surface with generous horizontal margins and a single-column fallback below `620px`.
//! Every color comes from the active theme palette via registered `ChromeStyles` handles;
//! this module never reuses Settings form styles or embeds literal colors.

use kpui::prelude::StyleId;

use crate::workbench_app::chrome::{ChromeStyles, tokens};

/// Editor surface width below which Welcome collapses from two columns into one.
pub(crate) const TWO_COLUMN_BREAKPOINT_PX: f32 = 620.0;
/// Total horizontal margin reserved on the left and right edges combined.
const HORIZONTAL_MARGIN_TOTAL_PX: f32 = 96.0;
/// Minimum comfortable centered content block width.
const MIN_CONTENT_WIDTH_PX: f32 = 320.0;
/// Maximum comfortable centered content block width (kept inside centered modals with dock open).
const MAX_CONTENT_WIDTH_PX: f32 = 640.0;
/// Gap between the Start and Recent columns in two-column mode.
pub(crate) const COLUMN_GAP_PX: f32 = 48.0;
/// Share of centered width allocated to the Start column in two-column mode.
const START_COLUMN_RATIO: f32 = 0.34;
/// Minimum top vertical spacing when the editor surface is tight.
const MIN_TOP_GAP_PX: f32 = 40.0;
/// Maximum top vertical spacing on tall displays so content stays anchored naturally.
const MAX_TOP_GAP_PX: f32 = 180.0;
/// Vertical positioning bias (`0.35` lifts the block gently above dead center).
const VERTICAL_BIAS_RATIO: f32 = 0.35;
/// Maximum recent projects rendered before showing the `More...` action.
pub(crate) const MAX_RECENT_SHOWN: usize = 10;
/// Recent rows kept in the narrow single-column layout.
pub(crate) const NARROW_RECENT_LIMIT: usize = 6;
/// Fixed Pin/Remove hit slot width so row text never shifts horizontally.
pub(crate) const RECENT_ACTION_SLOT_PX: f32 = tokens::ICON_GRID_PX + tokens::TIGHT_GAP.0;
/// Gap between the two fixed recent action slots.
pub(crate) const RECENT_ACTION_GAP_PX: f32 = tokens::TIGHT_GAP.0 * 2.0;
/// Height of one Start action link row.
pub(crate) const ACTION_ROW_H_PX: f32 = 30.0;
/// Height of one compact single-line Recent project row.
pub(crate) const RECENT_ROW_H_PX: f32 = 26.0;
/// Vertical gap applied between sibling children by `controls.project_text` (`WelcomeStyles::column`).
const COLUMN_ITEM_GAP_PX: f32 = 2.0;
/// Approximate section heading height plus bottom spacing (including `project_text` child gaps).
const HEADING_BLOCK_H_PX: f32 = 24.0 + COLUMN_ITEM_GAP_PX + 12.0 + COLUMN_ITEM_GAP_PX;
/// Extra vertical breathing room preventing sub-pixel font rounding from clipping the final row.
const COLUMN_BOTTOM_SLACK_PX: f32 = 6.0;
/// Number of real wired actions shown in the Start column.
pub(crate) const START_ACTION_COUNT: usize = 3;

/// Responsive centered Welcome geometry for one editor surface size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WelcomeMetrics {
    pub(crate) content_x: f32,
    pub(crate) content_w: f32,
    pub(crate) start_w: f32,
    pub(crate) recent_w: f32,
    pub(crate) two_column: bool,
    pub(crate) top_gap: f32,
    pub(crate) section_gap: f32,
    pub(crate) heading_gap: f32,
    pub(crate) action_row_h: f32,
    pub(crate) recent_row_h: f32,
    pub(crate) columns_h: f32,
    pub(crate) recent_limit: usize,
}

impl WelcomeMetrics {
    /// Computes centered two-column or responsive single-column geometry for the editor surface.
    pub(crate) fn for_surface(
        editor_width_px: f32,
        editor_height_px: f32,
        recent_count: usize,
    ) -> Self {
        let safe_w = if editor_width_px.is_finite() {
            editor_width_px.max(MIN_CONTENT_WIDTH_PX)
        } else {
            tokens::DEFAULT_WINDOW_W
        };
        let safe_h = if editor_height_px.is_finite() {
            editor_height_px.max(160.0)
        } else {
            600.0
        };
        let content_w =
            (safe_w - HORIZONTAL_MARGIN_TOTAL_PX).clamp(MIN_CONTENT_WIDTH_PX, MAX_CONTENT_WIDTH_PX);
        let content_x = ((safe_w - content_w) * 0.5).max(0.0);
        let two_column = is_two_column_layout(safe_w);
        let recent_limit = if two_column {
            MAX_RECENT_SHOWN
        } else {
            NARROW_RECENT_LIMIT
        };
        let shown_recent = recent_visible_count(recent_count, recent_limit).max(1);
        let has_more = recent_has_overflow(recent_count, recent_limit);
        let start_col_h = HEADING_BLOCK_H_PX
            + START_ACTION_COUNT as f32 * ACTION_ROW_H_PX
            + START_ACTION_COUNT.saturating_sub(1) as f32 * COLUMN_ITEM_GAP_PX
            + COLUMN_BOTTOM_SLACK_PX;
        let recent_col_h = HEADING_BLOCK_H_PX
            + shown_recent as f32 * RECENT_ROW_H_PX
            + shown_recent.saturating_sub(1) as f32 * COLUMN_ITEM_GAP_PX
            + if has_more {
                COLUMN_ITEM_GAP_PX + 4.0 + COLUMN_ITEM_GAP_PX + RECENT_ROW_H_PX
            } else {
                0.0
            }
            + COLUMN_BOTTOM_SLACK_PX;
        let section_gap = 28.0;
        let columns_h = if two_column {
            start_col_h.max(recent_col_h)
        } else {
            0.0
        };
        let block_h = if two_column {
            columns_h
        } else {
            start_col_h + section_gap + recent_col_h
        };
        let top_gap =
            ((safe_h - block_h) * VERTICAL_BIAS_RATIO).clamp(MIN_TOP_GAP_PX, MAX_TOP_GAP_PX);
        let (start_w, recent_w) = if two_column {
            let left = ((content_w - COLUMN_GAP_PX) * START_COLUMN_RATIO).max(180.0);
            let right = (content_w - COLUMN_GAP_PX - left).max(200.0);
            (left, right)
        } else {
            (content_w, content_w)
        };
        Self {
            content_x,
            content_w,
            start_w,
            recent_w,
            two_column,
            top_gap,
            section_gap,
            heading_gap: 12.0,
            action_row_h: ACTION_ROW_H_PX,
            recent_row_h: RECENT_ROW_H_PX,
            columns_h,
            recent_limit,
        }
    }

    /// Number of recent rows to render for a total entry count.
    pub(crate) const fn visible_recent_rows(&self, total: usize) -> usize {
        recent_visible_count(total, self.recent_limit)
    }

    /// Whether an extra `More...` row is needed below the visible recent entries.
    pub(crate) const fn recent_overflow(&self, total: usize) -> bool {
        recent_has_overflow(total, self.recent_limit)
    }
}

/// Returns whether the editor surface is wide enough for side-by-side Start and Recent columns.
pub(crate) const fn is_two_column_layout(editor_width_px: f32) -> bool {
    editor_width_px >= TWO_COLUMN_BREAKPOINT_PX
}

/// Caps rendered recent rows without modifying persisted history.
pub(crate) const fn recent_visible_count(total: usize, limit: usize) -> usize {
    if total < limit { total } else { limit }
}

/// Reports whether more recent entries exist than the visible cap.
pub(crate) const fn recent_has_overflow(total: usize, limit: usize) -> bool {
    total > limit
}

/// Semantic Welcome style handles borrowed from the already-registered chrome style set.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WelcomeStyles<'a> {
    chrome: &'a ChromeStyles,
    pub(crate) metrics: WelcomeMetrics,
}

impl<'a> WelcomeStyles<'a> {
    /// Builds one Welcome style view for the live editor surface dimensions.
    pub(crate) fn new(
        chrome: &'a ChromeStyles,
        editor_width_px: f32,
        editor_height_px: f32,
        recent_count: usize,
    ) -> Self {
        Self {
            chrome,
            metrics: WelcomeMetrics::for_surface(editor_width_px, editor_height_px, recent_count),
        }
    }

    /// Full editor-surface background pane.
    pub(crate) fn page(&self) -> StyleId {
        self.chrome.shell.editor.card
    }

    /// Transparent clipped content column.
    pub(crate) fn content(&self) -> StyleId {
        self.chrome.shell.dock.body
    }

    /// Fit-content transparent row for compact action groups.
    pub(crate) fn compact_row(&self) -> StyleId {
        self.chrome.shell.frame.fit_row
    }

    /// Transparent column container for each section stack.
    pub(crate) fn column(&self) -> StyleId {
        self.chrome.shell.controls.project_text
    }

    /// Flexible transparent spacer.
    pub(crate) fn spacer(&self) -> StyleId {
        self.chrome.shell.frame.spacer
    }

    /// Quiet rounded hover row shared by Start actions and compact Recent rows.
    pub(crate) fn link_row(&self) -> StyleId {
        self.chrome.shell.controls.menu_item
    }

    /// Fixed square hover button used for Pin and Remove.
    pub(crate) fn icon_button(&self) -> StyleId {
        self.chrome.shell.controls.icon_button
    }

    /// Crisp bold section heading (`Start` / `Recent`).
    pub(crate) fn section_heading(&self) -> StyleId {
        self.chrome.text.heading
    }

    /// Muted secondary ink for directory paths and empty hints.
    pub(crate) fn dim(&self) -> StyleId {
        self.chrome.text.dim
    }

    /// Accent-blue ink for icons, action links, project names, and `More...`.
    pub(crate) fn accent(&self) -> StyleId {
        self.chrome.text.accent
    }
}

#[cfg(test)]
mod metrics_tests {
    use super::*;

    #[test]
    fn breakpoint_and_centered_bounds_match_spec() {
        assert!(!is_two_column_layout(619.0));
        assert!(is_two_column_layout(620.0));

        let wide = WelcomeMetrics::for_surface(1200.0, 760.0, 10);
        assert!(wide.two_column);
        assert!((wide.content_w - MAX_CONTENT_WIDTH_PX).abs() < 0.01);
        assert!((wide.content_x - (1200.0 - MAX_CONTENT_WIDTH_PX) * 0.5).abs() < 0.01);
        assert!(wide.top_gap >= MIN_TOP_GAP_PX && wide.top_gap <= MAX_TOP_GAP_PX);
        assert_eq!(wide.recent_limit, MAX_RECENT_SHOWN);

        let mid = WelcomeMetrics::for_surface(700.0, 700.0, 3);
        assert!(mid.two_column);
        assert!((mid.content_w - (700.0 - 96.0)).abs() < 0.01);
        assert!((mid.content_x - 48.0).abs() < 0.01);

        let narrow = WelcomeMetrics::for_surface(500.0, 600.0, 8);
        assert!(!narrow.two_column);
        assert_eq!(narrow.recent_limit, NARROW_RECENT_LIMIT);
        assert!(narrow.recent_overflow(8));
        assert!(!narrow.recent_overflow(NARROW_RECENT_LIMIT));
    }

    #[test]
    fn top_gap_clamps_gracefully_at_extremes() {
        let short = WelcomeMetrics::for_surface(900.0, 200.0, 10);
        assert_eq!(short.top_gap, MIN_TOP_GAP_PX);
        let tall = WelcomeMetrics::for_surface(900.0, 1400.0, 1);
        assert_eq!(tall.top_gap, MAX_TOP_GAP_PX);
    }
}
