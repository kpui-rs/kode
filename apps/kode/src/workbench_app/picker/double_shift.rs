// @author kongweiguang
#![deny(unsafe_code)]

//! IME-safe `Double Shift` detector rejecting composition, held-Shift typing, and mouse noise.

#![cfg_attr(not(test), allow(dead_code, reason = "Hooked into KeyInput loop during Wave F integration"))]

/// Maximum allowed interval between two clean Shift taps in milliseconds.
pub(crate) const DOUBLE_SHIFT_MAX_GAP_MS: u64 = 400;

/// Strict state machine preventing accidental Search Everywhere popups under Chinese IME or drag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DoubleShiftDetector {
    shift_down: bool,
    intervened_while_down: bool,
    last_clean_tap_ms: Option<u64>,
    down_at_ms: Option<u64>,
}

impl DoubleShiftDetector {
    /// Creates an idle `DoubleShiftDetector`.
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            shift_down: false,
            intervened_while_down: false,
            last_clean_tap_ms: None,
            down_at_ms: None,
        }
    }

    /// Records a Shift key-down event; suppresses cleanly during active IME composition.
    pub(crate) fn on_shift_down(&mut self, now_ms: u64, ime_composing: bool) {
        if ime_composing {
            self.reset();
            return;
        }
        if !self.shift_down {
            self.shift_down = true;
            self.intervened_while_down = false;
            self.down_at_ms = Some(now_ms);
        }
    }

    /// Records a Shift key-up event, returning `true` only on two clean taps within `400ms`.
    pub(crate) fn on_shift_up(&mut self, now_ms: u64, ime_composing: bool) -> bool {
        if ime_composing {
            self.reset();
            return false;
        }
        if !self.shift_down {
            return false;
        }
        self.shift_down = false;
        let held_ms = self
            .down_at_ms
            .take()
            .map_or(u64::MAX, |t| now_ms.saturating_sub(t));
        if self.intervened_while_down || held_ms > DOUBLE_SHIFT_MAX_GAP_MS {
            self.last_clean_tap_ms = None;
            self.intervened_while_down = false;
            return false;
        }
        if let Some(prev_ms) = self.last_clean_tap_ms {
            let gap = now_ms.saturating_sub(prev_ms);
            if gap <= DOUBLE_SHIFT_MAX_GAP_MS {
                self.last_clean_tap_ms = None;
                return true;
            }
        }
        self.last_clean_tap_ms = Some(now_ms);
        false
    }

    /// Invalidates any pending tap sequence whenever another key or mouse event occurs.
    pub(crate) fn on_other_key_or_mouse(&mut self) {
        self.last_clean_tap_ms = None;
        if self.shift_down {
            self.intervened_while_down = true;
        }
    }

    /// Clears all state (called on focus loss, blur, or IME start).
    pub(crate) fn reset(&mut self) {
        self.shift_down = false;
        self.intervened_while_down = false;
        self.last_clean_tap_ms = None;
        self.down_at_ms = None;
    }
}
