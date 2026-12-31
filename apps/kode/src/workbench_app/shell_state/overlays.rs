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
    SearchAux {
        window_raw: u64,
        field: u8,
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
    pub(crate) git_log_refs_filter: String,
    pub(crate) git_log_refs_filter_focused: bool,
    pub(crate) pending_paste: VecDeque<PendingPasteTarget>,
    pub(crate) pending_cut: Option<PendingCutTarget>,
    pub(crate) pending_explorer_reveal: bool,
    pub(crate) folder_dialog_req_id: u64,
    pub(crate) quick_open: crate::workbench_app::quick_open::QuickOpenState,
    pub(crate) recent_files: crate::workbench_app::emit::overlays::recent_files::RecentFilesState,
    pub(crate) file_structure: crate::workbench_app::emit::overlays::file_structure::FileStructureState,
    pub(crate) outline_sort_alpha: bool,
    pub(crate) tab_menu: crate::workbench_app::emit::editor::tab_menu::TabContextMenuState,
    pub(crate) tabs_ui: crate::workbench_app::tabs_state::TabShellState,
    pub(crate) search_view: crate::search_panel::view_state::SearchPanelViewState,
    pub(crate) explorer_menu_target: Option<String>,
    pub(crate) explorer_menu_anchor: Option<(f32, f32)>,
    pub(crate) editor_context_menu: Option<(f32, f32)>,
    pub(crate) explorer_drag_hover: Option<String>,
    pub(crate) explorer_tree_focused: bool,
    pub(crate) explorer_click: crate::workbench_app::messages::explorer_click::ExplorerClickTracker,
    pub(crate) explorer_filter_open: bool,
    pub(crate) explorer_filter_focused: bool,
    pub(crate) explorer_filter_query: String,
    pub(crate) explorer_view_options:
        crate::workbench_app::emit::project::explorer::view_options::ExplorerViewOptions,
    pub(crate) ui_zoom_pct: Option<u8>,
    pub(crate) base_font_size: Option<u8>,
    pub(crate) explorer_rename_prompt: Option<(String, String)>,
    pub(crate) explorer_trash_confirm: Option<(String, bool)>,
    pub(crate) explorer_clipboard_count: usize,
    pub(crate) explorer_clipboard_cut: bool,
    pub(crate) pending_replace_snapshots: Vec<crate::search_panel::replace::ReplaceSnapshot>,
    pub(crate) pending_branch_base: Option<(String, String)>,
    pub(crate) pending_branch_base_repo: Option<std::path::PathBuf>,
    pub(crate) branch_scroll_offset: usize,
    pub(crate) branch_popup_scroll: usize,
    pub(crate) project_popup_scroll: usize,
    pub(crate) settings_body_scroll: usize,
    pub(crate) settings_tree_scroll: usize,
    pub(crate) lsp_picker_scroll: usize,
    pub(crate) branch_alt_held: bool,
    pub(crate) branch_remote_collapsed: bool,
    pub(crate) branch_menu_ref: Option<String>,
    pub(crate) branch_prev_input: Option<super::ActiveInput>,
    pub(crate) compare_branch:
        crate::workbench_app::emit::overlays::compare_branch::CompareBranchPickerState,
    pub(crate) branch_prefs: kode_git::BranchPrefs,
    pub(crate) telemetry: crate::workbench_app::telemetry::KodeTelemetryHub,
    pub(crate) double_shift: crate::workbench_app::picker::double_shift::DoubleShiftDetector,
    pub(crate) find_in_files_open: bool,
    pub(crate) find_in_files_replace: bool,
    pub(crate) floating_picker: crate::workbench_app::picker::PickerState,
    pub(crate) rebase_dialog:
        Option<crate::workbench_app::emit::overlays::interactive_rebase::InteractiveRebaseState>,
    pub(crate) multi_cursor_count: usize,
    pub(crate) editor_extra_carets: Vec<u64>,
    pub(crate) editor_extra_selections: Vec<(u64, u64)>,
    pub(crate) smart_select_history: kode_editor::smart_select::ExtendSelectionHistory,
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
    pub(crate) git_multi: crate::workbench_app::controller::git_multi_repo::GitMultiRepoUi,
    pub(crate) problems_panel: crate::workbench_app::emit::bottom::problems::ProblemsPanelState,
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

    /// Resets branch popup paging when its overlay closes.
    #[allow(
        dead_code,
        reason = "Shared reset hook for the parallel branch popup work"
    )]
    pub(crate) fn close_branch_popup(&mut self) {
        self.branch_popup_scroll = 0;
        self.branch_menu_ref = None;
    }

    /// Resets project popup paging when its overlay closes.
    #[allow(
        dead_code,
        reason = "Shared reset hook for the parallel project popup work"
    )]
    pub(crate) fn close_project_popup(&mut self) {
        self.project_popup_scroll = 0;
    }

    /// Resets Settings body and tree positions when the overlay closes.
    #[allow(dead_code, reason = "Shared reset hook for the parallel Settings work")]
    pub(crate) fn close_settings(&mut self) {
        self.settings_body_scroll = 0;
        self.settings_tree_scroll = 0;
    }

    /// Resets LSP picker paging when its overlay closes.
    #[allow(
        dead_code,
        reason = "Shared reset hook for the parallel LSP picker work"
    )]
    pub(crate) fn close_lsp_picker(&mut self) {
        self.lsp_picker_scroll = 0;
    }

    /// Clears the Git Log refs filter and focus when its filter field closes.
    #[allow(dead_code, reason = "Shared reset hook for the parallel Git Log work")]
    pub(crate) fn close_git_log_refs_filter(&mut self) {
        self.git_log_refs_filter.clear();
        self.git_log_refs_filter_focused = false;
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
