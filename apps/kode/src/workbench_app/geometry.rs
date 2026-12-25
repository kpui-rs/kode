// @author kongweiguang
#![deny(unsafe_code)]

//! Single source of truth for Kode v5 compact three-bar rounded-panel layout geometry.
//!
//! All emission, `WM_NCHITTEST` control mapping, splitter hit testing, scroll routing, and
//! tooltip targeting consume `LayoutGeometry::compute` so visual bounds and interactive hit
//! regions can never drift apart.

use kpui::prelude::{DevicePx, Point, Px, Rect, ScaleFactor, Size};
use kpui::types::WindowControlArea;

use crate::workbench_app::input::splitters::SplitterId;
use crate::workbench_app::layout_prefs::PersistedLayoutPrefs;

/// Default initial window size in logical pixels.
#[allow(dead_code, reason = "Canonical v5 constant shared with Wave C consumers")]
pub(crate) const DEFAULT_WINDOW: (f32, f32) = (1280.0, 820.0);
/// Minimum allowed window size in logical pixels.
#[allow(dead_code, reason = "Canonical v5 constant shared with Wave C consumers")]
pub(crate) const MIN_WINDOW: (f32, f32) = (420.0, 300.0);
/// Compact frameless top bar height in logical pixels.
pub(crate) const TOP_BAR: f32 = 34.0;
/// Left and right tool-window stripe width in logical pixels.
pub(crate) const STRIPE_W: f32 = 32.0;
/// Square tool-stripe icon button size in logical pixels.
pub(crate) const STRIPE_BTN: f32 = 24.0;
/// Compact bottom status bar height in logical pixels.
pub(crate) const STATUS_HEIGHT: f32 = 26.0;
/// Editor tab bar height in logical pixels.
pub(crate) const TAB_HEIGHT: f32 = 32.0;
/// Gap between adjacent rounded panels (doubles as splitter hit seam).
pub(crate) const PANEL_GAP: f32 = 4.0;
/// Single-tool dock header height in logical pixels.
pub(crate) const PANEL_HEADER_H: f32 = 30.0;
/// Rounded corner radius scale in logical pixels.
pub(crate) const RADIUS_ROW: f32 = 6.0;
pub(crate) const RADIUS_PANEL: f32 = 8.0;
/// Explorer and tree row metrics aligned with 13px UI font.
pub(crate) const TREE_ROW: f32 = 26.0;
/// Window control button metrics (minimize, maximize/restore, close).
pub(crate) const WIN_BTN: f32 = 28.0;
pub(crate) const BUTTON_GAP: f32 = 2.0;
#[allow(dead_code, reason = "Canonical v5 constant shared with Wave C consumers")]
pub(crate) const WIN_CONTROLS_W: f32 = WIN_BTN * 3.0 + BUTTON_GAP * 2.0;
pub(crate) const WIN_RIGHT_INSET: f32 = 4.0;
/// Gap between topbar action icons (search/settings) and the window control cluster.
pub(crate) const TOPBAR_CONTROLS_GAP: f32 = 8.0;
/// Square topbar action button size (search, settings).
pub(crate) const TOPBAR_ICON_BTN: f32 = 26.0;
/// Left dock defaults and clamp range.
pub(crate) const LEFT_DOCK: f32 = 268.0;
pub(crate) const LEFT_DOCK_MIN: f32 = 180.0;
pub(crate) const LEFT_DOCK_MAX: f32 = 480.0;
/// Right dock defaults and clamp range.
pub(crate) const RIGHT_DOCK: f32 = 288.0;
pub(crate) const RIGHT_DOCK_MIN: f32 = 200.0;
pub(crate) const RIGHT_DOCK_MAX: f32 = 520.0;
/// Bottom dock defaults and minimum heights.
pub(crate) const TERMINAL_DEFAULT: f32 = 240.0;
pub(crate) const TERMINAL_MIN: f32 = 96.0;
pub(crate) const GIT_LOG_DEFAULT: f32 = 332.0;
pub(crate) const GIT_LOG_MIN: f32 = 200.0;
/// Minimum protected center editor bounds; editor is never auto-hidden.
pub(crate) const EDITOR_MIN_W: f32 = 320.0;
pub(crate) const EDITOR_MIN_H: f32 = 96.0;
/// Maximum left-side interactive cluster width reserved in `WM_NCHITTEST`.
pub(crate) const LEFT_CONTROLS_WIDE_MAX: f32 = 340.0;
pub(crate) const LEFT_CONTROLS_COMPACT_MAX: f32 = 216.0;
pub(crate) const COMPACT_BRANCH_THRESHOLD: f32 = 640.0;

/// Inputs affecting responsive panel geometry without mutating persisted preferences.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GeometryInput {
    pub(crate) maximized: bool,
    pub(crate) left_open: bool,
    pub(crate) right_open: bool,
    pub(crate) bottom_open: bool,
    pub(crate) bottom_is_git_log: bool,
    pub(crate) collapse_progress: f32,
}

impl Default for GeometryInput {
    fn default() -> Self {
        Self {
            maximized: false,
            left_open: true,
            right_open: false,
            bottom_open: false,
            bottom_is_git_log: false,
            collapse_progress: 1.0,
        }
    }
}

/// Complete logical-pixel layout snapshot derived once per state or viewport change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LayoutGeometry {
    pub(crate) viewport: Size<Px>,
    pub(crate) maximized: bool,
    pub(crate) top_bar: Rect<Px>,
    pub(crate) main_menu_slot: Rect<Px>,
    pub(crate) search_button: Rect<Px>,
    pub(crate) settings_button: Rect<Px>,
    pub(crate) window_controls: [Rect<Px>; 3],
    pub(crate) left_stripe: Rect<Px>,
    pub(crate) right_stripe: Rect<Px>,
    pub(crate) status_bar: Rect<Px>,
    pub(crate) left_dock: Option<Rect<Px>>,
    pub(crate) right_dock: Option<Rect<Px>>,
    pub(crate) editor_area: Rect<Px>,
    pub(crate) bottom_dock: Option<Rect<Px>>,
    pub(crate) splitters: [Option<(SplitterId, Rect<Px>)>; 3],
}

impl LayoutGeometry {
    /// Computes all frame bars, rounded panel bounds, window controls, and 4px splitter seams.
    #[must_use]
    pub(crate) fn compute(
        viewport: Size<Px>,
        prefs: &PersistedLayoutPrefs,
        input: GeometryInput,
    ) -> Self {
        let vw = finite_non_neg(viewport.width.0);
        let vh = finite_non_neg(viewport.height.0);
        let progress = input.collapse_progress.clamp(0.0, 1.0);
        let top_bar = rect(0.0, 0.0, vw, TOP_BAR.min(vh));
        let main_menu_slot = rect(0.0, 0.0, STRIPE_W.min(vw), TOP_BAR.min(vh));
        let (window_controls, search_button, settings_button) =
            compute_topbar_right(vw, top_bar.size.height.0, input.maximized);

        let body_top = top_bar.size.height.0;
        let status_h = STATUS_HEIGHT.min((vh - body_top).max(0.0));
        let body_h = (vh - body_top - status_h).max(0.0);
        let status_bar = rect(0.0, body_top + body_h, vw, status_h);
        let left_stripe = rect(0.0, body_top, STRIPE_W.min(vw), body_h);
        let right_stripe = rect((vw - STRIPE_W).max(0.0), body_top, STRIPE_W.min(vw), body_h);

        let inner_x = (STRIPE_W + PANEL_GAP).min(vw);
        let inner_w = (vw - 2.0 * (STRIPE_W + PANEL_GAP)).max(0.0);
        let inner_y = body_top + PANEL_GAP.min(body_h);
        let inner_h = (body_h - 2.0 * PANEL_GAP).max(0.0);

        let bottom =
            compute_bottom_split(inner_x, inner_y, inner_w, inner_h, prefs, input, progress);
        let upper = compute_upper_split(
            inner_x,
            inner_y,
            inner_w,
            bottom.upper_h,
            prefs,
            input,
            progress,
        );

        Self {
            viewport: Size::new(Px(vw), Px(vh)),
            maximized: input.maximized,
            top_bar,
            main_menu_slot,
            search_button,
            settings_button,
            window_controls,
            left_stripe,
            right_stripe,
            status_bar,
            left_dock: upper.left_dock,
            right_dock: upper.right_dock,
            editor_area: upper.editor_area,
            bottom_dock: bottom.dock,
            splitters: [upper.left_splitter, upper.right_splitter, bottom.splitter],
        }
    }

    /// Returns the window control classification for a client-relative logical point.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn hit_test_window_control(&self, point: Point<Px>) -> WindowControlArea {
        if contains(self.window_controls[2], point) {
            return WindowControlArea::Close;
        }
        if contains(self.window_controls[1], point) {
            return WindowControlArea::Maximize;
        }
        if contains(self.window_controls[0], point) {
            return WindowControlArea::Minimize;
        }
        if contains(self.main_menu_slot, point)
            || contains(self.search_button, point)
            || contains(self.settings_button, point)
        {
            return WindowControlArea::None;
        }
        if contains(self.top_bar, point) {
            let left_w = if self.viewport.width.0 >= COMPACT_BRANCH_THRESHOLD {
                LEFT_CONTROLS_WIDE_MAX
            } else {
                LEFT_CONTROLS_COMPACT_MAX
            };
            if point.x.0 < left_w.min(self.search_button.origin.x.0) {
                WindowControlArea::None
            } else {
                WindowControlArea::Drag
            }
        } else {
            WindowControlArea::None
        }
    }

    /// Builds Z-ordered client-relative physical regions for `RuntimeHost::publish_hit_test_map`.
    #[must_use]
    pub(crate) fn to_hit_test_regions(
        self,
        scale_factor: ScaleFactor,
    ) -> Vec<(Rect<DevicePx>, WindowControlArea)> {
        let scale = scale_factor.value();
        if !scale.is_finite() || scale <= 0.0 || self.viewport.width.0 <= 0.0 {
            return Vec::new();
        }
        let mut regions = Vec::with_capacity(7);
        regions.push((to_device(self.top_bar, scale), WindowControlArea::Drag));
        let left_w = (if self.viewport.width.0 >= COMPACT_BRANCH_THRESHOLD {
            LEFT_CONTROLS_WIDE_MAX
        } else {
            LEFT_CONTROLS_COMPACT_MAX
        })
        .min(self.search_button.origin.x.0)
        .max(self.main_menu_slot.size.width.0);
        regions.push((
            to_device(rect(0.0, 0.0, left_w, self.top_bar.size.height.0), scale),
            WindowControlArea::None,
        ));
        regions.push((to_device(self.search_button, scale), WindowControlArea::None));
        regions.push((to_device(self.settings_button, scale), WindowControlArea::None));
        regions.push((
            to_device(self.window_controls[0], scale),
            WindowControlArea::Minimize,
        ));
        regions.push((
            to_device(self.window_controls[1], scale),
            WindowControlArea::Maximize,
        ));
        regions.push((
            to_device(self.window_controls[2], scale),
            WindowControlArea::Close,
        ));
        regions
    }

    /// Returns the 4px splitter seam rectangle for `id`, if visible in the current layout.
    #[must_use]
    pub(crate) fn splitter_rect(&self, id: SplitterId) -> Option<Rect<Px>> {
        self.splitters
            .into_iter()
            .flatten()
            .find_map(|(sid, r)| (sid == id).then_some(r))
    }

    /// Returns the total right-hand topbar area reserved for controls (search, settings, window buttons).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn topbar_right_reserved_width(&self) -> f32 {
        (self.viewport.width.0 - self.search_button.origin.x.0).max(0.0)
    }
}

fn compute_topbar_right(
    vw: f32,
    top_h: f32,
    maximized: bool,
) -> ([Rect<Px>; 3], Rect<Px>, Rect<Px>) {
    let inset = if maximized { 0.0 } else { WIN_RIGHT_INSET };
    let btn_y = ((top_h - WIN_BTN) * 0.5).max(0.0);
    let close_x = (vw - inset - WIN_BTN).max(0.0);
    let max_x = (close_x - BUTTON_GAP - WIN_BTN).max(0.0);
    let min_x = (max_x - BUTTON_GAP - WIN_BTN).max(0.0);
    let close = if maximized {
        // Extend Close to the top-right screen corner when maximized (Fitts's law).
        rect(close_x, 0.0, (vw - close_x).max(WIN_BTN), top_h)
    } else {
        rect(close_x, btn_y, WIN_BTN, WIN_BTN.min(top_h))
    };
    let max = rect(max_x, btn_y, WIN_BTN, WIN_BTN.min(top_h));
    let min = rect(min_x, btn_y, WIN_BTN, WIN_BTN.min(top_h));
    let icon_y = ((top_h - TOPBAR_ICON_BTN) * 0.5).max(0.0);
    let settings_x = (min_x - TOPBAR_CONTROLS_GAP - TOPBAR_ICON_BTN).max(0.0);
    let search_x = (settings_x - BUTTON_GAP - TOPBAR_ICON_BTN).max(0.0);
    (
        [min, max, close],
        rect(search_x, icon_y, TOPBAR_ICON_BTN, TOPBAR_ICON_BTN.min(top_h)),
        rect(settings_x, icon_y, TOPBAR_ICON_BTN, TOPBAR_ICON_BTN.min(top_h)),
    )
}

struct BottomSplit {
    upper_h: f32,
    dock: Option<Rect<Px>>,
    splitter: Option<(SplitterId, Rect<Px>)>,
}

struct UpperSplit {
    left_dock: Option<Rect<Px>>,
    right_dock: Option<Rect<Px>>,
    editor_area: Rect<Px>,
    left_splitter: Option<(SplitterId, Rect<Px>)>,
    right_splitter: Option<(SplitterId, Rect<Px>)>,
}

fn compute_bottom_split(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    prefs: &PersistedLayoutPrefs,
    input: GeometryInput,
    progress: f32,
) -> BottomSplit {
    if !input.bottom_open || prefs.all_hidden || h <= 0.0 {
        return BottomSplit {
            upper_h: h,
            dock: None,
            splitter: None,
        };
    }
    let desired = if input.bottom_is_git_log {
        prefs.git_log_height_px.max(GIT_LOG_MIN)
    } else {
        prefs.terminal_height_px.max(TERMINAL_MIN)
    } * progress;
    let max_bottom = (h - PANEL_GAP - EDITOR_MIN_H).max(0.0);
    let eff_bottom = desired.min(max_bottom);
    if eff_bottom <= 0.0 {
        return BottomSplit {
            upper_h: h,
            dock: None,
            splitter: None,
        };
    }
    let upper_h = (h - PANEL_GAP - eff_bottom).max(EDITOR_MIN_H.min(h));
    let bottom_y = y + upper_h + PANEL_GAP;
    let actual_bottom = (y + h - bottom_y).max(0.0);
    if actual_bottom <= 0.0 {
        return BottomSplit {
            upper_h: h,
            dock: None,
            splitter: None,
        };
    }
    BottomSplit {
        upper_h,
        dock: Some(rect(x, bottom_y, w, actual_bottom)),
        splitter: Some((SplitterId::BottomDrawer, rect(x, y + upper_h, w, PANEL_GAP))),
    }
}

fn compute_upper_split(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    prefs: &PersistedLayoutPrefs,
    input: GeometryInput,
    progress: f32,
) -> UpperSplit {
    let want_left = input.left_open && !prefs.all_hidden;
    let want_right = input.right_open && !prefs.all_hidden;
    let raw_left = prefs.left_dock_width_px.clamp(LEFT_DOCK_MIN, LEFT_DOCK_MAX) * progress;
    let raw_right = prefs
        .right_dock_width_px
        .clamp(RIGHT_DOCK_MIN, RIGHT_DOCK_MAX)
        * progress;

    let (eff_left, eff_right) = if want_left && want_right {
        if w >= LEFT_DOCK_MIN + RIGHT_DOCK_MIN + 2.0 * PANEL_GAP + EDITOR_MIN_W {
            let max_left = (w - EDITOR_MIN_W - 2.0 * PANEL_GAP - RIGHT_DOCK_MIN).clamp(LEFT_DOCK_MIN, LEFT_DOCK_MAX);
            let l = raw_left.min(max_left);
            let max_right = (w - EDITOR_MIN_W - 2.0 * PANEL_GAP - l).clamp(RIGHT_DOCK_MIN, RIGHT_DOCK_MAX);
            (l, raw_right.min(max_right))
        } else if w >= LEFT_DOCK_MIN + PANEL_GAP + EDITOR_MIN_W {
            let max_left = (w - EDITOR_MIN_W - PANEL_GAP).clamp(LEFT_DOCK_MIN, LEFT_DOCK_MAX);
            (raw_left.min(max_left), 0.0)
        } else {
            (0.0, 0.0)
        }
    } else if want_left && w >= LEFT_DOCK_MIN + PANEL_GAP + EDITOR_MIN_W {
        let max_left = (w - EDITOR_MIN_W - PANEL_GAP).clamp(LEFT_DOCK_MIN, LEFT_DOCK_MAX);
        (raw_left.min(max_left), 0.0)
    } else if want_right && w >= RIGHT_DOCK_MIN + PANEL_GAP + EDITOR_MIN_W {
        let max_right = (w - EDITOR_MIN_W - PANEL_GAP).clamp(RIGHT_DOCK_MIN, RIGHT_DOCK_MAX);
        (0.0, raw_right.min(max_right))
    } else {
        (0.0, 0.0)
    };

    let mut ed_x = x;
    let mut ed_w = w;
    let mut left_dock = None;
    let mut left_splitter = None;
    if eff_left > 0.0 {
        left_dock = Some(rect(x, y, eff_left, h));
        left_splitter = Some((SplitterId::LeftDock, rect(x + eff_left, y, PANEL_GAP, h)));
        ed_x += eff_left + PANEL_GAP;
        ed_w = (ed_w - eff_left - PANEL_GAP).max(0.0);
    }
    let mut right_dock = None;
    let mut right_splitter = None;
    if eff_right > 0.0 {
        let rx = x + w - eff_right;
        right_dock = Some(rect(rx, y, eff_right, h));
        right_splitter = Some((SplitterId::RightDock, rect(rx - PANEL_GAP, y, PANEL_GAP, h)));
        ed_w = (ed_w - eff_right - PANEL_GAP).max(0.0);
    }
    UpperSplit {
        left_dock,
        right_dock,
        editor_area: rect(ed_x, y, ed_w, h),
        left_splitter,
        right_splitter,
    }
}

fn finite_non_neg(value: f32) -> f32 {
    if value.is_finite() { value.max(0.0) } else { 0.0 }
}

const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect<Px> {
    Rect::from_xywh(x, y, w, h)
}

#[cfg(test)]
fn contains(r: Rect<Px>, p: Point<Px>) -> bool {
    p.x.0 >= r.origin.x.0
        && p.x.0 < r.origin.x.0 + r.size.width.0
        && p.y.0 >= r.origin.y.0
        && p.y.0 < r.origin.y.0 + r.size.height.0
}

fn to_device(r: Rect<Px>, scale: f64) -> Rect<DevicePx> {
    let x0 = (f64::from(r.origin.x.0) * scale).round() as i32;
    let y0 = (f64::from(r.origin.y.0) * scale).round() as i32;
    let x1 = (f64::from(r.origin.x.0 + r.size.width.0) * scale).round() as i32;
    let y1 = (f64::from(r.origin.y.0 + r.size.height.0) * scale).round() as i32;
    Rect {
        origin: Point::new(DevicePx(x0), DevicePx(y0)),
        size: Size::new(DevicePx((x1 - x0).max(0)), DevicePx((y1 - y0).max(0))),
    }
}

#[cfg(test)]
#[path = "geometry/tests.rs"]
mod tests;
