// @author kongweiguang

//! Semantic summaries and bounded visible projections for the shared workbench controller.

use super::super::editor::DocumentTab;
use super::super::model::{InspectSummary, WorkbenchView, encoding_label};
use super::super::util::visible_lines;
use super::KodeWorkbench;

impl KodeWorkbench {
    /// Returns a redacted semantic snapshot for CLI and MCP automation consumers.
    pub(crate) fn inspect_summary(&self) -> InspectSummary {
        let dirty_tabs = self
            .registry
            .documents()
            .filter(|tab| tab.buffer().is_dirty())
            .count();
        let _service_refs = (
            &self.command_leases,
            self.lsp.client(),
            self.lsp.formatter(),
        );
        let _diagnostics = self.lsp.diagnostics();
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

    /// Builds chrome from a bounded viewport snapshot without scanning a complete large document.
    pub(crate) fn view(&mut self) -> WorkbenchView {
        let root_label = self
            .root
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or("workspace");
        let explorer_rows = if self.explorer.is_mounted() {
            self.explorer
                .snapshot()
                .rows
                .into_iter()
                .map(|row| (row.key, row.label, row.depth))
                .collect()
        } else {
            Vec::new()
        };
        let active = self.active_tab();
        let editor_lines = active.map_or_else(Vec::new, visible_lines);
        let encoding = active.map_or("UTF-8", |tab| {
            encoding_label(tab.buffer().metadata().encoding())
        });
        let terminal_label =
            self.terminal
                .state
                .as_ref()
                .map_or("Terminal session ready", |state| {
                    if state.meta().is_some() {
                        "Terminal session running"
                    } else {
                        "Terminal session starting"
                    }
                });
        WorkbenchView {
            title: root_label.to_owned(),
            explorer_rows,
            editor_lines,
            branch: self.git.branch().to_owned(),
            changes: self.git.change_count(),
            cursor_line: self.cursor_line,
            cursor_column: self.cursor_column,
            encoding,
            vim_badge: self.editor.vim_enabled().then_some("NORMAL"),
            preview_label: self.preview.active_label(),
            terminal_label,
        }
    }

    /// Returns the active document through the registry's active view ownership edge.
    pub(super) fn active_tab(&self) -> Option<&DocumentTab> {
        self.registry.active_document()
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

    /// Returns workspace trust state for formatter and language-service gate assertions.
    #[cfg(test)]
    pub(crate) fn workspace_trust(&self) -> kode_core::services::WorkspaceTrust {
        self.runtime.trust().current()
    }

    /// Queries formatter authorization without starting an external process.
    #[cfg(test)]
    pub(crate) fn formatter_authorized(&self) -> Result<bool, String> {
        self.lsp.formatter_authorized()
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
