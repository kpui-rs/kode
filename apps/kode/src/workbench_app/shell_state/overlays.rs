// @author kongweiguang
#![deny(unsafe_code)]

//! Consolidated Wave 6 interactive shell state (`last_pointer_pos`, per-pane scroll, dragging).

use kpui::prelude::{Point, Px};

use super::viewport::PaneScrollOffsets;

/// Consolidated Wave 6 interactive shell state keeping `ShellState` compact (`<= 500` lines).
#[derive(Clone, Debug, Default)]
pub(crate) struct Wave6ShellState {
    pub(crate) last_pointer_pos: Option<Point<Px>>,
    pub(crate) scroll: PaneScrollOffsets,
    pub(crate) editor_dragging: bool,
    pub(crate) find_open: bool,
    pub(crate) find_query: String,
    pub(crate) find_case_sensitive: bool,
    pub(crate) find_match_status: Option<String>,
    pub(crate) git_log_query: String,
}

impl Wave6ShellState {
    /// Initializes Wave 6 presentation state defaults.
    pub(crate) fn new() -> Self {
        Self::default()
    }
}
