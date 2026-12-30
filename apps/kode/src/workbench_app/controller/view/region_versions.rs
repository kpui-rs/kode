// @author kongweiguang
#![deny(unsafe_code)]

//! Generation-based regional version computation and test-only subsystem build counters.

#[cfg(test)]
use std::cell::Cell;

use kode_git::RepoOpState;

use super::super::KodeWorkbench;
use crate::workbench_app::model::{
    BottomPanelVersion, EditorAreaVersion, LeftPanelVersion, OverlayVersion, RegionVersions,
    RightPanelVersion, StatusVersion, TopbarVersion,
};
use crate::workbench_app::shell_state::{DrawerMode, ShellState, SideDockVisibility};

/// Snapshot of per-subsystem projection build counts for D5 isolation assertions.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RegionBuildCounts {
    pub(crate) explorer: u64,
    pub(crate) editor: u64,
    pub(crate) terminal: u64,
    pub(crate) git_log: u64,
    pub(crate) search: u64,
    pub(crate) outline: u64,
    pub(crate) problems: u64,
}

/// Interior-mutable counters tracking which projections executed during pure `&self` builds.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct RegionBuildCounters {
    explorer: Cell<u64>,
    editor: Cell<u64>,
    terminal: Cell<u64>,
    git_log: Cell<u64>,
    search: Cell<u64>,
    outline: Cell<u64>,
    problems: Cell<u64>,
}

#[cfg(test)]
impl RegionBuildCounters {
    pub(super) fn bump_explorer(&self) {
        self.explorer.set(self.explorer.get().saturating_add(1));
    }

    pub(super) fn bump_editor(&self) {
        self.editor.set(self.editor.get().saturating_add(1));
    }

    pub(super) fn bump_terminal(&self) {
        self.terminal.set(self.terminal.get().saturating_add(1));
    }

    pub(super) fn bump_git_log(&self) {
        self.git_log.set(self.git_log.get().saturating_add(1));
    }

    pub(super) fn bump_search(&self) {
        self.search.set(self.search.get().saturating_add(1));
    }

    pub(super) fn bump_outline(&self) {
        self.outline.set(self.outline.get().saturating_add(1));
    }

    pub(super) fn bump_problems(&self) {
        self.problems.set(self.problems.get().saturating_add(1));
    }

    pub(super) fn reset(&self) {
        self.explorer.set(0);
        self.editor.set(0);
        self.terminal.set(0);
        self.git_log.set(0);
        self.search.set(0);
        self.outline.set(0);
        self.problems.set(0);
    }

    pub(super) fn snapshot(&self) -> RegionBuildCounts {
        RegionBuildCounts {
            explorer: self.explorer.get(),
            editor: self.editor.get(),
            terminal: self.terminal.get(),
            git_log: self.git_log.get(),
            search: self.search.get(),
            outline: self.outline.get(),
            problems: self.problems.get(),
        }
    }
}

/// Stable compact discriminant for `RepoOpState` inside `TopbarVersion`.
pub(super) const fn repo_op_state_tag(state: RepoOpState) -> u8 {
    match state {
        RepoOpState::Normal => 0,
        RepoOpState::Merge => 1,
        RepoOpState::Rebase => 2,
        RepoOpState::CherryPick => 3,
        RepoOpState::Revert => 4,
        RepoOpState::Bisect => 5,
        RepoOpState::ApplyMailbox => 6,
        _ => 7,
    }
}

impl KodeWorkbench {
    /// Resets per-subsystem regional projection counters (tests only).
    #[cfg(test)]
    pub(crate) fn reset_region_build_counters(&self) {
        self.region_build_counters.reset();
    }

    /// Reads per-subsystem regional projection counters (tests only).
    #[cfg(test)]
    pub(crate) fn region_build_counters(&self) -> RegionBuildCounts {
        self.region_build_counters.snapshot()
    }

    /// Computes the monotonic version stamp for `TopbarView`.
    pub(crate) fn topbar_version(&self) -> TopbarVersion {
        TopbarVersion {
            workspace_gen: self.workspace_gen(),
            git_gen: self.git.git_gen(),
            repo_op_state_tag: repo_op_state_tag(self.git.repo_op_state()),
        }
    }

    /// Computes an outline version decoupled from per-keystroke buffer edits.
    ///
    /// Changes on document switch, grammar generation bumps, or when the published outline
    /// declaration list changes after background analysis completes.
    fn outline_version(&self) -> u64 {
        let active_doc_id = self.active_tab().map_or(0, |tab| tab.document_id().raw());
        let (decl_count, first_len, last_len) =
            self.editor.symbols().map_or((0_u64, 0_u64, 0_u64), |symbols| {
                let decls = symbols.declarations();
                let first = decls.first().map_or(0, |d| d.name().len() as u64);
                let last = decls.last().map_or(0, |d| d.name().len() as u64);
                (decls.len() as u64, first, last)
            });
        let mut h = 0xCBF2_9CE4_8422_2325_u64;
        for part in [
            self.editor.grammar_generation(),
            active_doc_id,
            decl_count,
            first_len.rotate_left(17) ^ last_len,
        ] {
            h ^= part;
            h = h.wrapping_mul(0x0100_0000_01B3_u64);
        }
        h
    }

    /// Computes the monotonic version stamp for `LeftPanelView`.
    pub(crate) fn left_panel_version(&self, shell: &ShellState, visible: bool) -> LeftPanelVersion {
        let outline_gen = self.outline_version();
        LeftPanelVersion {
            workspace_gen: self.workspace_gen(),
            visible,
            active_panel: shell.left.active,
            explorer_gen: self.explorer.index_gen(),
            git_gen: self.git.git_gen(),
            search_gen: self.search.result_gen(),
            outline_gen,
            diag_gen: self.lsp.diagnostics_gen(),
            terminal_gen: self.terminal.delta_gen(),
            git_log_stamp: self.git_log.version_stamp(),
            scroll_offset: shell.w6.scroll.explorer,
        }
    }

    /// Computes the monotonic version stamp for `EditorAreaView`.
    pub(crate) fn editor_area_version(&self) -> EditorAreaVersion {
        let active = self.active_tab();
        let active_view = self.registry.active_view();
        let view_state = self.active_view_state();
        let (_, _, diff_seq) = self.git_log.version_stamp();
        EditorAreaVersion {
            workspace_gen: self.workspace_gen(),
            active_view_id: active_view.map(kode_core::services::ViewId::raw),
            active_doc_id: active.map(|tab| tab.document_id().raw()),
            active_doc_gen: active.map_or(0, |tab| tab.buffer().source_generation().raw()),
            index_epoch: active.map_or(0, |tab| tab.buffer().index_epoch().raw()),
            grammar_gen: self.editor.grammar_generation() ^ self.editor.language_override_gen(),
            tabs_gen: self.tabs_gen,
            preview_gen: self.preview.content_gen(),
            diff_seq,
            recent_gen: self.explorer_ops().recent().recent_gen(),
            scroll_line: view_state.scroll_line,
            scroll_col: view_state.scroll_col,
            cursor_line: self.cursor_line,
            cursor_column: self.cursor_column,
            selection: view_state.selection_range(),
        }
    }

    /// Computes the monotonic version stamp for `BottomPanelView`.
    pub(crate) fn bottom_panel_version(
        &self,
        shell: &ShellState,
        drawer: DrawerMode,
    ) -> BottomPanelVersion {
        let outline_gen = self.outline_version();
        BottomPanelVersion {
            workspace_gen: self.workspace_gen(),
            drawer,
            active_panel: shell.bottom.active,
            terminal_gen: self.terminal.delta_gen(),
            git_log_stamp: self.git_log.version_stamp(),
            diag_gen: self.lsp.diagnostics_gen(),
            search_gen: self.search.result_gen(),
            git_gen: self.git.git_gen(),
            explorer_gen: self.explorer.index_gen(),
            outline_gen,
        }
    }

    /// Computes the monotonic version stamp for `RightPanelView`.
    pub(crate) fn right_panel_version(
        &self,
        shell: &ShellState,
        visible: bool,
    ) -> RightPanelVersion {
        let outline_gen = self.outline_version();
        RightPanelVersion {
            workspace_gen: self.workspace_gen(),
            visible,
            active_panel: shell.right.active,
            outline_gen,
            preview_gen: self.preview.content_gen(),
            git_gen: self.git.git_gen(),
            explorer_gen: self.explorer.index_gen(),
            search_gen: self.search.result_gen(),
            terminal_gen: self.terminal.delta_gen(),
            git_log_stamp: self.git_log.version_stamp(),
            diag_gen: self.lsp.diagnostics_gen(),
        }
    }

    /// Computes the monotonic version stamp for `StatusView`.
    pub(crate) fn status_version(&self) -> StatusVersion {
        let active = self.active_tab();
        let view_state = self.active_view_state();
        let (_, _, diff_seq) = self.git_log.version_stamp();
        StatusVersion {
            workspace_gen: self.workspace_gen(),
            active_doc_id: active.map(|tab| tab.document_id().raw()),
            active_doc_gen: active.map_or(0, |tab| tab.buffer().source_generation().raw()),
            cursor_line: self.cursor_line,
            cursor_column: self.cursor_column,
            selection: view_state.selection_range(),
            diag_gen: self.lsp.diagnostics_gen(),
            diff_seq,
            grammar_gen: self.editor.grammar_generation() ^ self.editor.language_override_gen(),
            outline_gen: self.outline_version(),
            plugin_gen: self.plugin_generation(),
        }
    }

    /// Computes the monotonic version stamp for `OverlayView`.
    pub(crate) fn overlay_version(&self) -> OverlayVersion {
        let active_doc_gen = self
            .active_tab()
            .map_or(0, |tab| tab.buffer().source_generation().raw());
        OverlayVersion {
            workspace_gen: self.workspace_gen(),
            git_gen: self.git.git_gen(),
            recent_gen: self.explorer_ops().recent().recent_gen(),
            tabs_gen: self.tabs_gen,
            search_gen: self.search.result_gen(),
            git_log_stamp: self.git_log.version_stamp(),
            active_doc_gen,
            grammar_gen: self.editor.grammar_generation(),
            cursor_line: self.cursor_line,
            cursor_column: self.cursor_column,
        }
    }

    /// Computes the combined generation stamp bundle for all seven regions.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Used by D6 dirty-checking and D5 version tests")
    )]
    pub(crate) fn region_versions(
        &self,
        shell: &ShellState,
        docks: SideDockVisibility,
        drawer: DrawerMode,
    ) -> RegionVersions {
        RegionVersions {
            topbar: self.topbar_version(),
            left: self.left_panel_version(shell, docks.left),
            editor: self.editor_area_version(),
            bottom: self.bottom_panel_version(shell, drawer),
            right: self.right_panel_version(shell, docks.right),
            status: self.status_version(),
            overlay: self.overlay_version(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_gen_stays_unchanged_across_keystrokes() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "kode-dd05-outline-gen-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("a.rs"), "fn alpha() {\n    let x = 1;\n}\n");
        let _ = std::fs::write(dir.join("b.rs"), "fn beta() {}\n");

        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        let _ = wb.open_file("a.rs").unwrap_or_else(|e| panic!("open a: {e}"));
        let shell = ShellState::default();
        let docks = SideDockVisibility {
            left: true,
            right: true,
        };
        let before = wb.region_versions(&shell, docks, DrawerMode::Split);
        let _ = wb.insert_text_at_cursor("z");
        let after_key = wb.region_versions(&shell, docks, DrawerMode::Split);
        assert_ne!(after_key.editor, before.editor);
        assert_ne!(after_key.status, before.status);
        assert_eq!(after_key.left.outline_gen, before.left.outline_gen);
        assert_eq!(after_key.bottom.outline_gen, before.bottom.outline_gen);
        assert_eq!(after_key.right.outline_gen, before.right.outline_gen);

        let _ = wb.open_file("b.rs").unwrap_or_else(|e| panic!("open b: {e}"));
        let after_switch = wb.region_versions(&shell, docks, DrawerMode::Split);
        assert_ne!(after_switch.left.outline_gen, after_key.left.outline_gen);

        drop(wb);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn typing_scroll_and_hover_keep_plugin_arc_and_explorer_cache_invariant() {
        use std::sync::Arc;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "kode-w26b-hotpath-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let body = (0..120)
            .map(|i| format!("fn f_{i}() {{}}\n"))
            .collect::<String>();
        let _ = std::fs::write(dir.join("main.rs"), body);

        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        let _ = wb.open_file("main.rs").unwrap_or_else(|e| panic!("open: {e}"));
        let shell = ShellState::default();
        let docks = SideDockVisibility {
            left: true,
            right: true,
        };

        // Prime Explorer projection cache once before entering steady-state interactions.
        let _ = wb.explorer_total_rows("");
        let (base_hits, base_rebuilds) = wb.explorer_cache_stats();
        let (base_scans, base_snap_rebuilds) = wb.plugin_service.stats();
        let base_arc = wb.plugin_snapshot_arc();
        let base_versions = wb.region_versions(&shell, docks, DrawerMode::Split);

        // Simulate repeated editor typing + scrolling + Explorer hover projection reads.
        for _ in 0..20_u64 {
            let _ = wb.insert_text_at_cursor("x");
            let _ = wb.scroll_active_vertical(1);
            let _ = wb.poll_plugins();
            let _ = wb.explorer_total_rows("");
            let _ = wb.with_explorer_projected_rows("", <[crate::explorer::ExplorerRow]>::len);
            assert!(Arc::ptr_eq(&base_arc, &wb.plugin_snapshot_arc()));
        }

        let after_hot = wb.region_versions(&shell, docks, DrawerMode::Split);
        assert_eq!(wb.plugin_service.stats(), (base_scans, base_snap_rebuilds));
        let (after_hits, after_rebuilds) = wb.explorer_cache_stats();
        assert_eq!(after_rebuilds, base_rebuilds);
        assert_eq!(after_hits, base_hits + 40);
        assert_eq!(after_hot.left, base_versions.left);
        assert_eq!(after_hot.status.plugin_gen, base_versions.status.plugin_gen);

        // Pure Explorer projection/hover reads leave StatusVersion untouched.
        let before_hover_status = wb.status_version();
        for _ in 0..10 {
            let _ = wb.with_explorer_projected_rows("", <[crate::explorer::ExplorerRow]>::len);
        }
        assert_eq!(wb.status_version(), before_hover_status);

        // Plugin filter and selection changes keep plugin_gen invariant; toggling bumps it.
        wb.set_plugins_filter(crate::workbench_app::services::plugin_service::PluginFilterTab::Builtin);
        wb.select_plugin("kode.git".to_owned());
        assert_eq!(wb.status_version().plugin_gen, base_versions.status.plugin_gen);
        assert!(wb.set_plugin_enabled("kode.git", false).is_ok());
        assert_ne!(wb.status_version().plugin_gen, base_versions.status.plugin_gen);

        drop(wb);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
