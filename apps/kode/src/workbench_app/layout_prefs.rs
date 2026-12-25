// @author kongweiguang
#![deny(unsafe_code)]

//! Persisted user layout preferences and pure responsive viewport clamping.
//!
//! Viewport narrowing clamps only the effective render-time sizes and never mutates
//! the user's persisted dock widths or drawer height. JSONC updates are written only
//! when explicitly requested (for example, on splitter pointer-up).

#[cfg(test)]
use kode_core::workbench::update_jsonc_setting;
use kode_core::workbench::{JsonValue, JsoncParser};

use crate::workbench_app::geometry::{
    EDITOR_MIN_H, EDITOR_MIN_W, GIT_LOG_DEFAULT, LEFT_DOCK, LEFT_DOCK_MAX, LEFT_DOCK_MIN,
    PANEL_GAP, RIGHT_DOCK, RIGHT_DOCK_MAX, RIGHT_DOCK_MIN, STRIPE_W, TERMINAL_DEFAULT,
    TERMINAL_MIN,
};
use crate::workbench_app::shell_state::{
    DIFF_TOOLBAR_HEIGHT_PX, STATUSBAR_HEIGHT_PX, SettingsState, SideDockVisibility,
    TOPBAR_HEIGHT_PX, VERTICAL_CHROME_GAPS_PX,
};

/// Visibility flags for the side panes inside the bottom Git log split view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GitPaneVisibility {
    pub(crate) refs_visible: bool,
    pub(crate) details_visible: bool,
}

/// Mirrors `shell_state::drawer::SINGLE_DOCK_WIDTH_PX`.
const SINGLE_DOCK_WIDTH_PX: f32 = 860.0;

/// Default left side dock width in logical pixels.
pub(crate) const DEFAULT_LEFT_DOCK_WIDTH_PX: f32 = LEFT_DOCK;
/// Minimum left side dock width when visible in logical pixels.
pub(crate) const MIN_LEFT_DOCK_WIDTH_PX: f32 = LEFT_DOCK_MIN;
/// Maximum persisted left side dock width in logical pixels.
pub(crate) const MAX_LEFT_DOCK_WIDTH_PX: f32 = LEFT_DOCK_MAX;

/// Default right side dock width in logical pixels.
pub(crate) const DEFAULT_RIGHT_DOCK_WIDTH_PX: f32 = RIGHT_DOCK;
/// Minimum right side dock width when visible in logical pixels.
pub(crate) const MIN_RIGHT_DOCK_WIDTH_PX: f32 = RIGHT_DOCK_MIN;
/// Maximum persisted right side dock width in logical pixels.
pub(crate) const MAX_RIGHT_DOCK_WIDTH_PX: f32 = RIGHT_DOCK_MAX;

/// Default split-mode bottom drawer height in logical pixels.
pub(crate) const DEFAULT_BOTTOM_DRAWER_HEIGHT_PX: f32 = TERMINAL_DEFAULT;
/// Minimum split-mode bottom drawer height in logical pixels.
pub(crate) const MIN_BOTTOM_DRAWER_HEIGHT_PX: f32 = TERMINAL_MIN;
/// Maximum persisted bottom drawer height in logical pixels.
pub(crate) const MAX_BOTTOM_DRAWER_HEIGHT_PX: f32 = 600.0;

/// Default Git log refs sidebar width in logical pixels.
pub(crate) const DEFAULT_GIT_REFS_WIDTH_PX: f32 = 164.0;
/// Minimum Git log refs sidebar width when visible in logical pixels.
pub(crate) const MIN_GIT_REFS_WIDTH_PX: f32 = 110.0;
/// Maximum persisted Git log refs sidebar width in logical pixels.
pub(crate) const MAX_GIT_REFS_WIDTH_PX: f32 = 360.0;

/// Default Git log commit details pane width in logical pixels.
pub(crate) const DEFAULT_GIT_DETAILS_WIDTH_PX: f32 = 300.0;
/// Minimum Git log commit details pane width when visible in logical pixels.
pub(crate) const MIN_GIT_DETAILS_WIDTH_PX: f32 = 180.0;
/// Maximum persisted Git log commit details pane width in logical pixels.
pub(crate) const MAX_GIT_DETAILS_WIDTH_PX: f32 = 560.0;

/// Minimum center editor width guaranteed by responsive clamping and splitter drags.
pub(crate) const MIN_CENTER_EDITOR_WIDTH_PX: f32 = EDITOR_MIN_W;
/// Outer tool-window stripe width on each horizontal edge of the workbench.
pub(crate) const STRIPE_WIDTH_PX: f32 = STRIPE_W;
/// Gap reserved for each dock or Git log splitter seam between adjacent panes.
pub(crate) const DOCK_SPLITTER_GAP_PX: f32 = PANEL_GAP;
/// Left icon rail width inside the Git log bottom view.
pub(crate) const GIT_LOG_RAIL_PX: f32 = 28.0;
/// Minimum Git graph column width protected when resizing refs or details panes.
pub(crate) const MIN_GIT_GRAPH_WIDTH_PX: f32 = 220.0;

/// JSONC key for the left dock width preference.
pub(crate) const KEY_LEFT_DOCK_WIDTH: &str = "workbench.layout.leftDockWidth";
/// JSONC key for the right dock width preference.
pub(crate) const KEY_RIGHT_DOCK_WIDTH: &str = "workbench.layout.rightDockWidth";
/// JSONC key for the bottom drawer height preference.
pub(crate) const KEY_BOTTOM_DRAWER_HEIGHT: &str = "workbench.layout.bottomDrawerHeight";
/// JSONC key for the Git log refs sidebar width preference.
pub(crate) const KEY_GIT_REFS_WIDTH: &str = "workbench.layout.gitRefsWidth";
/// JSONC key for the Git log details pane width preference.
pub(crate) const KEY_GIT_DETAILS_WIDTH: &str = "workbench.layout.gitDetailsWidth";

/// User-chosen dock and pane dimensions persisted under `workbench.layout.*`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PersistedLayoutPrefs {
    pub(crate) left_dock_width_px: f32,
    pub(crate) right_dock_width_px: f32,
    pub(crate) bottom_drawer_height_px: f32,
    pub(crate) terminal_height_px: f32,
    pub(crate) git_log_height_px: f32,
    pub(crate) git_refs_width_px: f32,
    pub(crate) git_details_width_px: f32,
    pub(crate) all_hidden: bool,
}

impl Default for PersistedLayoutPrefs {
    fn default() -> Self {
        Self {
            left_dock_width_px: DEFAULT_LEFT_DOCK_WIDTH_PX,
            right_dock_width_px: DEFAULT_RIGHT_DOCK_WIDTH_PX,
            bottom_drawer_height_px: DEFAULT_BOTTOM_DRAWER_HEIGHT_PX,
            terminal_height_px: TERMINAL_DEFAULT,
            git_log_height_px: GIT_LOG_DEFAULT,
            git_refs_width_px: DEFAULT_GIT_REFS_WIDTH_PX,
            git_details_width_px: DEFAULT_GIT_DETAILS_WIDTH_PX,
            all_hidden: false,
        }
    }
}

impl PersistedLayoutPrefs {
    /// Returns a copy with every field made finite and clamped to its supported range.
    #[must_use]
    pub(crate) fn sanitized(self) -> Self {
        Self {
            left_dock_width_px: clamp_or_default(
                self.left_dock_width_px,
                MIN_LEFT_DOCK_WIDTH_PX,
                MAX_LEFT_DOCK_WIDTH_PX,
                DEFAULT_LEFT_DOCK_WIDTH_PX,
            ),
            right_dock_width_px: clamp_or_default(
                self.right_dock_width_px,
                MIN_RIGHT_DOCK_WIDTH_PX,
                MAX_RIGHT_DOCK_WIDTH_PX,
                DEFAULT_RIGHT_DOCK_WIDTH_PX,
            ),
            bottom_drawer_height_px: clamp_or_default(
                self.bottom_drawer_height_px,
                MIN_BOTTOM_DRAWER_HEIGHT_PX,
                MAX_BOTTOM_DRAWER_HEIGHT_PX,
                DEFAULT_BOTTOM_DRAWER_HEIGHT_PX,
            ),
            terminal_height_px: clamp_or_default(
                self.terminal_height_px,
                MIN_BOTTOM_DRAWER_HEIGHT_PX,
                MAX_BOTTOM_DRAWER_HEIGHT_PX,
                TERMINAL_DEFAULT,
            ),
            git_log_height_px: clamp_or_default(
                self.git_log_height_px,
                MIN_BOTTOM_DRAWER_HEIGHT_PX,
                MAX_BOTTOM_DRAWER_HEIGHT_PX,
                GIT_LOG_DEFAULT,
            ),
            git_refs_width_px: clamp_or_default(
                self.git_refs_width_px,
                MIN_GIT_REFS_WIDTH_PX,
                MAX_GIT_REFS_WIDTH_PX,
                DEFAULT_GIT_REFS_WIDTH_PX,
            ),
            git_details_width_px: clamp_or_default(
                self.git_details_width_px,
                MIN_GIT_DETAILS_WIDTH_PX,
                MAX_GIT_DETAILS_WIDTH_PX,
                DEFAULT_GIT_DETAILS_WIDTH_PX,
            ),
            all_hidden: self.all_hidden,
        }
    }

    /// Computes the responsive left dock width without mutating persisted preferences.
    ///
    /// Guarantees the center editor always keeps at least `MIN_CENTER_EDITOR_WIDTH_PX`.
    /// When both docks are requested below `SINGLE_DOCK_WIDTH_PX`, matches the existing
    /// shell policy by letting the left dock stay visible while the right dock collapses.
    #[must_use]
    pub(crate) fn effective_left_width(
        &self,
        viewport_width: f32,
        docks: SideDockVisibility,
    ) -> f32 {
        if !docks.left || !viewport_width.is_finite() {
            return 0.0;
        }
        let body = (viewport_width - 2.0 * STRIPE_WIDTH_PX).max(0.0);
        let right_reserve = if docks.right && viewport_width >= SINGLE_DOCK_WIDTH_PX {
            MIN_RIGHT_DOCK_WIDTH_PX + DOCK_SPLITTER_GAP_PX
        } else {
            0.0
        };
        let max_w = (body - MIN_CENTER_EDITOR_WIDTH_PX - DOCK_SPLITTER_GAP_PX - right_reserve)
            .clamp(0.0, MAX_LEFT_DOCK_WIDTH_PX);
        if max_w < MIN_LEFT_DOCK_WIDTH_PX {
            return 0.0;
        }
        clamp_or_default(
            self.left_dock_width_px,
            MIN_LEFT_DOCK_WIDTH_PX,
            max_w,
            DEFAULT_LEFT_DOCK_WIDTH_PX.min(max_w),
        )
    }

    /// Computes the responsive right dock width without mutating persisted preferences.
    ///
    /// Reserves the effective left dock width and `MIN_CENTER_EDITOR_WIDTH_PX` first so
    /// narrowing the window never squeezes the editor below its usable width.
    #[must_use]
    pub(crate) fn effective_right_width(
        &self,
        viewport_width: f32,
        docks: SideDockVisibility,
    ) -> f32 {
        if !docks.right || !viewport_width.is_finite() {
            return 0.0;
        }
        if docks.left && viewport_width < SINGLE_DOCK_WIDTH_PX {
            return 0.0;
        }
        let eff_left = self.effective_left_width(viewport_width, docks);
        let left_used = if eff_left > 0.0 {
            eff_left + DOCK_SPLITTER_GAP_PX
        } else {
            0.0
        };
        let body = (viewport_width - 2.0 * STRIPE_WIDTH_PX).max(0.0);
        let max_w = (body - MIN_CENTER_EDITOR_WIDTH_PX - DOCK_SPLITTER_GAP_PX - left_used)
            .clamp(0.0, MAX_RIGHT_DOCK_WIDTH_PX);
        if max_w < MIN_RIGHT_DOCK_WIDTH_PX {
            return 0.0;
        }
        clamp_or_default(
            self.right_dock_width_px,
            MIN_RIGHT_DOCK_WIDTH_PX,
            max_w,
            DEFAULT_RIGHT_DOCK_WIDTH_PX.min(max_w),
        )
    }

    /// Computes the responsive split-mode bottom drawer height without mutating preferences.
    ///
    /// Aligns the upper editor reserve with `shell_state::drawer::drawer_threshold` so
    /// split view always leaves room for `MIN_EDITOR_LINES` visible code lines.
    #[must_use]
    pub(crate) fn effective_bottom_height(
        &self,
        viewport_height: f32,
        diff_toolbar_active: bool,
    ) -> f32 {
        if !viewport_height.is_finite() {
            return MIN_BOTTOM_DRAWER_HEIGHT_PX;
        }
        let diff_extra = if diff_toolbar_active {
            DIFF_TOOLBAR_HEIGHT_PX
        } else {
            0.0
        };
        let fixed_chrome =
            TOPBAR_HEIGHT_PX + STATUSBAR_HEIGHT_PX + VERTICAL_CHROME_GAPS_PX + diff_extra;
        let body_h = (viewport_height - fixed_chrome).max(0.0);
        let max_h = (body_h - PANEL_GAP - EDITOR_MIN_H)
            .clamp(0.0, MAX_BOTTOM_DRAWER_HEIGHT_PX);
        let min_h = MIN_BOTTOM_DRAWER_HEIGHT_PX.min(max_h);
        clamp_or_default(
            self.bottom_drawer_height_px,
            min_h,
            max_h.max(min_h),
            DEFAULT_BOTTOM_DRAWER_HEIGHT_PX.clamp(min_h, max_h.max(min_h)),
        )
    }

    /// Computes the responsive Git log refs pane width without mutating preferences.
    #[must_use]
    pub(crate) fn effective_git_refs_width(
        &self,
        viewport_width: f32,
        panes: GitPaneVisibility,
    ) -> f32 {
        if !panes.refs_visible || !viewport_width.is_finite() {
            return 0.0;
        }
        let git_body = (viewport_width - 2.0 * STRIPE_WIDTH_PX - GIT_LOG_RAIL_PX).max(0.0);
        let details_reserve = if panes.details_visible {
            MIN_GIT_DETAILS_WIDTH_PX + DOCK_SPLITTER_GAP_PX
        } else {
            0.0
        };
        let max_w = (git_body - MIN_GIT_GRAPH_WIDTH_PX - DOCK_SPLITTER_GAP_PX - details_reserve)
            .clamp(0.0, MAX_GIT_REFS_WIDTH_PX);
        if max_w < MIN_GIT_REFS_WIDTH_PX {
            return 0.0;
        }
        clamp_or_default(
            self.git_refs_width_px,
            MIN_GIT_REFS_WIDTH_PX,
            max_w,
            DEFAULT_GIT_REFS_WIDTH_PX.min(max_w),
        )
    }

    /// Computes the responsive Git log details pane width without mutating preferences.
    #[must_use]
    pub(crate) fn effective_git_details_width(
        &self,
        viewport_width: f32,
        panes: GitPaneVisibility,
    ) -> f32 {
        if !panes.details_visible || !viewport_width.is_finite() {
            return 0.0;
        }
        let eff_refs = self.effective_git_refs_width(viewport_width, panes);
        let refs_used = if eff_refs > 0.0 {
            eff_refs + DOCK_SPLITTER_GAP_PX
        } else {
            0.0
        };
        let git_body = (viewport_width - 2.0 * STRIPE_WIDTH_PX - GIT_LOG_RAIL_PX).max(0.0);
        let max_w = (git_body - MIN_GIT_GRAPH_WIDTH_PX - DOCK_SPLITTER_GAP_PX - refs_used)
            .clamp(0.0, MAX_GIT_DETAILS_WIDTH_PX);
        if max_w < MIN_GIT_DETAILS_WIDTH_PX {
            return 0.0;
        }
        clamp_or_default(
            self.git_details_width_px,
            MIN_GIT_DETAILS_WIDTH_PX,
            max_w,
            DEFAULT_GIT_DETAILS_WIDTH_PX.min(max_w),
        )
    }

    /// Parses `workbench.layout.*` values from JSONC, tolerating missing, invalid, or
    /// out-of-range fields by falling back to defaults or clamping.
    #[must_use]
    pub(crate) fn load_from_jsonc(source: &str) -> Self {
        let Ok(parsed) = JsoncParser.parse(source) else {
            return Self::default();
        };
        let bottom_h = read_clamped_px(
            &parsed,
            KEY_BOTTOM_DRAWER_HEIGHT,
            MIN_BOTTOM_DRAWER_HEIGHT_PX,
            MAX_BOTTOM_DRAWER_HEIGHT_PX,
            DEFAULT_BOTTOM_DRAWER_HEIGHT_PX,
        );
        Self {
            left_dock_width_px: read_clamped_px(
                &parsed,
                KEY_LEFT_DOCK_WIDTH,
                MIN_LEFT_DOCK_WIDTH_PX,
                MAX_LEFT_DOCK_WIDTH_PX,
                DEFAULT_LEFT_DOCK_WIDTH_PX,
            ),
            right_dock_width_px: read_clamped_px(
                &parsed,
                KEY_RIGHT_DOCK_WIDTH,
                MIN_RIGHT_DOCK_WIDTH_PX,
                MAX_RIGHT_DOCK_WIDTH_PX,
                DEFAULT_RIGHT_DOCK_WIDTH_PX,
            ),
            bottom_drawer_height_px: bottom_h,
            terminal_height_px: bottom_h,
            git_log_height_px: GIT_LOG_DEFAULT,
            git_refs_width_px: read_clamped_px(
                &parsed,
                KEY_GIT_REFS_WIDTH,
                MIN_GIT_REFS_WIDTH_PX,
                MAX_GIT_REFS_WIDTH_PX,
                DEFAULT_GIT_REFS_WIDTH_PX,
            ),
            git_details_width_px: read_clamped_px(
                &parsed,
                KEY_GIT_DETAILS_WIDTH,
                MIN_GIT_DETAILS_WIDTH_PX,
                MAX_GIT_DETAILS_WIDTH_PX,
                DEFAULT_GIT_DETAILS_WIDTH_PX,
            ),
            all_hidden: false,
        }
    }

    /// Loads layout preferences from the live JSONC buffer inside `SettingsState`.
    #[must_use]
    pub(crate) fn from_settings_state(settings: &SettingsState) -> Self {
        Self::load_from_jsonc(&settings.jsonc_source)
    }

    /// Returns the five `(key, rounded_px_literal)` pairs written on explicit persistence.
    #[must_use]
    pub(crate) fn jsonc_entries(&self) -> [(&'static str, String); 5] {
        let s = self.sanitized();
        [
            (KEY_LEFT_DOCK_WIDTH, format_px_literal(s.left_dock_width_px)),
            (
                KEY_RIGHT_DOCK_WIDTH,
                format_px_literal(s.right_dock_width_px),
            ),
            (
                KEY_BOTTOM_DRAWER_HEIGHT,
                format_px_literal(s.bottom_drawer_height_px),
            ),
            (KEY_GIT_REFS_WIDTH, format_px_literal(s.git_refs_width_px)),
            (
                KEY_GIT_DETAILS_WIDTH,
                format_px_literal(s.git_details_width_px),
            ),
        ]
    }

    /// Persists only changed `workbench.layout.*` keys into `settings` preserving JSONC comments.
    ///
    /// Call this only from explicit user commit boundaries such as splitter pointer-up,
    /// never during responsive viewport resize clamping.
    pub(crate) fn save_to_settings_state(
        &self,
        settings: &mut SettingsState,
    ) -> Result<(), String> {
        let existing = Self::from_settings_state(settings).jsonc_entries();
        for ((key, next_val), (_, prev_val)) in self.jsonc_entries().into_iter().zip(existing) {
            if next_val != prev_val {
                settings.apply_jsonc_update(key, &next_val)?;
            }
        }
        Ok(())
    }
}

/// Applies all `workbench.layout.*` keys to a comment-preserving JSONC document string.
///
/// Intended for explicit save paths (such as pointer-up) and headless persistence checks.
#[cfg(test)]
pub(crate) fn apply_layout_prefs_jsonc(
    source: &str,
    prefs: &PersistedLayoutPrefs,
) -> Result<String, String> {
    let mut current = source.to_string();
    for (key, literal) in prefs.jsonc_entries() {
        current = update_jsonc_setting(&current, key, &literal)
            .map_err(|error| format!("JSONC layout update failed for '{key}': {error:?}"))?;
    }
    Ok(current)
}

/// Clamps finite values to `[min, max]` and falls back to `default` for NaN/Inf.
fn clamp_or_default(value: f32, min: f32, max: f32, default: f32) -> f32 {
    if !value.is_finite() {
        return default;
    }
    value.clamp(min, max)
}

/// Reads a numeric JSONC field as a clamped finite `f32`, preserving `default` on bad input.
fn read_clamped_px(root: &JsonValue, key: &str, min: f32, max: f32, default: f32) -> f32 {
    root.get(key)
        .and_then(JsonValue::as_f64)
        .filter(|value| value.is_finite())
        .map_or(default, |value| (value as f32).clamp(min, max))
}

/// Formats a sanitized pixel dimension as a compact integer JSON number literal.
fn format_px_literal(value: f32) -> String {
    let rounded = if value.is_finite() {
        value.max(0.0).round() as u32
    } else {
        0
    };
    rounded.to_string()
}

#[cfg(test)]
mod tests;
