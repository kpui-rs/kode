// @author kongweiguang
#![deny(unsafe_code)]

//! Consolidated Wave 6 interactive shell state (`last_pointer_pos`, per-pane scroll, dragging).

use std::collections::VecDeque;

use kpui::prelude::{Point, Px};

use super::viewport::PaneScrollOffsets;

/// Captured originating sink validated when an asynchronous clipboard read returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PendingPasteTarget {
    Editor {
        window_raw: u64,
        view_raw: u64,
        revision: u64,
        offset: u64,
        selection_anchor: Option<u64>,
    },
    Terminal {
        window_raw: u64,
        session_raw: u64,
    },
    EditorFind {
        window_raw: u64,
    },
    GitLogFilter {
        window_raw: u64,
    },
    Commit {
        window_raw: u64,
    },
    Search {
        window_raw: u64,
    },
}

/// Captured selection target deleted only after `ClipboardWriteResult { succeeded: true }`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PendingCutTarget {
    pub(crate) window_raw: u64,
    pub(crate) view_raw: u64,
    pub(crate) revision: u64,
    pub(crate) start: u64,
    pub(crate) end: u64,
}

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
    pub(crate) pending_paste: VecDeque<PendingPasteTarget>,
    pub(crate) queued_pastes: u8,
    pub(crate) pending_cut: Option<PendingCutTarget>,
    pub(crate) pending_explorer_reveal: bool,
}

impl Wave6ShellState {
    /// Initializes Wave 6 presentation state defaults.
    pub(crate) fn new() -> Self {
        Self::default()
    }
}
