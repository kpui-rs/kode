// @author kongweiguang
#![deny(unsafe_code)]

//! Single canonical source for Kode's semantic 3-layer design tokens and shell geometry.
//!
//! Standard spacing (`4..=24`), font (`11..=24`), and radius (`0..=12`, `999`) steps come
//! directly from [`kpui::style::tokens`]. Semantic sub-step, typography, component-bound,
//! and shell-geometry constants are declared once here with meaningful names matching
//! `.updeng/docs/design/design-tokens.md` (zero scattered literals or visual exemptions).

use kpui::prelude::Px;
use kpui::style::tokens::{BaseTokens, FontScale, MotionScale, RadiusScale, SpacingScale};

/// Returns the default Layer-1 foundational token bundle (`BaseTokens::default()`).
#[allow(dead_code, reason = "Entry point for callers needing full Layer-1 token metadata")]
#[inline]
pub(crate) fn base_tokens() -> BaseTokens {
    BaseTokens::default()
}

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

/// Returns the canonical motion preset ladder (`micro / fast / normal / slow`).
#[allow(dead_code, reason = "Shared motion helper matching the BaseTokens ladder")]
#[inline]
pub(crate) fn motion() -> MotionScale {
    MotionScale::default()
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

// Compatibility aliases retained strictly for parallel `emit/` migration slices.
pub(crate) const STEP_2: Px = TIGHT_GAP;
pub(crate) const STEP_3: Px = MICRO_GAP;
pub(crate) const STEP_5: Px = CONTROL_GAP;
pub(crate) const STEP_7: Px = ICON_LABEL_GAP;
pub(crate) const STEP_10: Px = PANEL_INSET;

// --- Semantic compact typography tokens ---
/// Counter badge typography (`9.5px`).
pub(crate) const FONT_BADGE: Px = Px(9.5);
/// Micro utility typography (`10px`) for icons, hairlines, and switch tracks.
pub(crate) const FONT_MICRO: Px = Px(10.0);
/// Sub-xs caption typography (`10.5px`) for Settings group labels and trust badges.
pub(crate) const FONT_SUB_XS: Px = Px(10.5);
/// Compact statusbar and secondary header typography (`11.5px`).
pub(crate) const FONT_STATUS: Px = Px(11.5);
/// Compact chrome title and tab label typography (`12.5px`).
pub(crate) const FONT_TITLE: Px = Px(12.5);

// --- Component width & height bounds ---
pub(crate) const HEADER_TITLE_MIN_W: Px = Px(32.0);
pub(crate) const HEADER_TITLE_MAX_W: Px = Px(58.0);
pub(crate) const TRUST_BADGE_MIN_W: Px = Px(60.0);
pub(crate) const TRUST_BADGE_MAX_W: Px = Px(124.0);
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
pub(crate) const PANEL_GAP: f32 = 4.0;

pub(crate) const TOP_BAR: f32 = 34.0;
pub(crate) const TOP_BAR_END: f32 = 34.0;
pub(crate) const STRIPE_W: f32 = 32.0;
pub(crate) const STRIPE_BTN: f32 = 24.0;
pub(crate) const STATUS_HEIGHT: f32 = 26.0;
pub(crate) const STATUS_PILL_H: f32 = 20.0;

pub(crate) const WIN_BTN: f32 = 28.0;
pub(crate) const BUTTON_GAP: f32 = 2.0;
pub(crate) const WIN_CONTROLS_W: f32 = 88.0;
pub(crate) const WIN_RIGHT_INSET: f32 = 4.0;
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

pub(crate) const TREE_ROW: f32 = 26.0;
pub(crate) const TREE_INDENT: f32 = 16.0;

pub(crate) const TAB_HEIGHT: f32 = 32.0;
pub(crate) const TAB_UNDERLINE: f32 = 2.0;
pub(crate) const TAB_GAP: f32 = 2.0;
pub(crate) const TAB_MIN_W: f32 = 80.0;
pub(crate) const TAB_MAX_W: f32 = 200.0;
pub(crate) const TAB_FADE: f32 = 24.0;

pub(crate) const SCROLLBAR_HIT: f32 = 12.0;
pub(crate) const THUMB_IDLE: f32 = 6.0;
pub(crate) const THUMB_HOVER: f32 = 9.0;
pub(crate) const MIN_THUMB: f32 = 24.0;
pub(crate) const END_MARGIN: f32 = 6.0;

pub(crate) const RADIUS_SELECTION: f32 = 4.0;
pub(crate) const RADIUS_ROW: f32 = 6.0;
pub(crate) const RADIUS_POPUP: f32 = 8.0;
pub(crate) const RADIUS_PANEL: f32 = 8.0;
pub(crate) const RADIUS_CARD: f32 = 12.0;

pub(crate) const CODE_FONT: f32 = 16.0;
pub(crate) const CODE_LINE_HEIGHT: f32 = 25.0;
pub(crate) const CODE_FONT_MIN: f32 = 12.0;
pub(crate) const CODE_FONT_MAX: f32 = 24.0;
pub(crate) const UI_FONT: f32 = 13.0;
pub(crate) const META_FONT: f32 = 12.0;
pub(crate) const CODE_FONT_PRESETS: [(u8, u8); 5] =
    [(14, 22), (15, 23), (16, 25), (17, 26), (18, 28)];

pub(crate) const ICON_GRID_PX: f32 = 24.0;
pub(crate) const ICON_STROKE_PX: f32 = 1.25;

pub(crate) const WATCH_COALESCE_MS: u64 = 350;
pub(crate) const SEARCH_DELAY_MS: u64 = 300;
pub(crate) const BROWSE_DELAY_MS: u64 = 75;
pub(crate) const TOOLTIP_DELAY_MS: u64 = 500;
pub(crate) const LSP_HOVER_DELAY_MS: u64 = 300;
pub(crate) const BLAME_HOVER_DELAY_MS: u64 = 900;
pub(crate) const COPIED_PILL_MS: u64 = 1500;

// --- Responsive drawer, editor pane, splitter, and pointer metrics ---
pub(crate) const EDITOR_SURFACE_PAD_TOP_PX: f32 = 8.0;
pub(crate) const EDITOR_SURFACE_PAD_BOTTOM_PX: f32 = 8.0;
pub(crate) const EDITOR_SURFACE_PADDING_PX: f32 =
    EDITOR_SURFACE_PAD_TOP_PX + EDITOR_SURFACE_PAD_BOTTOM_PX;
pub(crate) const VERTICAL_CHROME_GAPS_PX: f32 = PANEL_GAP * 2.0;
pub(crate) const EDITOR_ACTUAL_ROW_HEIGHT_PX: f32 = 22.0;
pub(crate) const TERMINAL_CHROME_OVERHEAD_PX: f32 = 108.0;
pub(crate) const TERMINAL_ROW_HEIGHT_PX: f32 = 22.0;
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
pub(crate) const TERMINAL_CELL_WIDTH_FALLBACK_PX: f32 = 8.4;
pub(crate) const LIST_ROW_HEIGHT_PX: f32 = 24.0;

pub(crate) const GRAPH_ROW_HEIGHT_PX: f32 = 24.0;
pub(crate) const GRAPH_CHROME_HEIGHT_PX: f32 = 32.0 + 28.0 + 24.0;

pub(crate) const BENCH_LOGICAL_W: f32 = 2560.0;
pub(crate) const BENCH_LOGICAL_H: f32 = 1440.0;
