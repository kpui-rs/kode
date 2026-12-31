// @author kongweiguang
#![deny(unsafe_code)]

//! Registry-owned document open, edit, target-bound save, and projection operations.

use kode_buffer::{ByteOffset, SaveOutcome};
#[cfg(test)]
use kode_buffer::TextEncoding;
use kode_core::services::ViewId;
use kode_core::services::{
    DocumentId, OpenDocument, ResourceId, ResourceKey, SaveStatus, SaveStatusRecord,
};

use super::super::commands::CommandTarget;
use super::KodeWorkbench;
mod async_open;
mod document_state;
mod git_refresh;
mod settings_file;
mod sparse_index;
pub(crate) use self::sparse_index::SparseIndexCoordinator;
const MAX_PREVIEW_BYTES: u64 = 1024 * 1024;

impl KodeWorkbench {
    /// Opens one canonical file beneath the workspace root and focuses its existing view if open.
    pub(crate) fn open_file(&mut self, relative_path: &str) -> Result<OpenDocument, String> {
        let opened = self.open_file_inner(relative_path, false)?;
        // Finish file I/O and UI update first, then schedule the Git snapshot + diff off-thread.
        self.schedule_git_refresh(opened.document_id());
        Ok(opened)
    }
    /// Opens a startup file without blocking the UI thread on synchronous Git status/diff calls.
    pub(super) fn open_file_deferred_git(&mut self, relative_path: &str) -> Result<OpenDocument, String> {
        self.open_file_inner(relative_path, false)
    }

    fn open_file_inner(&mut self, relative_path: &str, sync_git: bool) -> Result<OpenDocument, String> {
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
        let opened = self.focus_or_open_file_in_active_pane(&path, relative)?;
        self.schedule_sparse_index(opened.document_id());
        self.request_lsp_auto_start();
        self.refresh_active_document_with_git(sync_git)?;
        self.sync_markdown_preview_for_active();
        self.sync_cursor_from_active_view();
        self.bump_tabs_gen();
        Ok(opened)
    }

    /// Routes image/SVG/CSV/binary files straight into `PreviewRouter` so UTF-8 buffer open never fails.
    ///
    /// Returns `Ok(Some(PreviewAutoKind))` when the file opened directly in the preview surface.
    pub(crate) fn open_file_routed(
        &mut self,
        relative_path: &str,
    ) -> Result<Option<crate::workbench_app::preview::ActivePreviewKind>, String> {
        let requested = self.root.join(relative_path);
        let path = std::fs::canonicalize(&requested)
            .map_err(|error| format!("document could not be opened: {error}"))?;
        if !path.starts_with(&self.root) || !path.is_file() {
            return Err("document path is outside the active workspace".to_string());
        }
        let path_str = path.to_string_lossy().replace('\\', "/");
        let mut head = [0_u8; 4096];
        let head_len = std::fs::File::open(&path)
            .ok()
            .and_then(|mut f| std::io::Read::read(&mut f, &mut head).ok())
            .unwrap_or(0);
        let detected = crate::workbench_app::preview::state::detect_preview_kind_for_path(
            &path_str,
            &head[..head_len],
        );
        match detected {
            Some(crate::workbench_app::preview::ActivePreviewKind::Image) => {
                let bytes =
                    std::fs::read(&path).map_err(|error| format!("image read failed: {error}"))?;
                self.preview.set_source_path(path.clone());
                let _ = self.preview.open_image(&bytes);
                return Ok(Some(
                    crate::workbench_app::preview::ActivePreviewKind::Image,
                ));
            }
            Some(crate::workbench_app::preview::ActivePreviewKind::Svg) => {
                let text = std::fs::read_to_string(&path).map_err(|error| {
                    let msg = error.to_string();
                    crate::workbench_app::i18n::tr_args(
                        "editor-err-svg-read",
                        &[("err", kode_core::i18n::ArgValue::Str(&msg))],
                    )
                })?;
                self.preview.set_source_path(path.clone());
                let _ = self.preview.open_svg(&text);
                return Ok(Some(crate::workbench_app::preview::ActivePreviewKind::Svg));
            }
            Some(crate::workbench_app::preview::ActivePreviewKind::Csv) => {
                self.preview.set_source_path(path.clone());
                let _ = self.preview.open_csv_file(&path);
                return Ok(Some(crate::workbench_app::preview::ActivePreviewKind::Csv));
            }
            Some(crate::workbench_app::preview::ActivePreviewKind::Hex) => {
                self.preview.set_source_path(path.clone());
                let _ = self.preview.open_hex_file(&path);
                return Ok(Some(crate::workbench_app::preview::ActivePreviewKind::Hex));
            }
            Some(crate::workbench_app::preview::ActivePreviewKind::Markdown) => {
                let _ = self.open_file(relative_path)?;
                return Ok(None);
            }
            None => {}
        }
        self.preview.clear();
        let _ = self.open_file(relative_path)?;
        Ok(None)
    }

    /// Opens the currently previewed file directly in the paged Hex viewer.
    pub(crate) fn open_preview_source_as_hex(&mut self) -> Result<(), String> {
        if let Some(path) = self.preview.source_path().map(std::path::Path::to_path_buf) {
            return self.preview.open_hex_file(path);
        }
        self.preview_active_hex()
    }

    /// Resets image/SVG zoom to Fit mode.
    pub(crate) fn reset_preview_image_fit(&mut self) {
        self.preview.reset_image_fit();
    }

    /// Opens `relative_path` and positions the active caret at 1-based `(line, col)`.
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
        let _ = self.follow_active_document_repo();
        self.sync_split_after_view_change();
        self.request_lsp_auto_start();
        self.refresh_active_document()?;
        self.sync_markdown_preview_for_active();
        self.sync_cursor_from_active_view();
        self.bump_tabs_gen();
        Ok(())
    }
    /// Opens a fresh untitled view through the registry's independent resource namespace.
    pub(crate) fn new_untitled(&mut self) -> Result<(), String> {
        let serial = self.registry.document_count() as u64 + 1;
        self.registry
            .open_untitled(serial, "")
            .map_err(|error| format!("untitled document could not be created: {error}"))?;
        self.sync_split_after_view_change();
        self.refresh_active_document()?;
        self.reset_active_view_state();
        self.bump_tabs_gen();
        Ok(())
    }

    /// Duplicates only the active view's resource edge, preserving its authoritative buffer.
    /// Legacy single-group split helper retained for unit tests.
    #[cfg(test)]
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

    /// Refreshes the Markdown preview snapshot when the active tab is a Markdown file.
    fn sync_markdown_preview_for_active(&mut self) {
        if self.active_tab().is_some_and(|t| super::super::syntax::is_markdown_path(t.display_path()))
            && let Err(error) = self.preview_active_markdown()
        {
            self.push_service_error(error);
        }
    }

    /// Opens the active Markdown buffer through the existing preview router.
    pub(crate) fn preview_active_markdown(&mut self) -> Result<(), String> {
        let (source, source_path) = {
            let tab = self
                .active_tab()
                .ok_or_else(|| "there is no active Markdown document".to_string())?;
            if !super::super::syntax::is_markdown_path(tab.display_path()) {
                return Err("Markdown preview requires a .md or .markdown tab".to_string());
            }
            if tab.buffer().len() > MAX_PREVIEW_BYTES {
                return Err("Markdown preview is limited to 1 MiB in this shell".to_string());
            }
            let text = tab.buffer().read_text().map_err(|error| {
                let msg = error.to_string();
                crate::workbench_app::i18n::tr_args(
                    "editor-err-md-preview-src",
                    &[("err", kode_core::i18n::ArgValue::Str(&msg))],
                )
            })?;
            (text, tab.buffer().metadata().path().map(std::path::Path::to_path_buf))
        };
        if let Some(path) = source_path {
            self.preview.set_source_path(path);
        }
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

    /// Applies one editor transaction through the document's tracked undo history.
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
        self.apply_tracked_edit(start, end, replacement, true)
    }

    /// Saves the current target through the same reconciliation path as deferred commands.
    #[cfg(test)]
    pub(crate) fn save_active(&mut self) -> Result<SaveOutcome, String> {
        let target = self.command_target();
        self.save_target(&target)
    }

    /// Returns whether `document_id` is the built-in Welcome surface (never a real file).
    pub(crate) fn is_welcome_document(&self, document_id: DocumentId) -> bool {
        self.registry
            .document(document_id)
            .is_some_and(|entry| matches!(entry.resource_key(), ResourceKey::Welcome))
    }

    /// Returns whether the active document is the built-in Welcome surface.
    pub(crate) fn active_document_is_welcome(&self) -> bool {
        self.registry
            .active_document()
            .is_some_and(|entry| matches!(entry.resource_key(), ResourceKey::Welcome))
    }

    /// Returns whether the active surface is non-editable bookkeeping (Welcome or a loading tab).
    pub(crate) fn active_surface_disallows_editing(&self) -> bool {
        self.active_document_is_welcome() || self.active_view_is_loading_open()
    }

    /// Saves only the captured target after proving its identity and generation remain valid.
    #[allow(
        clippy::too_many_lines,
        reason = "Identity, revision, and encoding-save branches share one transaction."
    )]
    pub(super) fn save_target(&mut self, target: &CommandTarget) -> Result<SaveOutcome, String> {
        let document_id = target
            .document_id()
            .ok_or_else(|| "save command has no captured document".to_string())?;
        // E0-016: `File -> Save` on the Welcome surface is a safe no-op. It must never surface an
        // error toast or attempt to write a non-existent backing file.
        if self.is_welcome_document(document_id) {
            let revision = self
                .registry
                .document(document_id)
                .map_or(kode_buffer::DocumentRevision::INITIAL, |t| {
                    t.buffer().revision()
                });
            return Ok(SaveOutcome::Committed { revision });
        }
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
        let _ = self.normalize_document_for_save(document_id)?;
        if self.is_document_missing_on_disk(document_id) {
            let _result = self.restore_missing_document(document_id)?;
            let outcome = SaveOutcome::Committed {
                revision: self
                    .registry
                    .document(document_id)
                    .map_or(kode_buffer::DocumentRevision::INITIAL, |t| {
                        t.buffer().revision()
                    }),
            };
            self.record_save_outcome(document_id, resource_id, &outcome);
            self.refresh_saved_document(document_id);
            return Ok(outcome);
        }
        if let Some(_result) = self.save_document_atomic_if_encoded(document_id)? {
            let outcome = SaveOutcome::Committed {
                revision: self
                    .registry
                    .document(document_id)
                    .map_or(kode_buffer::DocumentRevision::INITIAL, |t| {
                        t.buffer().revision()
                    }),
            };
            self.record_save_outcome(document_id, resource_id, &outcome);
            self.refresh_saved_document(document_id);
            return Ok(outcome);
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
            SaveOutcome::Committed { .. } => {
                self.clear_missing_on_disk(document_id);
                if let Some(entry) = self.undo_history.get_mut(&document_id) {
                    entry.mark_saved();
                }
                if let Some(path) = self.registry.document(document_id).and_then(|t| {
                    t.buffer()
                        .metadata()
                        .path()
                        .map(std::path::Path::to_path_buf)
                }) {
                    self.record_document_disk_stamp(document_id, &path);
                }
                self.refresh_saved_document(document_id);
            }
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

    /// Reuses the explicit open/save Git boundary for the Explorer refresh action.
    #[cfg(test)]
    pub(crate) fn open_shared_view_for_test(&mut self, rel: &str) -> Result<OpenDocument, String> {
        let path = std::fs::canonicalize(self.root.join(rel)).map_err(|e| e.to_string())?;
        self.registry
            .open_file(&path, rel.replace('\\', "/"))
            .map_err(|e| e.to_string())
    }

    /// Updates the active document's persistent encoding metadata for unit tests.
    #[cfg(test)]
    pub(crate) fn set_active_encoding(&mut self, encoding: TextEncoding) -> Result<(), String> {
        let document_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| crate::workbench_app::i18n::tr("common-no-active-file"))?;
        {
            let tab = self
                .registry
                .document_mut(document_id)
                .ok_or_else(|| crate::workbench_app::i18n::tr("common-active-doc-unavailable"))?;
            tab.buffer_mut().set_encoding(encoding);
        }
        self.replace_active_document_analysis()
    }

    /// Closes one view while retaining its document and dirty state until close negotiation.
    ///
    /// E0-002: when this is the last view of a dirty document, this refuses to close silently and
    /// instead raises the canonical unsaved-change blocker (unless the edits were explicitly
    /// discarded). Every user-facing tab close path funnels here.
    pub(crate) fn close_view(&mut self, view_id: ViewId) -> Result<(), String> {
        // Cancelling a loading placeholder must drop its pending read so it never re-opens later.
        self.w8.loading_opens.remove(&view_id);
        if let Some(doc_id) = self.registry.view(view_id).map(|v| v.document_id())
            && self.registry.views_for_document(doc_id).len() <= 1
            && !self.w8.discarded_recovery.contains(&doc_id)
        {
            let report = self.evaluate_close_for_document(doc_id);
            if !report.is_clean() {
                self.w8.pending_close_tab = Some(view_id);
                self.pending_close_report = Some(report);
                return Ok(());
            }
        }
        let closed_doc = self.registry.view(view_id).map(|v| v.document_id());
        self.registry
            .close_view(view_id)
            .map_err(|error| format!("view close failed: {error}"))?;
        self.remove_view_state(view_id);
        self.sync_split_after_view_change();
        if let Some(doc_id) = closed_doc
            && self.registry.views_for_document(doc_id).is_empty()
        {
            self.clear_document_disk_stamp(doc_id);
            self.editor.remove_document_analysis(doc_id);
        }
        if self.registry.active_document_id().is_some() {
            self.refresh_active_document()?;
        }
        self.sync_cursor_from_active_view();
        self.bump_tabs_gen();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
