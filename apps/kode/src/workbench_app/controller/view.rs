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
pub(super) mod tabs;

#[cfg(test)]
mod d5_region_tests;

pub(crate) use self::explorer_cache::{ExplorerProjectionCache, ExplorerProjectionKey};
pub(crate) use crate::workbench_app::emit::project::explorer::view_options::ExplorerViewOptions;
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
            editor_ready: self.active_tab().is_some(),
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

    /// Syncs the Markdown preview scroll offset from the active editor's top line.
    pub(crate) fn sync_preview_from_source(&mut self) -> bool {
        // Skip querying buffer/viewport metrics on non-Markdown scroll ticks.
        if !self.preview.is_markdown_active() {
            return false;
        }
        self.refresh_preview_sync_metrics();
        let top_line = self.active_view_state().scroll_line.saturating_add(1);
        self.preview.sync_preview_from_source(top_line)
    }

    /// Jumps both Markdown preview and source latch directly to `source_line_1based`.
    pub(crate) fn jump_preview_to_line(&mut self, source_line_1based: u64) -> bool {
        self.refresh_preview_sync_metrics();
        self.preview.jump_preview_to_line(source_line_1based)
    }

    /// Syncs the active editor's top line from the Markdown preview scroll offset.
    pub(crate) fn sync_source_from_preview(&mut self) -> Option<u64> {
        self.refresh_preview_sync_metrics();
        let line = self.preview.sync_source_from_preview()?;
        let target_scroll = line.saturating_sub(1);
        if let Some(vid) = self.registry.active_view() {
            let entry = self.view_states.entry(vid).or_default();
            entry.scroll_line = target_scroll;
        }
        Some(line)
    }

    /// Pushes live document and viewport extents into `PreviewRouter` for smooth `SplitScroll`.
    fn refresh_preview_sync_metrics(&mut self) {
        let doc_id = self
            .registry
            .active_view()
            .map_or(0, kode_core::services::ViewId::raw);
        let max_line = self
            .active_tab()
            .map_or(1, |t| t.buffer().line_count().max(1));
        let visible = self.visible_lines_count().max(1);
        let view_h = (f32::from(visible as u16) * self.editor_row_height_px()).max(160.0);
        self.preview
            .set_sync_metrics(doc_id, max_line, visible, view_h);
    }

    /// Resolves a parsed hyperlink target stored inside the active Markdown preview document.
    pub(crate) fn preview_link_at(
        &self,
        block_index: usize,
        link_index: usize,
    ) -> Option<kode_preview::InlineLink> {
        self.preview.link_at(block_index, link_index)
    }

    /// Resolves a `#heading-anchor` slug against all `H1..H6` headings in the active preview doc.
    pub(crate) fn preview_heading_line_for_anchor(&self, raw_anchor: &str) -> Option<u64> {
        self.preview.heading_line_for_anchor(raw_anchor)
    }

    /// Toggles the Markdown preview TOC rail.
    pub(crate) fn toggle_preview_toc(&mut self) {
        self.preview.toggle_toc();
    }

    /// Pins or unpins the Markdown preview TOC rail.
    pub(crate) fn toggle_preview_toc_pin(&mut self) {
        self.preview.toggle_toc_pin();
    }

    /// Returns the raw fenced code block text and marks the `Copied` badge active.
    pub(crate) fn copy_preview_code_block(&mut self, block_index: usize) -> Option<String> {
        let text = self.preview.code_block_text(block_index)?;
        self.preview.set_copy_feedback(true);
        Some(text)
    }

    /// Toggles a Markdown task checkbox line (`- [ ]` <-> `- [x]`) as one undoable edit
    /// and refreshes the live preview without jumping scroll to the top.
    pub(crate) fn toggle_preview_task_checkbox(&mut self, source_line_1based: u64) -> Result<(), String> {
        let line_idx = source_line_1based.saturating_sub(1) as usize;
        let (start, end, updated) = {
            let tab = self.active_tab().ok_or_else(|| "no active markdown tab".to_string())?;
            let (s, e) = self.line_byte_range_for_view(source_line_1based)
                .ok_or_else(|| "task checkbox line is out of range".to_string())?;
            let raw = tab.buffer().read_range(kode_buffer::ByteOffset(s), kode_buffer::ByteOffset(e))
                .map_err(|err| format!("read task line failed: {err}"))?;
            let line_text = String::from_utf8_lossy(&raw).into_owned();
            let full_dummy = format!("{line_text}\n");
            let next = kode_preview::toggle_task_checkbox_line(&full_dummy, 1)
                .ok_or_else(|| format!("line {} is not a task checkbox", line_idx + 1))?;
            let trimmed = next.strip_suffix('\n').unwrap_or(&next).to_owned();
            (s, e, trimmed)
        };
        self.edit_active_with_caret(
            kode_buffer::ByteOffset(start),
            kode_buffer::ByteOffset(end),
            &updated,
            start,
        )?;
        self.preview_active_markdown()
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
