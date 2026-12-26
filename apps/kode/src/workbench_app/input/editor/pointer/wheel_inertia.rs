// @author kongweiguang
#![deny(unsafe_code)]

//! Exponential wheel-scroll inertia and precision-touchpad sub-pixel delta smoothing
//! for the Kode editor (`WP-P7-MOUSE`).

/// Fraction of each immediate wheel delta carried into the exponential inertia tail.
pub(crate) const INERTIA_CARRY_GAIN: f64 = 0.35;
/// Exponential deceleration time constant in seconds (`~140ms` crisp settle like Winc/Zed).
pub(crate) const INERTIA_TAU_SECS: f64 = 0.14;
/// Minimum residual velocity (`px/s`) before coasting stops cleanly (`< 0.2px/frame @ 60Hz`).
pub(crate) const INERTIA_STOP_PX_PER_SEC: f64 = 12.0;
/// Maximum step interval (`s`) clamped so paused frames never leap across the document.
pub(crate) const MAX_INERTIA_DT_SECS: f64 = 0.05;
/// Maximum accumulated scroll velocity (`px/s`).
pub(crate) const MAX_INERTIA_VELOCITY_PX_PER_SEC: f64 = 14_000.0;

/// Tracks decaying vertical inertial scroll velocity driven by wheel impulses.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct WheelInertiaState {
    velocity_px_per_sec: f64,
    last_tick_ms: Option<u64>,
}

impl WheelInertiaState {
    /// Creates an idle inertia tracker with zero velocity.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            velocity_px_per_sec: 0.0,
            last_tick_ms: None,
        }
    }

    /// Returns whether inertial coasting currently has non-zero residual velocity.
    #[must_use]
    pub(crate) fn is_active(&self) -> bool {
        self.velocity_px_per_sec.abs() >= INERTIA_STOP_PX_PER_SEC
    }

    /// Current vertical inertial velocity in logical pixels per second.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn velocity(&self) -> f64 {
        self.velocity_px_per_sec
    }

    /// Applies a new vertical scroll impulse (`dy_px`). Opposite-direction impulses cancel
    /// existing momentum immediately so reversals feel crisp and responsive.
    pub(crate) fn add_impulse(&mut self, dy_px: f64, now_ms: u64) {
        if !dy_px.is_finite() || dy_px == 0.0 {
            return;
        }
        if self.velocity_px_per_sec != 0.0 && dy_px.signum() != self.velocity_px_per_sec.signum() {
            self.velocity_px_per_sec = 0.0;
        }
        let impulse_v = (dy_px * INERTIA_CARRY_GAIN) / INERTIA_TAU_SECS;
        self.velocity_px_per_sec = (self.velocity_px_per_sec + impulse_v)
            .clamp(-MAX_INERTIA_VELOCITY_PX_PER_SEC, MAX_INERTIA_VELOCITY_PX_PER_SEC);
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
        let decay = (-dt / INERTIA_TAU_SECS).exp();
        // Integrate exact decaying velocity over `[0, dt]`: `v0 * tau * (1 - exp(-dt/tau))`.
        let delta_px = self.velocity_px_per_sec * INERTIA_TAU_SECS * (1.0 - decay);
        self.velocity_px_per_sec *= decay;
        if self.velocity_px_per_sec.abs() < INERTIA_STOP_PX_PER_SEC {
            self.velocity_px_per_sec = 0.0;
            self.last_tick_ms = None;
        }
        delta_px
    }

    /// Stops inertial coasting immediately (called on pointer down, blur, or BOF/EOF clamp).
    pub(crate) fn cancel(&mut self) {
        self.velocity_px_per_sec = 0.0;
        self.last_tick_ms = None;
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
