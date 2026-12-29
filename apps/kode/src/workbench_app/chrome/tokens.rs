// @author kongweiguang
#![deny(unsafe_code)]

//! Single canonical source for Kode's semantic 3-layer design tokens and shell geometry.
//!
//! Standard spacing (`4..=24`), font (`11..=24`), and radius (`0..=12`, `999`) steps come
//! directly from [`kpui::style::tokens`]. Semantic sub-step, typography, component-bound,
//! and shell-geometry constants are declared once here with meaningful names matching
//! `.updeng/docs/design/design-tokens.md` (zero scattered literals or visual exemptions).

use kpui::prelude::Px;
use kpui::style::tokens::{FontScale, RadiusScale, SpacingScale};

/// Returns the canonical seven-step spacing scale (`4 / 6 / 8 / 12 / 16 / 20 / 24` px).
#[inline]
pub(crate) fn spacing() -> SpacingScale {
    SpacingScale::default()
}

/// Returns the canonical corner radius ladder (`0 / 4 / 6 / 8 / 12 / 999` px).
#[inline]
pub(crate) fn radii() -> RadiusScale {
    RadiusScale::default()
}

/// Returns the canonical UI typography scale (`11 / 12 / 13 / 14 / 16 / 20 / 24` px).
#[inline]
pub(crate) fn font_scale() -> FontScale {
    FontScale::default()
}

// --- Semantic sub-step spacing & radius tokens ---
/// Hairline separation gap (`2px`) used for compact bars, dividers, and tight tracks.
pub(crate) const TIGHT_GAP: Px = Px(2.0);
/// Micro gap (`3px`) used for segmented shells and mini swatches.
pub(crate) const MICRO_GAP: Px = Px(3.0);
/// Compact control padding/radius (`5px`) between `s4` and `s6`.
pub(crate) const CONTROL_GAP: Px = Px(5.0);
/// Icon-to-label gap (`7px`) between `s6` and `s8`.
pub(crate) const ICON_LABEL_GAP: Px = Px(7.0);
/// Medium panel inset/radius (`10px`) between `s8` and `s12`.
pub(crate) const PANEL_INSET: Px = Px(10.0);

// --- Semantic compact typography tokens ---
/// Counter badge typography (`10px`) kept compact but legible at all DPI scales.
pub(crate) const FONT_BADGE: Px = Px(10.0);
/// Micro utility typography (`10px`) for icons, hairlines, and switch tracks.
pub(crate) const FONT_MICRO: Px = Px(10.0);
/// Settings group-label and secondary caption typography (`11.5px`) for normal descriptions.
pub(crate) const FONT_SUB_XS: Px = Px(11.5);
/// Statusbar and secondary header typography (`12px`) for routine status text.
pub(crate) const FONT_STATUS: Px = Px(12.0);
/// Chrome title and tab label typography (`13px`) for panel titles and tabs.
pub(crate) const FONT_TITLE: Px = Px(13.0);

// --- Component width & height bounds ---
pub(crate) const HEADER_TITLE_MIN_W: Px = Px(32.0);
pub(crate) const HEADER_TITLE_MAX_W: Px = Px(58.0);
pub(crate) const SETTINGS_SIDEBAR_MIN_W: Px = Px(148.0);
pub(crate) const SETTINGS_SIDEBAR_MAX_W: Px = Px(200.0);
pub(crate) const MENU_MIN_W: Px = Px(180.0);
pub(crate) const MENU_MAX_W: Px = Px(296.0);
pub(crate) const DIALOG_MAX_H: Px = Px(600.0);
pub(crate) const STRIPE_MENU_FALLBACK_X: Px = Px(44.0);
pub(crate) const STRIPE_MENU_FALLBACK_Y: Px = Px(80.0);

// --- Canonical shell geometry (re-exported by `theme::metrics`) ---
pub(crate) const DEFAULT_WINDOW_W: f32 = 1280.0;
pub(crate) const DEFAULT_WINDOW_H: f32 = 820.0;
pub(crate) const MIN_WINDOW_W: f32 = 420.0;
pub(crate) const MIN_WINDOW_H: f32 = 300.0;
pub(crate) const PANEL_GAP: f32 = 0.0;

pub(crate) const TOP_BAR: f32 = 40.0;
pub(crate) const TOP_BAR_END: f32 = 40.0;
pub(crate) const STRIPE_W: f32 = 40.0;
/// Stripe button hit box inside the 40px rail.
pub(crate) const STRIPE_BTN: f32 = 30.0;
/// Uniform visual icon size across topbar, stripes, and toolbars.
pub(crate) const STRIPE_ICON_PX: f32 = 16.0;
pub(crate) const STATUS_HEIGHT: f32 = 24.0;
pub(crate) const STATUS_PILL_H: f32 = 20.0;

pub(crate) const WIN_BTN: f32 = 40.0;
pub(crate) const BUTTON_GAP: f32 = 2.0;
pub(crate) const WIN_CONTROLS_W: f32 = 120.0;
pub(crate) const WIN_RIGHT_INSET: f32 = 0.0;
pub(crate) const WIN_RIGHT_INSET_MAXIMIZED: f32 = 0.0;

pub(crate) const LEFT_DOCK: f32 = 268.0;
pub(crate) const LEFT_DOCK_MIN: f32 = 180.0;
pub(crate) const LEFT_DOCK_MAX: f32 = 480.0;
pub(crate) const RIGHT_DOCK: f32 = 288.0;
pub(crate) const RIGHT_DOCK_MIN: f32 = 200.0;
pub(crate) const RIGHT_DOCK_MAX: f32 = 520.0;
pub(crate) const TERMINAL_DEFAULT: f32 = 240.0;
pub(crate) const TERMINAL_MIN: f32 = 96.0;
pub(crate) const GIT_LOG_DEFAULT: f32 = 332.0;
pub(crate) const GIT_LOG_MIN: f32 = 200.0;
pub(crate) const EDITOR_MIN_W: f32 = 320.0;
pub(crate) const EDITOR_MIN_H: f32 = 96.0;

pub(crate) const TREE_ROW: f32 = 24.0;
pub(crate) const TREE_INDENT: f32 = 16.0;

pub(crate) const TAB_HEIGHT: f32 = 36.0;
pub(crate) const TAB_UNDERLINE: f32 = 2.0;
pub(crate) const TAB_GAP: f32 = 2.0;
pub(crate) const TAB_MIN_W: f32 = 80.0;
pub(crate) const TAB_MAX_W: f32 = 200.0;
pub(crate) const TAB_FADE: f32 = 24.0;
pub(crate) const DOCK_TAB_HEIGHT: f32 = 28.0;
pub(crate) const DOCK_TAB_UNDERLINE: f32 = 3.0;

pub(crate) const SCROLLBAR_HIT: f32 = 12.0;
pub(crate) const THUMB_IDLE: f32 = 6.0;
pub(crate) const THUMB_HOVER: f32 = 9.0;
pub(crate) const MIN_THUMB: f32 = 24.0;
pub(crate) const END_MARGIN: f32 = 6.0;

/// Single-owner hairline width for dividers between adjacent workbench regions.
pub(crate) const DIVIDER_PX: Px = Px(1.0);
/// Tree/list row corner radius matching Winc's rounded inset selection pills (`RADIUS_ROW = 6.0`).
pub(crate) const RADIUS_LIST_ROW: f32 = RADIUS_ROW;

pub(crate) const RADIUS_SELECTION: f32 = 4.0;
pub(crate) const RADIUS_ROW: f32 = 6.0;
pub(crate) const RADIUS_POPUP: f32 = 8.0;
pub(crate) const RADIUS_PANEL: f32 = 0.0;
pub(crate) const RADIUS_CARD: f32 = 12.0;

pub(crate) const CODE_FONT: f32 = 14.0;
pub(crate) const CODE_LINE_HEIGHT: f32 = 22.0;
pub(crate) const CODE_FONT_MIN: f32 = 12.0;
pub(crate) const CODE_FONT_MAX: f32 = 24.0;
pub(crate) const UI_FONT: f32 = 13.0;
pub(crate) const META_FONT: f32 = 12.0;
pub(crate) const CODE_FONT_PRESETS: [(u8, u8); 5] =
    [(12, 18), (13, 20), (14, 22), (15, 23), (16, 25)];

pub(crate) const ICON_GRID_PX: f32 = 24.0;
/// Canonical monochrome UI icon stroke on the `16x16` grid (`~1.3 px` at 1x).
pub(crate) const ICON_STROKE_PX: f32 = 1.3;
pub(crate) const FILE_ICON_GRID_PX: f32 = 16.0;
pub(crate) const FILE_ICON_STROKE_PX: f32 = 1.5;

pub(crate) const WATCH_COALESCE_MS: u64 = 350;
pub(crate) const SEARCH_DELAY_MS: u64 = 300;
pub(crate) const BROWSE_DELAY_MS: u64 = 75;
pub(crate) const TOOLTIP_DELAY_MS: u64 = 500;
pub(crate) const LSP_HOVER_DELAY_MS: u64 = 300;
pub(crate) const BLAME_HOVER_DELAY_MS: u64 = 900;
pub(crate) const COPIED_PILL_MS: u64 = 1500;

// --- Responsive drawer, editor pane, splitter, and pointer metrics ---
pub(crate) const EDITOR_SURFACE_PAD_TOP_PX: f32 = 4.0;
pub(crate) const EDITOR_SURFACE_PAD_BOTTOM_PX: f32 = 4.0;
pub(crate) const EDITOR_SURFACE_PADDING_PX: f32 =
    EDITOR_SURFACE_PAD_TOP_PX + EDITOR_SURFACE_PAD_BOTTOM_PX;
pub(crate) const VERTICAL_CHROME_GAPS_PX: f32 = PANEL_GAP * 2.0;
pub(crate) const EDITOR_ACTUAL_ROW_HEIGHT_PX: f32 = 16.0;
pub(crate) const TERMINAL_CHROME_OVERHEAD_PX: f32 = 108.0;
pub(crate) const TERMINAL_ROW_HEIGHT_PX: f32 = 18.0;
pub(crate) const HEIGHT_CHANGE_EPS_PX: f32 = 0.5;
pub(crate) const MAX_BOTTOM_HEIGHT_PX: f32 = 600.0;
pub(crate) const DIFF_TOOLBAR_HEIGHT_PX: f32 = 34.0;
pub(crate) const NARROW_COLLAPSE_WIDTH_PX: f32 = 540.0;
pub(crate) const SINGLE_DOCK_WIDTH_PX: f32 = 860.0;

pub(crate) const MIN_EDITOR_LINES: f32 = 12.0;
pub(crate) const SPLITTER_HIT_PX: f32 = 4.0;
pub(crate) const SPLITTER_GRAB_SLOP_PX: f32 = 8.0;
pub(crate) const SPLITTER_LINE_PX: f32 = 1.0;

pub(crate) const DEFAULT_SPLIT_RATIO: f32 = 0.5;
pub(crate) const MIN_SPLIT_RATIO: f32 = 0.2;
pub(crate) const MAX_SPLIT_RATIO: f32 = 0.8;

pub(crate) const DOUBLE_CLICK_MAX_DRIFT_PX: f32 = 4.0;
pub(crate) const EDGE_SCROLL_MARGIN_PX: f32 = 24.0;
pub(crate) const HORIZONTAL_WHEEL_COLS_PER_STEP: f32 = 4.0;
pub(crate) const LIST_ROW_HEIGHT_PX: f32 = 24.0;

pub(crate) const GRAPH_ROW_HEIGHT_PX: f32 = 24.0;
pub(crate) const GRAPH_CHROME_HEIGHT_PX: f32 = 32.0 + 28.0 + 24.0;

pub(crate) const BENCH_LOGICAL_W: f32 = 2560.0;
pub(crate) const BENCH_LOGICAL_H: f32 = 1440.0;

// --- Git graph, diff ribbon, scrollbar, gutter, and statusbar metrics ---
pub(crate) const GRAPH_LANE_WIDTH_PX: f32 = 14.0;
pub(crate) const GRAPH_NODE_RADIUS_PX: f32 = 4.0;
pub(crate) const GRAPH_MERGE_NODE_RADIUS_PX: f32 = 5.0;
pub(crate) const GRAPH_EDGE_STROKE_IDLE_PX: f32 = 1.0;
pub(crate) const GRAPH_EDGE_STROKE_HOVER_PX: f32 = 2.2;
pub(crate) const GRAPH_EDGE_STROKE_PX: Px = Px(1.5);
pub(crate) const GRAPH_MERGE_RING_GAP_PX: f32 = 1.5;
pub(crate) const GRAPH_MERGE_DOT_RADIUS_PX: Px = Px(2.0);
pub(crate) const GRAPH_UNRELATED_EDGE_ALPHA: f32 = 0.35;
pub(crate) const GIT_LOG_FILTER_TRIGGER_H: Px = Px(18.0);
pub(crate) const GIT_LOG_POPUP_W: Px = Px(220.0);
pub(crate) const GIT_LOG_POPUP_H: Px = Px(260.0);

pub(crate) const DIFF_LEFT_LN_WIDTH_PX: f32 = 36.0;
pub(crate) const DIFF_CENTER_BEZIER_WIDTH_PX: f32 = 18.0;
pub(crate) const DIFF_RIGHT_LN_WIDTH_PX: f32 = 36.0;
pub(crate) const DIFF_CHECKBOX_SLOT_WIDTH_PX: f32 = 18.0;
pub(crate) const DIFF_CENTER_COLUMN_WIDTH_PX: f32 = DIFF_LEFT_LN_WIDTH_PX
    + DIFF_CENTER_BEZIER_WIDTH_PX
    + DIFF_RIGHT_LN_WIDTH_PX
    + DIFF_CHECKBOX_SLOT_WIDTH_PX;
pub(crate) const DIFF_FOLD_BAR_HEIGHT_PX: f32 = 24.0;
pub(crate) const DIFF_HUNK_REVERT_ANIM_MS: f32 = 420.0;
pub(crate) const DIFF_RULER_TRACK_WIDTH_PX: f32 = SCROLLBAR_HIT;
pub(crate) const DIFF_RULER_DEL_CONFLICT_X: f32 = 1.0;
pub(crate) const DIFF_RULER_DEL_CONFLICT_W: f32 = 4.0;
pub(crate) const DIFF_RULER_ADD_MOD_X: f32 = 6.0;
pub(crate) const DIFF_RULER_ADD_MOD_W: f32 = 4.0;

pub(crate) const SCROLLBAR_THUMB_INSET_PX: f32 = SCROLLBAR_HIT - THUMB_IDLE;
pub(crate) const SCROLLBAR_MIN_TRACK_HEIGHT_PX: f32 = 16.0;

pub(crate) const GUTTER_BAR_VISUAL_WIDTH_PX: f32 = 3.0;
pub(crate) const GUTTER_BAR_HIT_WIDTH_PX: f32 = 7.0;
pub(crate) const GUTTER_BAR_HOVER_WIDTH_PX: f32 = 5.0;
pub(crate) const GUTTER_DELETE_WEDGE_HEIGHT_PX: f32 = 6.0;
pub(crate) const GUTTER_POPOVER_MAX_WIDTH_PX: f32 = 560.0;
pub(crate) const GUTTER_POPOVER_MARGIN_PX: f32 = 48.0;

/// Shared inter-pill spacing used by the compact statusbar cluster.
pub(crate) const STATUS_PILL_GAP_PX: f32 = 4.0;
/// Shared horizontal inset used by intrinsic statusbar pills.
pub(crate) const STATUS_PILL_PAD_X_PX: f32 = 6.0;
/// Logical statusbar pill height shared by statusbar and LSP badge styles.
pub(crate) const STATUS_PILL_HEIGHT_PX: f32 = STATUS_PILL_H;
pub(crate) const STATUS_PAD_X_PX: f32 = 8.0;
pub(crate) const STATUS_BREADCRUMB_GAP_PX: f32 = 22.0;
pub(crate) const STATUS_MIN_BREADCRUMB_W_PX: f32 = 64.0;

// --- Overlay, popup, modal, picker, and terminal component metrics ---
pub(crate) const POPUP_MENU_ANCHOR_W: Px = Px(220.0);
pub(crate) const POPUP_MENU_ANCHOR_H: Px = Px(220.0);
pub(crate) const POPUP_PROJECT_ANCHOR_W: Px = Px(220.0);
pub(crate) const POPUP_PROJECT_ANCHOR_H: Px = Px(110.0);
pub(crate) const POPUP_BRANCH_ANCHOR_H: Px = Px(320.0);
pub(crate) const POPUP_EXPLORER_ANCHOR_H: Px = Px(104.0);
pub(crate) const POPUP_TAB_OVERFLOW_ANCHOR_W: Px = Px(240.0);
pub(crate) const POPUP_TAB_OVERFLOW_ANCHOR_H: Px = Px(220.0);
pub(crate) const POPUP_STRIPE_ANCHOR_W: Px = Px(280.0);
pub(crate) const POPUP_STRIPE_ANCHOR_H: Px = Px(240.0);
pub(crate) const STRIPE_CONTEXT_MENU_W: Px = Px(204.0);
pub(crate) const STRIPE_CONTEXT_ITEM_H: Px = Px(26.0);

pub(crate) const SHORTCUTS_CARD_PAD: Px = Px(14.0);
pub(crate) const SHORTCUTS_HEADER_HEIGHT: Px = Px(22.0);
pub(crate) const SHORTCUTS_SEARCH_HEIGHT: Px = Px(30.0);
pub(crate) const SHORTCUTS_CARD_WIDTH: Px = Px(580.0);
pub(crate) const SHORTCUTS_CARD_MIN_H: Px = Px(240.0);
pub(crate) const SHORTCUTS_CARD_MAX_H: Px = Px(540.0);

pub(crate) const LSP_CARD_TRIGGER_H: Px = Px(18.0);
pub(crate) const LSP_HOVER_MAX_W: Px = Px(420.0);
pub(crate) const LSP_HOVER_MAX_H: Px = Px(220.0);
pub(crate) const LSP_COMPLETION_MAX_W: Px = Px(340.0);
pub(crate) const LSP_COMPLETION_MAX_H: Px = Px(220.0);
pub(crate) const LSP_COMPLETION_FLIP_THRESHOLD_PX: f32 = 220.0;
pub(crate) const LSP_POPUP_WINDOW_MARGIN_PX: f32 = 8.0;
pub(crate) const LSP_PEEK_CARD_HEIGHT_PX: f32 = 260.0;

pub(crate) const FIND_DIALOG_DEFAULT_WIDTH_PX: f32 = 760.0;
pub(crate) const FIND_DIALOG_DEFAULT_HEIGHT_PX: f32 = 600.0;
pub(crate) const FIND_DIALOG_MIN_WIDTH_PX: f32 = 520.0;
pub(crate) const FIND_DIALOG_MIN_HEIGHT_PX: f32 = 360.0;
#[cfg(test)]
pub(crate) const FIND_REPLACE_CONFIRM_WIDTH_PX: f32 = 440.0;
pub(crate) const FIND_DIALOG_RADIUS_PX: f32 = RADIUS_PANEL;
pub(crate) const FIND_RESULTS_SPLIT_RATIO: f32 = 0.45;
pub(crate) const FIND_PREVIEW_SPLIT_RATIO: f32 = 0.55;

pub(crate) const MODAL_DIALOG_WIDTH_PX: f32 = 460.0;
pub(crate) const MODAL_DIALOG_RADIUS_PX: f32 = RADIUS_CARD;
pub(crate) const MODAL_DIALOG_TITLE_H_PX: f32 = 52.0;
pub(crate) const MODAL_DIALOG_LABEL_W_PX: f32 = 64.0;
pub(crate) const MODAL_DIALOG_FIELD_H_PX: f32 = 24.0;
pub(crate) const MODAL_DIALOG_BTN_W_PX: f32 = 72.0;
pub(crate) const MODAL_DIALOG_BTN_H_PX: f32 = 28.0;

pub(crate) const REBASE_DIALOG_W_PX: f32 = 640.0;
pub(crate) const REBASE_DIALOG_H_PX: f32 = 460.0;
pub(crate) const TOAST_WIDTH_PX: f32 = 420.0;
pub(crate) const NOTIFICATION_DRAWER_WIDTH_PX: f32 = RIGHT_DOCK;
pub(crate) const RECORDER_MODAL_W_PX: f32 = 380.0;

pub(crate) const PICKER_WIDTH_PX: f32 = 560.0;
pub(crate) const PICKER_H_MARGIN_PX: f32 = 32.0;
pub(crate) const PICKER_NARROW_WINDOW_PX: f32 = 600.0;
pub(crate) const PICKER_BAR_H_PX: f32 = 36.0;
pub(crate) const PICKER_ROW_H_PX: f32 = LIST_ROW_HEIGHT_PX;
pub(crate) const PICKER_TWO_LINE_ROW_H_PX: f32 = 38.0;
pub(crate) const PICKER_PAD_PX: f32 = 6.0;
pub(crate) const PICKER_RADIUS_BAR_PX: f32 = 10.0;
pub(crate) const PICKER_TOP_OFFSET_PX: f32 = TOP_BAR + 18.0;

pub(crate) const TERMINAL_FIND_WIDTH_PX: f32 = 260.0;
pub(crate) const TERMINAL_FIND_HEIGHT_PX: f32 = 28.0;
pub(crate) const TERMINAL_COMMAND_BLOCK_GUTTER_PX: f32 = 14.0;

// --- Consolidated component, overlay, pane, and view metrics ---
pub(crate) const SEARCH_DIM_OPACITY: f32 = 0.45;
pub(crate) const BUTTON_WIDTH_TIERS: [f32; 6] = [40.0, 52.0, 64.0, 76.0, 92.0, 118.0];
pub(crate) const REF_ROW_HEIGHT_PX: f32 = 22.0;
pub(crate) const COMBINED_STICKY_HEADER_PX: f32 = 28.0;
pub(crate) const HEADER_ROW1_HEIGHT_PX: f32 = 30.0;
pub(crate) const HEADER_ROW2_HEIGHT_PX: f32 = 28.0;
pub(crate) const MERGE_PANE_MIN_W_PX: f32 = 240.0;
pub(crate) const MERGE_TRANSFER_RIBBON_W_PX: f32 = 48.0;
pub(crate) const MERGE_FOOTER_HEIGHT_PX: f32 = 44.0;
#[cfg(test)]
pub(crate) const GUTTER_BLAME_WIDTH_PX: f32 = 176.0;
pub(crate) const FIND_CARD_DEFAULT_W: f32 = 512.0;
pub(crate) const FIND_CARD_NARROW_THRESHOLD: f32 = 540.0;
pub(crate) const FIND_CARD_NARROW_MARGIN: f32 = 28.0;
pub(crate) const FIND_CARD_MIN_W: f32 = 280.0;
pub(crate) const FIND_CARD_TOP_PX: f32 = 8.0;
pub(crate) const FIND_CARD_RIGHT_CLEARANCE_PX: f32 = SCROLLBAR_HIT + 8.0;
pub(crate) const FIND_CARD_SINGLE_H: f32 = 36.0;
pub(crate) const FIND_CARD_EXPANDED_H: f32 = 72.0;
pub(crate) const FIND_INPUT_MAX_H: f32 = 96.0;
pub(crate) const FIND_INPUT_BASE_H: f32 = 24.0;
pub(crate) const FIND_CHIP_PX: f32 = 22.0;
pub(crate) const FIND_INPUT_MIN_W: Px = Px(80.0);
pub(crate) const FIND_COUNTER_W: Px = Px(56.0);
#[cfg(test)]
pub(crate) const GUTTER_POPUP_MIN_WIDTH_PX: f32 = 360.0;
#[cfg(test)]
pub(crate) const GUTTER_POPUP_MAX_WIDTH_PX: f32 = 540.0;
pub(crate) const SPLIT_DIVIDER_WIDTH_PX: f32 = SPLITTER_LINE_PX;
pub(crate) const TAB_MENU_WIDTH_PX: f32 = 236.0;
pub(crate) const TAB_MENU_HEIGHT_PX: f32 = 412.0;
pub(crate) const BRANCH_PICKER_MIN_WIDTH_PX: f32 = 260.0;
pub(crate) const BRANCH_PICKER_MAX_WIDTH_PX: f32 = 420.0;
pub(crate) const BRANCH_PICKER_MAX_HEIGHT_PX: f32 = 520.0;
#[cfg(test)]
pub(crate) const BRANCH_PICKER_RADIUS_PX: f32 = 10.0;
pub(crate) const BRANCH_ROW_HEIGHT_PX: f32 = LIST_ROW_HEIGHT_PX;
pub(crate) const SCRIM_PAD_PX: f32 = 12.0;
pub(crate) const COMPOSER_MIN_HEIGHT_PX: f32 = 52.0;
pub(crate) const COMPOSER_MAX_HEIGHT_PX: f32 = 172.0;
pub(crate) const COMPOSER_LINE_HEIGHT_PX: f32 = 20.0;
pub(crate) const COMMIT_HEADER_OVERHEAD_PX: f32 = 180.0;
pub(crate) const COMMIT_ROW_HEIGHT_PX: f32 = LIST_ROW_HEIGHT_PX;
pub(crate) const INDENT_RAIL_WIDTH_PX: f32 = 1.0;
pub(crate) const INDENT_SPACER_WIDTH_PX: f32 = 2.0;
pub(crate) const OUTLINE_PROJECT_BOTTOM_DEFAULT_H_PX: f32 = 240.0;
#[cfg(test)]
pub(crate) const OUTLINE_PROJECT_BOTTOM_MIN_H_PX: f32 = 72.0;
pub(crate) const OUTLINE_ICON_PX: f32 = 14.0;
pub(crate) const OUTLINE_HEADER_OVERHEAD_PX: f32 = 40.0;
pub(crate) const SEARCH_CHIP_WIDTH_PX: f32 = 24.0;
pub(crate) const SEARCH_CHIP_HEIGHT_PX: f32 = 22.0;
pub(crate) const SEARCH_ROW_HEIGHT_PX: f32 = LIST_ROW_HEIGHT_PX;
pub(crate) const BREADCRUMB_CHAR_EST_PX: f32 = 7.0;
pub(crate) const BREADCRUMB_SEGMENT_PAD_X_PX: f32 = 8.0;
pub(crate) const BREADCRUMB_ELLIPSIS_W_PX: f32 = 22.0;
pub(crate) const STATUS_PICKER_CARD_W_PX: f32 = 200.0;
pub(crate) const STATUS_PICKER_ROW_H_PX: f32 = 22.0;
pub(crate) const PANEL_HEADER_H: f32 = 30.0;
#[cfg(test)]
pub(crate) const TOPBAR_CONTROLS_GAP: f32 = 8.0;
#[cfg(test)]
pub(crate) const TOPBAR_ICON_BTN: f32 = 28.0;
#[cfg(test)]
pub(crate) const LEFT_CONTROLS_WIDE_MAX: f32 = 340.0;
#[cfg(test)]
pub(crate) const LEFT_CONTROLS_COMPACT_MAX: f32 = 216.0;
#[cfg(test)]
pub(crate) const COMPACT_BRANCH_THRESHOLD: f32 = 640.0;
pub(crate) const DEFAULT_GIT_REFS_WIDTH_PX: f32 = 164.0;
pub(crate) const MIN_GIT_REFS_WIDTH_PX: f32 = 110.0;
pub(crate) const MAX_GIT_REFS_WIDTH_PX: f32 = 360.0;
pub(crate) const DEFAULT_GIT_DETAILS_WIDTH_PX: f32 = 300.0;
/// Fallback `Cascadia Mono` advance ratio (`1140 / 2048` design units) when DirectWrite is absent.
pub(crate) const CASCADIA_MONO_ADVANCE_RATIO: f32 = 1140.0 / 2048.0;
/// Fallback `Segoe UI Variable Text` average ASCII advance ratio when DirectWrite is absent.
pub(crate) const UI_ASCII_ADVANCE_RATIO: f32 = 0.52;
/// Strict 2-column CJK fallback advance ratio when DirectWrite is absent.
pub(crate) const UI_CJK_ADVANCE_RATIO: f32 = 1.0;
pub(crate) const MIN_GIT_DETAILS_WIDTH_PX: f32 = 180.0;
pub(crate) const MAX_GIT_DETAILS_WIDTH_PX: f32 = 560.0;
pub(crate) const GIT_LOG_RAIL_PX: f32 = 28.0;
pub(crate) const MIN_GIT_GRAPH_WIDTH_PX: f32 = 220.0;
pub(crate) const BOOKMARK_GUTTER_ICON_PX: f32 = 10.0;
pub(crate) const IMAGE_ZOOM_MIN: f32 = 0.25;
pub(crate) const IMAGE_ZOOM_MAX: f32 = 4.0;
pub(crate) const IMAGE_PIXEL_GRID_THRESHOLD: f32 = 2.0;
pub(crate) const TAB_MAX_WIDTH_PX: f32 = 180.0;
pub(crate) const TAB_DIVIDER_HEIGHT_PX: f32 = 16.0;
pub(crate) const TAB_ICON_SLOT_PX: f32 = 16.0;
pub(crate) const TAB_DIRTY_DOT_PX: f32 = 6.0;
pub(crate) const TAB_DRAG_REORDER_THRESHOLD_PX: f32 = 4.0;
pub(crate) const TAB_DRAG_DETACH_VERTICAL_PX: f32 = 18.0;
pub(crate) const TAB_DETACH_OUTSIDE_WINDOW_PX: f32 = 12.0;
pub(crate) const MIN_SPLIT_PREVIEW_EDITOR_W: f32 = 484.0;
pub(crate) const PERF_HUD_WIDTH_PX: f32 = 320.0;
pub(crate) const PERF_HUD_MAX_HEIGHT_PX: f32 = 260.0;
pub(crate) const PERF_HUD_STAGE_BAR_H_PX: f32 = 48.0;
#[cfg(test)]
pub(crate) const HEADLESS_VIEWPORT_W: Px = Px(900.0);
#[cfg(test)]
pub(crate) const HEADLESS_VIEWPORT_H: Px = Px(600.0);

/// Extended UI zoom percentage presets offered in Settings -> Appearance (`75..=200%`).
pub(crate) const EXTENDED_UI_ZOOM_PRESETS: [u8; 8] = [75, 90, 100, 110, 125, 150, 175, 200];

/// Container heights and widths derived from a single `ui_font_size` (`12..=16 px`).
///
/// At the default `13 px`, every field matches the historical layout constants bit-for-bit;
/// larger sizes grow containers proportionally so `15-16 px` labels never clip vertically.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct UiScaleMetrics {
    pub(crate) ui_font_px: u8,
    pub(crate) status_height_px: f32,
    pub(crate) status_pill_height_px: f32,
    pub(crate) tree_row_height_px: f32,
    pub(crate) dropdown_width_px: f32,
    pub(crate) dropdown_trigger_height_px: f32,
    pub(crate) dropdown_option_height_px: f32,
    pub(crate) settings_nav_item_height_px: f32,
    pub(crate) settings_search_height_px: f32,
    pub(crate) settings_quota_row_height_px: f32,
    pub(crate) settings_button_height_px: f32,
    pub(crate) settings_segment_height_px: f32,
    pub(crate) settings_theme_card_height_px: f32,
    pub(crate) settings_row_height_px: f32,
}

/// Returns adaptive UI metrics for `ui_font_size` clamped to `12..=16 px`.
#[must_use]
pub(crate) const fn ui_scale_metrics(ui_font_size: u8) -> UiScaleMetrics {
    const TABLE: [UiScaleMetrics; 5] = [
        UiScaleMetrics { ui_font_px: 12, status_height_px: 24.0, status_pill_height_px: 20.0, tree_row_height_px: 22.0, dropdown_width_px: 200.0, dropdown_trigger_height_px: 26.0, dropdown_option_height_px: 24.0, settings_nav_item_height_px: 26.0, settings_search_height_px: 24.0, settings_quota_row_height_px: 20.0, settings_button_height_px: 26.0, settings_segment_height_px: 22.0, settings_theme_card_height_px: 64.0, settings_row_height_px: 46.0 },
        UiScaleMetrics { ui_font_px: 13, status_height_px: STATUS_HEIGHT, status_pill_height_px: STATUS_PILL_H, tree_row_height_px: TREE_ROW, dropdown_width_px: 208.0, dropdown_trigger_height_px: 28.0, dropdown_option_height_px: 26.0, settings_nav_item_height_px: 28.0, settings_search_height_px: 26.0, settings_quota_row_height_px: 22.0, settings_button_height_px: 28.0, settings_segment_height_px: 24.0, settings_theme_card_height_px: 68.0, settings_row_height_px: 48.0 },
        UiScaleMetrics { ui_font_px: 14, status_height_px: 26.0, status_pill_height_px: 22.0, tree_row_height_px: 26.0, dropdown_width_px: 220.0, dropdown_trigger_height_px: 30.0, dropdown_option_height_px: 28.0, settings_nav_item_height_px: 30.0, settings_search_height_px: 28.0, settings_quota_row_height_px: 24.0, settings_button_height_px: 30.0, settings_segment_height_px: 26.0, settings_theme_card_height_px: 72.0, settings_row_height_px: 52.0 },
        UiScaleMetrics { ui_font_px: 15, status_height_px: 28.0, status_pill_height_px: 24.0, tree_row_height_px: 28.0, dropdown_width_px: 232.0, dropdown_trigger_height_px: 32.0, dropdown_option_height_px: 30.0, settings_nav_item_height_px: 32.0, settings_search_height_px: 30.0, settings_quota_row_height_px: 26.0, settings_button_height_px: 32.0, settings_segment_height_px: 28.0, settings_theme_card_height_px: 76.0, settings_row_height_px: 56.0 },
        UiScaleMetrics { ui_font_px: 16, status_height_px: 30.0, status_pill_height_px: 26.0, tree_row_height_px: 30.0, dropdown_width_px: 244.0, dropdown_trigger_height_px: 34.0, dropdown_option_height_px: 32.0, settings_nav_item_height_px: 34.0, settings_search_height_px: 32.0, settings_quota_row_height_px: 28.0, settings_button_height_px: 34.0, settings_segment_height_px: 30.0, settings_theme_card_height_px: 80.0, settings_row_height_px: 60.0 },
    ];
    let idx = if ui_font_size <= 12 {
        0
    } else if ui_font_size >= 16 {
        4
    } else {
        (ui_font_size - 12) as usize
    };
    TABLE[idx]
}

/// Scales a nominal `13 px` button width tier proportionally for `ui_font_size` (`12..=16 px`).
#[must_use]
pub(crate) fn scaled_button_width(base_width_px: f32, ui_font_size: u8) -> f32 {
    let px = f32::from(ui_font_size.clamp(12, 16));
    (base_width_px * (px / UI_FONT)).ceil().max(base_width_px)
}
