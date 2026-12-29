// @author kongweiguang
#![deny(unsafe_code)]

//! Diff cross-file `1.8s` double-press guard (`F7`/`Shift+F7`) and sync/async rediff gate.

use std::time::{Duration, Instant};

/// Double-press timeout guarding cross-file hunk navigation (`F7` / `Shift+F7`).
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by Diff F7/Shift+F7 keymap handler"))]
pub(crate) const DIFF_CROSS_TIMEOUT: Duration = Duration::from_millis(1800);
/// Line count threshold switching from synchronous in-place rediff to async `HeavyRead`.
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by async HeavyRead rediff scheduler"))]
pub(crate) const SYNC_REDIFF_MAX_LINES: usize = 3_000;

/// Direction of a boundary hunk navigation press armed by `DiffCross`.
#[allow(dead_code, reason = "Consumed by Diff F7/Shift+F7 keymap handler")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiffCrossDir {
    Prev,
    Next,
}

/// Stateful `1.8s` double-press guard preventing accidental jumps across files at hunk boundaries.
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by Diff F7/Shift+F7 keymap handler"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiffCrossState {
    armed: Option<(DiffCrossDir, Instant)>,
}

#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by Diff F7/Shift+F7 keymap handler"))]
impl DiffCrossState {
    /// Creates an unarmed cross-file navigation state.
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self { armed: None }
    }

    /// Evaluates one boundary navigation attempt at `now`.
    ///
    /// Returns `true` only when the same direction was pressed again within `1.8s`.
    /// Otherwise arms the state and returns `false`.
    pub(crate) fn try_cross(&mut self, dir: DiffCrossDir, now: Instant) -> bool {
        if let Some((armed_dir, armed_at)) = self.armed
            && armed_dir == dir
            && now.saturating_duration_since(armed_at) <= DIFF_CROSS_TIMEOUT
        {
            self.armed = None;
            return true;
        }
        self.armed = Some((dir, now));
        false
    }

    /// Clears any armed state (call on non-boundary navigation or focus change).
    #[allow(dead_code, reason = "Called when switching tabs or focusing away from Diff")]
    pub(crate) fn reset(&mut self) {
        self.armed = None;
    }

    /// Returns the currently armed direction when not expired at `now`.
    #[must_use]
    pub(crate) fn active_hint(&self, now: Instant) -> Option<DiffCrossDir> {
        self.armed.and_then(|(dir, at)| {
            (now.saturating_duration_since(at) <= DIFF_CROSS_TIMEOUT).then_some(dir)
        })
    }
}

/// Execution lane selected when re-computing a diff after a right-pane edit.
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by async HeavyRead rediff scheduler"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RediffStrategy {
    SyncInPlace,
    AsyncHeavyRead,
}

#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by async HeavyRead rediff scheduler"))]
impl RediffStrategy {
    /// Routes documents `<= 3000` lines to sync in-place rediff and larger files to `HeavyRead`.
    #[must_use]
    pub(crate) const fn for_line_count(total_lines: usize) -> Self {
        if total_lines <= SYNC_REDIFF_MAX_LINES {
            Self::SyncInPlace
        } else {
            Self::AsyncHeavyRead
        }
    }
}

/// Monotonic generation gate discarding stale async `HeavyRead` diff results.
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by async HeavyRead rediff scheduler"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RediffGenerationGate {
    active_gen: u64,
}

#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by async HeavyRead rediff scheduler"))]
impl RediffGenerationGate {
    /// Advances and returns the newly active generation token.
    pub(crate) fn next_generation(&mut self) -> u64 {
        self.active_gen = self.active_gen.saturating_add(1);
        self.active_gen
    }

    /// Returns `true` only when `candidate_gen` matches the latest dispatched generation.
    #[must_use]
    pub(crate) const fn accept(&self, candidate_gen: u64) -> bool {
        candidate_gen == self.active_gen
    }
}
