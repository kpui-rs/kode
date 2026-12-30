// @author kongweiguang
#![deny(unsafe_code)]

//! Generation-based version stamps for each independent workbench region.
//!
//! Every stamp is composed strictly from monotonic source generation numbers and exact scalar
//! viewport/selection values -- never list `.len()` or string hashes.

use crate::workbench_app::shell_state::{DrawerMode, PanelId};

/// Version stamp for `TopbarView` built strictly from monotonic generations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TopbarVersion {
    pub(crate) workspace_gen: u64,
    pub(crate) git_gen: u64,
    pub(crate) repo_op_state_tag: u8,
}

/// Version stamp for `LeftPanelView` built strictly from monotonic generations and scalars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LeftPanelVersion {
    pub(crate) workspace_gen: u64,
    pub(crate) visible: bool,
    pub(crate) active_panel: PanelId,
    pub(crate) explorer_gen: u64,
    pub(crate) git_gen: u64,
    pub(crate) search_gen: u64,
    pub(crate) outline_gen: u64,
    pub(crate) diag_gen: u64,
    pub(crate) terminal_gen: u64,
    pub(crate) git_log_stamp: (u64, u64, u64),
    pub(crate) scroll_offset: usize,
}

/// Version stamp for `EditorAreaView` built strictly from monotonic generations and scalars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EditorAreaVersion {
    pub(crate) workspace_gen: u64,
    pub(crate) active_view_id: Option<u64>,
    pub(crate) active_doc_id: Option<u64>,
    pub(crate) active_doc_gen: u64,
    pub(crate) index_epoch: u64,
    pub(crate) grammar_gen: u64,
    pub(crate) tabs_gen: u64,
    pub(crate) preview_gen: u64,
    pub(crate) diff_seq: u64,
    pub(crate) recent_gen: u64,
    pub(crate) scroll_line: u64,
    pub(crate) scroll_col: usize,
    pub(crate) cursor_line: u64,
    pub(crate) cursor_column: u64,
    pub(crate) selection: Option<(u64, u64)>,
}

/// Version stamp for `BottomPanelView` built strictly from monotonic generations and scalars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BottomPanelVersion {
    pub(crate) workspace_gen: u64,
    pub(crate) drawer: DrawerMode,
    pub(crate) active_panel: PanelId,
    pub(crate) terminal_gen: u64,
    pub(crate) git_log_stamp: (u64, u64, u64),
    pub(crate) diag_gen: u64,
    pub(crate) search_gen: u64,
    pub(crate) git_gen: u64,
    pub(crate) explorer_gen: u64,
    pub(crate) outline_gen: u64,
}

/// Version stamp for `RightPanelView` built strictly from monotonic generations and scalars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RightPanelVersion {
    pub(crate) workspace_gen: u64,
    pub(crate) visible: bool,
    pub(crate) active_panel: PanelId,
    pub(crate) outline_gen: u64,
    pub(crate) preview_gen: u64,
    pub(crate) git_gen: u64,
    pub(crate) explorer_gen: u64,
    pub(crate) search_gen: u64,
    pub(crate) terminal_gen: u64,
    pub(crate) git_log_stamp: (u64, u64, u64),
    pub(crate) diag_gen: u64,
}

/// Version stamp for `StatusView` built strictly from monotonic generations and scalars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StatusVersion {
    pub(crate) workspace_gen: u64,
    pub(crate) active_doc_id: Option<u64>,
    pub(crate) active_doc_gen: u64,
    pub(crate) cursor_line: u64,
    pub(crate) cursor_column: u64,
    pub(crate) selection: Option<(u64, u64)>,
    pub(crate) diag_gen: u64,
    pub(crate) diff_seq: u64,
    pub(crate) grammar_gen: u64,
    pub(crate) outline_gen: u64,
    pub(crate) plugin_gen: u64,
}

/// Version stamp for `OverlayView` built strictly from monotonic generations and scalars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OverlayVersion {
    pub(crate) workspace_gen: u64,
    pub(crate) git_gen: u64,
    pub(crate) recent_gen: u64,
    pub(crate) tabs_gen: u64,
    pub(crate) search_gen: u64,
    pub(crate) git_log_stamp: (u64, u64, u64),
    pub(crate) active_doc_gen: u64,
    pub(crate) grammar_gen: u64,
    pub(crate) cursor_line: u64,
    pub(crate) cursor_column: u64,
}

/// Aggregated generation-based versions for all seven workbench regions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RegionVersions {
    pub(crate) topbar: TopbarVersion,
    pub(crate) left: LeftPanelVersion,
    pub(crate) editor: EditorAreaVersion,
    pub(crate) bottom: BottomPanelVersion,
    pub(crate) right: RightPanelVersion,
    pub(crate) status: StatusVersion,
    pub(crate) overlay: OverlayVersion,
}

impl Default for LeftPanelVersion {
    fn default() -> Self {
        Self {
            workspace_gen: 0,
            visible: false,
            active_panel: PanelId::Project,
            explorer_gen: 0,
            git_gen: 0,
            search_gen: 0,
            outline_gen: 0,
            diag_gen: 0,
            terminal_gen: 0,
            git_log_stamp: (0, 0, 0),
            scroll_offset: 0,
        }
    }
}

impl Default for BottomPanelVersion {
    fn default() -> Self {
        Self {
            workspace_gen: 0,
            drawer: DrawerMode::Hidden,
            active_panel: PanelId::Terminal,
            terminal_gen: 0,
            git_log_stamp: (0, 0, 0),
            diag_gen: 0,
            search_gen: 0,
            git_gen: 0,
            explorer_gen: 0,
            outline_gen: 0,
        }
    }
}

impl Default for RightPanelVersion {
    fn default() -> Self {
        Self {
            workspace_gen: 0,
            visible: false,
            active_panel: PanelId::Outline,
            outline_gen: 0,
            preview_gen: 0,
            git_gen: 0,
            explorer_gen: 0,
            search_gen: 0,
            terminal_gen: 0,
            git_log_stamp: (0, 0, 0),
            diag_gen: 0,
        }
    }
}
