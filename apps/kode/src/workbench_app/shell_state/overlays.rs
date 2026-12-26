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
        view_raw: u64,
        find_session_id: u64,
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
    pub(crate) last_scroll_region: Option<super::viewport::ScrollRegion>,
    pub(crate) scroll: PaneScrollOffsets,
    pub(crate) explorer_scroll_anchor: crate::explorer::scroll_anchor::ExplorerScrollAnchor,
    pub(crate) editor_dragging: bool,
    pub(crate) find_open: bool,
    pub(crate) find_session_id: u64,
    pub(crate) find_query: String,
    pub(crate) find_case_sensitive: bool,
    pub(crate) find_match_status: Option<String>,
    pub(crate) find_replace: crate::workbench_app::input::FindReplaceState,
    pub(crate) git_log_query: String,
    pub(crate) pending_paste: VecDeque<PendingPasteTarget>,
    pub(crate) pending_cut: Option<PendingCutTarget>,
    pub(crate) pending_explorer_reveal: bool,
    pub(crate) folder_dialog_req_id: u64,
    pub(crate) quick_open: crate::workbench_app::quick_open::QuickOpenState,
    pub(crate) tab_menu: crate::workbench_app::emit::editor::tab_menu::TabContextMenuState,
    pub(crate) tabs_ui: crate::workbench_app::tabs_state::TabShellState,
    pub(crate) search_view: crate::search_panel::view_state::SearchPanelViewState,
    pub(crate) explorer_menu_target: Option<String>,
    pub(crate) editor_context_menu: Option<(f32, f32)>,
    pub(crate) explorer_drag_hover: Option<String>,
    pub(crate) explorer_tree_focused: bool,
    pub(crate) explorer_click: crate::workbench_app::messages::explorer_click::ExplorerClickTracker,
    pub(crate) explorer_filter_open: bool,
    pub(crate) explorer_filter_focused: bool,
    pub(crate) explorer_filter_query: String,
    pub(crate) ui_zoom_pct: Option<u8>,
    pub(crate) base_font_size: Option<u8>,
    pub(crate) explorer_rename_prompt: Option<(String, String)>,
    pub(crate) explorer_trash_confirm: Option<(String, bool)>,
    pub(crate) explorer_clipboard_count: usize,
    pub(crate) explorer_clipboard_cut: bool,
    pub(crate) pending_replace_snapshots: Vec<crate::search_panel::replace::ReplaceSnapshot>,
    pub(crate) pending_branch_base: Option<(String, String)>,
    pub(crate) branch_scroll_offset: usize,
    pub(crate) branch_alt_held: bool,
    pub(crate) branch_prefs: kode_git::BranchPrefs,
    pub(crate) telemetry: crate::workbench_app::telemetry::KodeTelemetryHub,
    pub(crate) double_shift: crate::workbench_app::picker::double_shift::DoubleShiftDetector,
    pub(crate) find_in_files_open: bool,
    pub(crate) find_in_files_replace: bool,
    pub(crate) floating_picker: crate::workbench_app::picker::PickerState,
    pub(crate) rebase_dialog: Option<crate::workbench_app::emit::overlays::interactive_rebase::InteractiveRebaseState>,
    pub(crate) multi_cursor_count: usize,
    pub(crate) editor_extra_carets: Vec<u64>,
    pub(crate) editor_extra_selections: Vec<(u64, u64)>,
    pub(crate) editor_scroll_sub_line_px: f64,
    pub(crate) editor_preferred_x_px: Option<f64>,
    pub(crate) keymap_preset: crate::workbench_app::picker::KeymapPreset,
    pub(crate) keymap_override_count: usize,
    pub(crate) keymap_overrides: Vec<crate::workbench_app::picker::key_recorder::RecordedBinding>,
    pub(crate) git_gutter: Option<crate::workbench_app::emit::editor::GitGutterSnapshot>,
    pub(crate) git_gutter_path: Option<String>,
    pub(crate) git_gutter_sync: crate::workbench_app::emit::editor::gutter_diff::GutterAsyncState,
    pub(crate) blame_visible: bool,
    pub(crate) blame_lines: Vec<(u64, kode_git::BlameLineInfo, i64)>,
    pub(crate) gutter_popup_hunk: Option<usize>,
}

impl Wave6ShellState {
    /// Initializes Wave 6 presentation state defaults.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Dismisses the inline Find bar and invalidates any pending paste from that session.
    pub(crate) fn close_find(&mut self) {
        if self.find_open {
            self.find_session_id = self.find_session_id.wrapping_add(1);
        }
        self.find_open = false;
        self.find_match_status = None;
    }

    /// Returns the active filter only while its inline field is open.
    pub(crate) fn active_explorer_filter(&self) -> &str {
        if self.explorer_filter_open {
            &self.explorer_filter_query
        } else {
            ""
        }
    }

    /// Closes the inline Explorer filter bar and clears its transient query.
    pub(crate) fn close_explorer_filter(&mut self) {
        self.explorer_filter_open = false;
        self.explorer_filter_focused = false;
        self.explorer_filter_query.clear();
    }
}
