// @author kongweiguang
#![deny(unsafe_code)]

//! Registry-owned document open, edit, target-bound save, and projection operations.

use kode_buffer::{ByteOffset, SaveOutcome};
#[cfg(test)]
use kode_core::services::ViewId;
use kode_core::services::{DocumentId, OpenDocument, ResourceId, SaveStatus, SaveStatusRecord};

use super::super::commands::CommandTarget;
use super::super::util::cursor_coordinates;
use super::KodeWorkbench;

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
        Ok(opened)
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
        let (cursor, file_backed) = {
            let tab = self
                .registry
                .document_mut(document_id)
                .ok_or_else(|| "active document state is unavailable".to_string())?;
            tab.buffer_mut()
                .apply_edit(start, end, replacement)
                .map_err(|error| format!("document edit was rejected: {error}"))?;
            let cursor = cursor_coordinates(
                tab.buffer(),
                start.0.saturating_add(replacement.len() as u64),
            );
            self.editor.refresh(tab)?;
            let grammar_generation = self.editor.grammar_generation();
            self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
            let file_backed = tab.buffer().metadata().path().is_some();
            (cursor, file_backed)
        };
        if let Some((line, column)) = cursor {
            self.cursor_line = line;
            self.cursor_column = column;
        }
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
        let document_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| "there is no active document".to_string())?;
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

    /// Closes one view in acceptance flows while retaining its document until negotiation.
    #[cfg(test)]
    pub(crate) fn close_view(&mut self, view_id: ViewId) -> Result<(), String> {
        self.registry
            .close_view(view_id)
            .map_err(|error| format!("view close failed: {error}"))?;
        if self.registry.active_document_id().is_some() {
            self.refresh_active_document()?;
        }
        Ok(())
    }
}
