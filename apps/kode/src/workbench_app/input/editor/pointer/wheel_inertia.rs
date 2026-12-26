// @author kongweiguang
#![deny(unsafe_code)]

//! Exponential wheel-scroll inertia and precision-touchpad sub-pixel delta smoothing
//! for the Kode editor (`WP-P7-MOUSE`), backed by `kpui::types::wheel_inertia::WheelInertia`.

use kpui::types::wheel_inertia::{DEFAULT_INERTIA_TAU_SECS, WheelInertia};

/// Fraction of each immediate wheel delta carried into the exponential inertia tail.
pub(crate) const INERTIA_CARRY_GAIN: f64 = 0.35;
/// Exponential deceleration time constant in seconds (`~140ms` crisp settle like Winc/Zed).
pub(crate) const INERTIA_TAU_SECS: f64 = DEFAULT_INERTIA_TAU_SECS;
/// Maximum step interval (`s`) clamped so paused frames never leap across the document.
pub(crate) const MAX_INERTIA_DT_SECS: f64 = 0.05;

/// Tracks decaying vertical inertial scroll velocity driven by wheel impulses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WheelInertiaState {
    inner: WheelInertia,
    last_tick_ms: Option<u64>,
    #[cfg(test)]
    last_velocity_sign: f64,
}

impl Default for WheelInertiaState {
    fn default() -> Self {
        Self {
            inner: WheelInertia::new(INERTIA_TAU_SECS, INERTIA_CARRY_GAIN),
            last_tick_ms: None,
            #[cfg(test)]
            last_velocity_sign: 0.0,
        }
    }
}

impl WheelInertiaState {
    /// Creates an idle inertia tracker with zero velocity.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns whether inertial coasting currently has non-zero residual velocity.
    #[must_use]
    pub(crate) fn is_active(&self) -> bool {
        self.inner.is_active()
    }

    /// Signed residual velocity magnitude check used by inertia tests.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn velocity(&self) -> f64 {
        if self.is_active() {
            self.last_velocity_sign
        } else {
            0.0
        }
    }

    /// Applies a new vertical scroll impulse (`dy_px`). Opposite-direction impulses cancel
    /// existing momentum immediately so reversals feel crisp and responsive.
    pub(crate) fn add_impulse(&mut self, dy_px: f64, now_ms: u64) {
        if !dy_px.is_finite() || dy_px == 0.0 {
            return;
        }
        self.inner.record_delta(dy_px);
        #[cfg(test)]
        {
            self.last_velocity_sign = dy_px.signum();
        }
        self.last_tick_ms = Some(now_ms);
    }

    /// Advances exponential decay to `now_ms`, returning the vertical pixel delta to scroll.
    pub(crate) fn step(&mut self, now_ms: u64) -> f64 {
        if !self.is_active() {
            self.cancel();
            return 0.0;
        }
        let dt_ms = self
            .last_tick_ms
            .map_or(16, |prev| now_ms.saturating_sub(prev));
        self.last_tick_ms = Some(now_ms);
        let dt = (dt_ms as f64 / 1000.0).clamp(0.0, MAX_INERTIA_DT_SECS);
        if dt <= 0.0 {
            return 0.0;
        }
        let delta_px = self.inner.step(dt);
        if !self.inner.is_active() {
            self.last_tick_ms = None;
            #[cfg(test)]
            {
                self.last_velocity_sign = 0.0;
            }
        }
        delta_px
    }

    /// Stops inertial coasting immediately (called on pointer down, blur, or BOF/EOF clamp).
    pub(crate) fn cancel(&mut self) {
        self.inner.reset();
        self.last_tick_ms = None;
        #[cfg(test)]
        {
            self.last_velocity_sign = 0.0;
        }
    }
}

/// Converts a raw Win32 wheel/touchpad `delta_y` into a smooth `f64` pixel delta.
///
/// Preserves fractional precision-touchpad deltas cleanly without snapping small gestures
/// up to a full line jump.
#[must_use]
pub(crate) fn smooth_wheel_delta_px(delta_y: f32, row_height_px: f64) -> f64 {
    if !delta_y.is_finite() || delta_y == 0.0 || !row_height_px.is_finite() || row_height_px <= 0.0
    {
        return 0.0;
    }
    // Win32 scales `1 notch` to `SPI_GETWHEELSCROLLLINES * 40px` (~120px for 3 lines).
    // Converting by `row_height_px / 40.0` maps 1 line-unit smoothly onto 1 editor row while
    // retaining exact sub-pixel precision for touchpad events (`|delta_y| < 40.0`).
    f64::from(-delta_y) * (row_height_px / 40.0)
}
