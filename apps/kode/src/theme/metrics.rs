// @author kongweiguang
#![deny(unsafe_code)]

//! Single source of truth for approved Kode v5 logical pixel geometry, type scales, and timings.

// Window bounds and panel spacing.
pub(crate) const DEFAULT_WINDOW_W: f32 = 1280.0;
pub(crate) const DEFAULT_WINDOW_H: f32 = 820.0;
pub(crate) const MIN_WINDOW_W: f32 = 420.0;
pub(crate) const MIN_WINDOW_H: f32 = 300.0;
pub(crate) const PANEL_GAP: f32 = 4.0;

// Three-bar shell heights and widths.
pub(crate) const TOP_BAR: f32 = 34.0;
pub(crate) const TOP_BAR_END: f32 = 34.0;
pub(crate) const STRIPE_W: f32 = 32.0;
pub(crate) const STRIPE_BTN: f32 = 24.0;
pub(crate) const STATUS_HEIGHT: f32 = 26.0;
pub(crate) const STATUS_PILL_H: f32 = 20.0;

// Window caption controls (3 * 28 + 2 * 2 = 88 px).
pub(crate) const WIN_BTN: f32 = 28.0;
pub(crate) const BUTTON_GAP: f32 = 2.0;
pub(crate) const WIN_CONTROLS_W: f32 = 88.0;
pub(crate) const WIN_RIGHT_INSET: f32 = 4.0;
pub(crate) const WIN_RIGHT_INSET_MAXIMIZED: f32 = 0.0;

// Dock sizes and bounds.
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

// Explorer tree metrics.
pub(crate) const TREE_ROW: f32 = 26.0;
pub(crate) const TREE_INDENT: f32 = 16.0;

// Tab bar metrics.
pub(crate) const TAB_HEIGHT: f32 = 32.0;
pub(crate) const TAB_UNDERLINE: f32 = 2.0;
pub(crate) const TAB_GAP: f32 = 2.0;
pub(crate) const TAB_MIN_W: f32 = 80.0;
pub(crate) const TAB_MAX_W: f32 = 200.0;
pub(crate) const TAB_FADE: f32 = 24.0;

// Overlay scrollbar geometry.
pub(crate) const SCROLLBAR_HIT: f32 = 12.0;
pub(crate) const THUMB_IDLE: f32 = 6.0;
pub(crate) const THUMB_HOVER: f32 = 9.0;
pub(crate) const MIN_THUMB: f32 = 24.0;
pub(crate) const END_MARGIN: f32 = 6.0;

// Corner radii ladder.
pub(crate) const RADIUS_SELECTION: f32 = 4.0;
pub(crate) const RADIUS_ROW: f32 = 6.0;
pub(crate) const RADIUS_POPUP: f32 = 8.0;
pub(crate) const RADIUS_PANEL: f32 = 8.0;
pub(crate) const RADIUS_CARD: f32 = 12.0;

// Typography scale (default code 16/25 px, UI 13 px, metadata 12 px).
pub(crate) const CODE_FONT: f32 = 16.0;
pub(crate) const CODE_LINE_HEIGHT: f32 = 25.0;
pub(crate) const CODE_FONT_MIN: f32 = 12.0;
pub(crate) const CODE_FONT_MAX: f32 = 24.0;
pub(crate) const UI_FONT: f32 = 13.0;
pub(crate) const META_FONT: f32 = 12.0;
pub(crate) const CODE_FONT_PRESETS: [(u8, u8); 5] =
    [(14, 22), (15, 23), (16, 25), (17, 26), (18, 28)];

// Canonical vector icon grid metrics.
pub(crate) const ICON_GRID_PX: f32 = 24.0;
pub(crate) const ICON_STROKE_PX: f32 = 1.25;

// Interaction and background coalescing timings (milliseconds).
pub(crate) const WATCH_COALESCE_MS: u64 = 350;
pub(crate) const SEARCH_DELAY_MS: u64 = 300;
pub(crate) const BROWSE_DELAY_MS: u64 = 75;
pub(crate) const TOOLTIP_DELAY_MS: u64 = 500;
pub(crate) const LSP_HOVER_DELAY_MS: u64 = 300;
pub(crate) const BLAME_HOVER_DELAY_MS: u64 = 900;
pub(crate) const COPIED_PILL_MS: u64 = 1500;
