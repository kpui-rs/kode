// @author kongweiguang

//! Semantic summaries and bounded visible projections for the shared workbench controller.

mod explorer_cache;
mod explorer_projection;
mod fold_slice;
mod pane_heights;
mod projection;
mod region_versions;
mod regions;
mod regions_docks;
mod tabs;

#[cfg(test)]
mod d5_region_tests;

pub(crate) use self::explorer_cache::{ExplorerProjectionCache, ExplorerProjectionKey};
pub(crate) use self::pane_heights::CommittedPaneHeights;
#[cfg(test)]
pub(crate) use self::region_versions::RegionBuildCounters;
pub(crate) use self::regions::RegionFrameParams;

use super::super::editor::DocumentTab;
use super::super::model::InspectSummary;
use super::KodeWorkbench;

impl KodeWorkbench {
    /// Returns a redacted semantic snapshot for CLI and MCP automation consumers.
    pub(crate) fn inspect_summary(&self) -> InspectSummary {
        let dirty_tabs = self
            .registry
            .documents()
            .filter(|tab| tab.buffer().is_dirty())
            .count();
        // Command owner leases must stay alive for the lifetime of the workbench instance.
        let _ = self.command_leases.len();
        InspectSummary {
            panel_count: 7,
            active_tab: "editor",
            dirty_tabs,
            diagnostics_count: self.lsp.diagnostics_count(),
            command_count: self.runtime.command_palette("", 512).items().len(),
            vim_enabled: self.editor.vim_enabled(),
            grammar_gen: self.editor.grammar_generation(),
            preview_tab: self.preview.active_label(),
            terminal_open: self.terminal.is_open(),
            editor_ready: self.editor.is_driver_ready(),
            quick_open_matches: self.explorer.quick_open("main").len(),
            fold_regions: self.editor.folding().regions().len(),
            outline_symbols: self
                .editor
                .symbols()
                .map_or(0, |symbols| symbols.declarations().len()),
            preview_items: self.preview.retained_items(),
            save_phase: self
                .active_tab()
                .map_or(kode_buffer::SavePhase::Idle, |tab| {
                    tab.buffer().save_phase()
                }),
            save_status: self
                .last_save_status()
                .map_or("none", |record| record.status().label()),
        }
    }

    /// Returns the active document through the registry's active view ownership edge.
    pub(crate) fn active_tab(&self) -> Option<&DocumentTab> {
        self.registry.active_document()
    }

    /// Returns the last committed pane heights synced from `EventCtx`.
    pub(crate) const fn pane_heights(&self) -> CommittedPaneHeights {
        self.pane_heights
    }

    /// Returns direct read-only access to tri-state commit entries without building a snapshot.
    pub(crate) fn git_commit_entries(&self) -> &[kode_git::ChangeTreeEntry] {
        self.git.commit_entries()
    }

    /// Returns a shared handle to the cached Git branch list without building a full snapshot.
    pub(crate) fn git_branches_arc(&self) -> std::sync::Arc<kode_git::BranchList> {
        self.git.branches_arc()
    }

    /// Returns the active repository operation state without building a full snapshot.
    pub(crate) fn git_repo_op_state(&self) -> kode_git::RepoOpState {
        self.git.repo_op_state()
    }

    /// Returns the total local and remote branch count without building a full snapshot.
    pub(crate) fn git_branch_count(&self) -> usize {
        self.git.branches().local().len() + self.git.branches().remote().len()
    }

    /// Advances the monotonic tab/registry generation after open, close, activate, or rename.
    pub(super) fn bump_tabs_gen(&mut self) {
        self.tabs_gen = self.tabs_gen.saturating_add(1);
    }

    /// Updates cached pane heights from `EventCtx`, returning `true` if any pane changed.
    pub(crate) fn sync_pane_heights_from_ctx(&mut self, ctx: &kpui::prelude::EventCtx<'_>) -> bool {
        self.pane_heights.sync_from_ctx(ctx)
    }

    /// Scrolls the active multimodal preview pane (Markdown, CSV, Hex, or Image/SVG).
    pub(crate) fn scroll_active_preview_vertical(&mut self, delta: i64) -> bool {
        self.preview.scroll_vertical(delta)
    }

    /// Drains pending `ImageUpdate` commands syncing raster preview sprites with KPUI.
    pub(crate) fn drain_preview_image_updates(&mut self) -> Vec<kpui::prelude::ImageUpdate> {
        self.preview.drain_image_updates()
    }

    /// Returns the current explorer and search controller counts for end-to-end assertions.
    #[cfg(test)]
    pub(crate) fn acceptance_counts(&self) -> (usize, usize, usize) {
        (
            self.explorer.snapshot().rows.len(),
            self.search.hits().len(),
            self.search.metadata().files_scanned,
        )
    }

    /// Returns editor props for a real headless `EditorDriver` registration when the source is bounded.
    #[cfg(test)]
    pub(crate) fn editor_props(&self) -> Option<&kode_editor::EditorProps> {
        self.editor.props()
    }

    /// Returns the active tab's authoritative buffer for acceptance checks.
    #[cfg(test)]
    pub(crate) fn active_buffer(&self) -> Option<&kode_buffer::TextBuffer> {
        self.active_tab().map(DocumentTab::buffer)
    }

    /// Returns editor and terminal projections for end-to-end state assertions.
    #[cfg(test)]
    pub(crate) fn domain_summary(&self) -> (usize, usize, bool) {
        (
            self.editor.folding().regions().len(),
            self.editor
                .symbols()
                .map_or(0, |symbols| symbols.declarations().len()),
            self.terminal.is_open(),
        )
    }

    /// Checks formatter descriptor availability without starting an external process.
    #[cfg(test)]
    pub(crate) fn formatter_available(&self) -> bool {
        self.lsp.formatter_available()
    }

    /// Returns the currently active full analysis stamp for stale-result assertions.
    #[cfg(test)]
    pub(crate) const fn active_stamp(&self) -> Option<kode_lsp::AnalysisStamp> {
        self.lsp.active_stamp()
    }

    /// Validates a captured LSP stamp through the live process and document generation gate.
    #[cfg(test)]
    pub(crate) fn validate_stamp(&self, stamp: kode_lsp::AnalysisStamp) -> Result<(), String> {
        self.lsp.validate_stamp(stamp)
    }

    /// Returns Git summary values without file names or patch bodies.
    #[cfg(test)]
    pub(crate) fn git_summary(&self) -> (bool, usize, usize, u64) {
        (
            self.git.is_available(),
            self.git.change_count(),
            self.git.hunk_count(),
            self.git.diff_rows(),
        )
    }
}
