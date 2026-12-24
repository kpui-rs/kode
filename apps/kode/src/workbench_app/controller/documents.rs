// @author kongweiguang
#![deny(unsafe_code)]

//! Registry-owned document open, edit, target-bound save, and projection operations.

use kode_buffer::{ByteOffset, SaveOutcome};
use kode_core::services::ViewId;
use kode_core::services::{
    DocumentId, OpenDocument, ResourceId, ResourceKey, SaveStatus, SaveStatusRecord,
};

use super::super::commands::CommandTarget;
use super::KodeWorkbench;

const MAX_PREVIEW_BYTES: u64 = 1024 * 1024;

impl KodeWorkbench {
    /// Opens one canonical file beneath the workspace root and focuses its authoritative view.
    pub(crate) fn open_file(&mut self, relative_path: &str) -> Result<OpenDocument, String> {
        let requested = self.root.join(relative_path);
        let path = std::fs::canonicalize(&requested)
            .map_err(|error| format!("document could not be opened: {error}"))?;
        if !path.starts_with(&self.root) || !path.is_file() {
            return Err("document path is outside the active workspace".to_string());
        }
        let relative = path
            .strip_prefix(&self.root)
            .map_err(|_| "document path is outside the active workspace".to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        let opened = self
            .registry
            .open_file(&path, relative)
            .map_err(|error| format!("document buffer could not be opened: {error}"))?;
        self.refresh_active_document()?;
        self.sync_cursor_from_active_view();
        Ok(opened)
    }

    /// Opens `relative_path` and positions the active caret at 1-based `(line, col)`.
    #[allow(
        dead_code,
        reason = "Stage 6C Search, Outline, Problems, and Quick Open jump via this entry point."
    )]
    pub(crate) fn open_file_at(
        &mut self,
        relative_path: &str,
        line: u64,
        col: u64,
    ) -> Result<OpenDocument, String> {
        let opened = self.open_file(relative_path)?;
        let target_offset = self.active_tab().map_or(0, |tab| {
            let buffer = tab.buffer();
            let zero_line = line
                .saturating_sub(1)
                .min(buffer.line_count().saturating_sub(1));
            let line_start = buffer.line_to_offset(zero_line).unwrap_or(ByteOffset::ZERO);
            let next_start = buffer
                .line_to_offset(zero_line.saturating_add(1))
                .map_or(buffer.len(), |offset| offset.0);
            let target_col = col.saturating_sub(1);
            let max_col = next_start.saturating_sub(line_start.0);
            line_start.0.saturating_add(target_col.min(max_col))
        });
        self.clear_active_selection();
        self.set_active_cursor_offset(target_offset);
        Ok(opened)
    }

    /// Focuses one real registry view and refreshes every active-document projection.
    pub(crate) fn activate_view(&mut self, view_id: ViewId) -> Result<(), String> {
        self.registry
            .focus_view(view_id)
            .map_err(|error| format!("view activation failed: {error}"))?;
        self.refresh_active_document()?;
        self.sync_cursor_from_active_view();
        Ok(())
    }

    /// Opens a fresh untitled view through the registry's independent resource namespace.
    pub(crate) fn new_untitled(&mut self) -> Result<(), String> {
        let serial = self.registry.document_count() as u64 + 1;
        self.registry
            .open_untitled(serial, "")
            .map_err(|error| format!("untitled document could not be created: {error}"))?;
        self.refresh_active_document()?;
        self.reset_active_view_state();
        Ok(())
    }

    /// Duplicates only the active view's resource edge, preserving its authoritative buffer.
    pub(crate) fn split_active(&mut self) -> Result<(), String> {
        let (key, display) = {
            let tab = self
                .active_tab()
                .ok_or_else(|| "there is no active document to split".to_string())?;
            (tab.resource_key().clone(), tab.display_path().to_string())
        };
        let opened = match key {
            ResourceKey::File(path) => self.registry.open_file(path, display),
            ResourceKey::Welcome => self.registry.open_welcome(""),
            ResourceKey::Untitled(serial) => self.registry.open_untitled(serial, ""),
            _ => return Err("this resource does not support an editor split".to_string()),
        };
        opened.map_err(|error| format!("editor split failed: {error}"))?;
        self.refresh_active_document()
    }

    /// Opens the active Markdown buffer through the existing preview router.
    pub(crate) fn preview_active_markdown(&mut self) -> Result<(), String> {
        let source = {
            let tab = self
                .active_tab()
                .ok_or_else(|| "there is no active Markdown document".to_string())?;
            if !super::super::syntax::is_markdown_path(tab.display_path()) {
                return Err("Markdown preview requires a .md or .markdown tab".to_string());
            }
            if tab.buffer().len() > MAX_PREVIEW_BYTES {
                return Err("Markdown preview is limited to 1 MiB in this shell".to_string());
            }
            tab.buffer()
                .read_text()
                .map_err(|error| format!("Markdown preview source failed: {error}"))?
        };
        self.preview.open_markdown(&source)
    }

    /// Captures the current view, resource, document, and source generation for dispatch.
    pub(super) fn command_target(&self) -> CommandTarget {
        let view = self.registry.active_view_entry();
        let document = self.registry.active_document();
        match (view, document) {
            (Some(view), Some(document)) => CommandTarget::new(
                Some(document.document_id()),
                Some(view.resource_id()),
                Some(view.view_id()),
                Some(document.buffer().source_generation()),
            ),
            _ => CommandTarget::default(),
        }
    }

    /// Applies one editor transaction without spawning synchronous Git processes.
    #[allow(
        dead_code,
        reason = "The interactive editor host routes validated document edits through this owner."
    )]
    pub(crate) fn edit_active(
        &mut self,
        start: ByteOffset,
        end: ByteOffset,
        replacement: &str,
    ) -> Result<(), String> {
        let document_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| "there is no active document".to_string())?;
        let (next_offset, file_backed) = {
            let tab = self
                .registry
                .document_mut(document_id)
                .ok_or_else(|| "active document state is unavailable".to_string())?;
            tab.buffer_mut()
                .apply_edit(start, end, replacement)
                .map_err(|error| format!("document edit was rejected: {error}"))?;
            let next_offset = start
                .0
                .saturating_add(replacement.len() as u64)
                .min(tab.buffer().len());
            self.editor.refresh(tab)?;
            let grammar_generation = self.editor.grammar_generation();
            self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
            let file_backed = tab.buffer().metadata().path().is_some();
            (next_offset, file_backed)
        };
        self.transform_views_for_edit(document_id, start.0, end.0, replacement.len() as u64);
        self.set_active_cursor_offset(next_offset);
        if file_backed {
            self.git_refresh_dirty = true;
        }
        Ok(())
    }

    /// Saves the current target through the same reconciliation path as deferred commands.
    #[cfg(test)]
    pub(crate) fn save_active(&mut self) -> Result<SaveOutcome, String> {
        let target = self.command_target();
        self.save_target(&target)
    }

    /// Saves only the captured target after proving its identity and generation remain valid.
    pub(super) fn save_target(&mut self, target: &CommandTarget) -> Result<SaveOutcome, String> {
        let document_id = target
            .document_id()
            .ok_or_else(|| "save command has no captured document".to_string())?;
        let resource_id = target
            .resource_id()
            .ok_or_else(|| "save command has no captured resource".to_string())?;
        let view_id = target
            .view_id()
            .ok_or_else(|| "save command has no captured view".to_string())?;
        let generation = target
            .source_generation()
            .ok_or_else(|| "save command has no captured generation".to_string())?;
        let valid = {
            let view = self
                .registry
                .view(view_id)
                .ok_or_else(|| "captured view no longer exists".to_string())?;
            let document = self
                .registry
                .document(document_id)
                .ok_or_else(|| "captured document no longer exists".to_string())?;
            view.view_id() == view_id
                && view.resource_id() == resource_id
                && view.document_id() == document_id
                && document.resource_id() == resource_id
                && document.buffer().id().raw() == document_id.raw()
                && document.buffer().source_generation() == generation
        };
        if !valid {
            return Err("deferred save target failed identity validation".to_string());
        }
        let outcome = {
            let tab = self
                .registry
                .document_mut(document_id)
                .ok_or_else(|| "captured document state is unavailable".to_string())?;
            tab.buffer_mut()
                .save()
                .map_err(|error| format!("document save failed: {error}"))?
        };
        self.record_save_outcome(document_id, resource_id, &outcome);
        match &outcome {
            SaveOutcome::Committed { .. } => self.refresh_saved_document(document_id),
            SaveOutcome::CommittedRemapPending { .. }
            | SaveOutcome::CommittedDurabilityUncertain { .. }
            | SaveOutcome::RecoveryRequired { .. } => self.git_refresh_dirty = true,
            SaveOutcome::Aborted { .. } => {}
        }
        Ok(outcome)
    }

    /// Publishes every save outcome into typed last-status and pending-issue state.
    pub(crate) fn record_save_outcome(
        &mut self,
        document_id: DocumentId,
        resource_id: ResourceId,
        outcome: &SaveOutcome,
    ) {
        let record = SaveStatusRecord::new(document_id, resource_id, outcome);
        if record.status().is_pending_publication() {
            self.save_issues.insert(document_id, record.clone());
        } else if matches!(record.status(), SaveStatus::Committed { .. }) {
            self.resolve_publication_issue(document_id);
        }
        self.last_save_status = Some(record);
    }

    /// Refreshes editor, LSP, and explicit Git projections after an open or view switch.
    fn refresh_active_document(&mut self) -> Result<(), String> {
        let Some(document_id) = self.registry.active_document_id() else {
            self.editor.clear();
            self.lsp.clear_stamp();
            return Ok(());
        };
        {
            let tab = self
                .registry
                .document(document_id)
                .ok_or_else(|| "active document state is unavailable".to_string())?;
            self.editor.refresh(tab)?;
            let grammar_generation = self.editor.grammar_generation();
            self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
        }
        self.refresh_git_document(document_id);
        Ok(())
    }

    /// Reuses the explicit open/save Git boundary for the Explorer refresh action.
    pub(super) fn refresh_git_boundary(&mut self) {
        if let Some(document_id) = self.registry.active_document_id() {
            self.refresh_git(document_id);
        }
    }

    /// Refreshes the saved document rather than whichever view became active later.
    fn refresh_saved_document(&mut self, document_id: DocumentId) {
        self.refresh_git_document(document_id);
    }

    /// Runs Git only at explicit open/save boundaries, never in the edit transaction.
    fn refresh_git_document(&mut self, document_id: DocumentId) {
        self.refresh_git(document_id);
    }

    /// Contains every Git failure as a notice instead of a document operation failure.
    fn refresh_git(&mut self, document_id: DocumentId) {
        let mut warnings = Vec::new();
        let warning = match self.registry.document(document_id) {
            Some(tab) if tab.buffer().metadata().path().is_some() => {
                let label = tab.display_path().to_string();
                self.git.refresh_diff(&label, tab.buffer()).err()
            }
            Some(_) => None,
            None => Some(String::from("Git document state is unavailable")),
        };
        if let Some(warning) = warning {
            warnings.push(warning);
        }
        if let Err(error) = self.git.refresh() {
            warnings.push(error);
        }
        self.finish_git_refresh(warnings);
    }

    /// Keeps Git dirtiness sticky on failure and recomputes it after full success.
    fn finish_git_refresh(&mut self, warnings: Vec<String>) {
        self.git.finish_refresh(warnings);
        self.git_refresh_dirty = self.git.last_warning().is_some()
            || self.registry.documents().any(|entry| {
                entry.buffer().is_dirty() && entry.buffer().metadata().path().is_some()
            });
    }

    /// Closes one view while retaining its document and dirty state until close negotiation.
    pub(crate) fn close_view(&mut self, view_id: ViewId) -> Result<(), String> {
        self.registry
            .close_view(view_id)
            .map_err(|error| format!("view close failed: {error}"))?;
        self.remove_view_state(view_id);
        if self.registry.active_document_id().is_some() {
            self.refresh_active_document()?;
        }
        self.sync_cursor_from_active_view();
        Ok(())
    }
}
