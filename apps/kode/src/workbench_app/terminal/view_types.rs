// @author kongweiguang
#![deny(unsafe_code)]

//! View projection and delta-application outcome types shared by terminal mirror and emitter.

use kode_terminal::TerminalSessionId;

use super::style_runs::AnsiStyleRun;

/// Outcome of applying one `GridDelta` into `TermScreenMirror`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ApplyOutcome {
    pub(crate) applied: bool,
    pub(crate) invalidate_selection: bool,
}

/// Zero-allocation slice of visible lines and aligned ANSI style runs from a mirror window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VisibleWindow<'a> {
    pub(crate) first_abs_row: usize,
    pub(crate) lines: &'a [String],
    pub(crate) style_runs: &'a [Vec<AnsiStyleRun>],
    pub(crate) cursor: Option<(usize, usize)>,
}

/// Concise session tab metadata projected to the terminal panel header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TerminalTabView {
    pub(crate) id: TerminalSessionId,
    pub(crate) label: String,
    pub(crate) active: bool,
}

/// Projection for one live leaf pane inside a split terminal layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TerminalSplitPaneView {
    pub(crate) id: TerminalSessionId,
    pub(crate) label: String,
    pub(crate) active: bool,
    pub(crate) lines: Vec<String>,
    pub(crate) style_runs: Vec<Vec<AnsiStyleRun>>,
    pub(crate) first_abs_row: usize,
    pub(crate) cursor: Option<(usize, usize)>,
}

/// Bounded terminal screen projection consumed by `emit/bottom/terminal.rs`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TerminalScreenView {
    pub(crate) status_label: String,
    pub(crate) sessions: Vec<TerminalTabView>,
    pub(crate) lines: Vec<String>,
    pub(crate) style_runs: Vec<Vec<AnsiStyleRun>>,
    pub(crate) first_abs_row: usize,
    pub(crate) cursor: Option<(usize, usize)>,
    pub(crate) is_starting: bool,
    pub(crate) is_exited: bool,
    pub(crate) has_live_session: bool,
    pub(crate) failure_reason: Option<String>,
    pub(crate) menu_open: bool,
    pub(crate) profile_menu_open: bool,
    pub(crate) available_profiles: Vec<String>,
    pub(crate) find_open: bool,
    pub(crate) find_query: String,
    pub(crate) find_match_label: String,
    pub(crate) find_matches: Vec<(super::find::TerminalFindMatch, bool)>,
    pub(crate) command_blocks: Vec<super::layout_state::CommandBlockRowView>,
    pub(crate) split_axis: Option<super::layout_state::SplitAxis>,
    pub(crate) split_panes: Vec<TerminalSplitPaneView>,
}
