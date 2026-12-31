// @author kongweiguang
#![deny(unsafe_code)]

//! Controller facade wiring `kode_buffer::save_reload` (`WP-ED-1d`) into live editor
//! documents: atomic save (`temp + sync_all + rename`), BOM/UTF-8/UTF-16/CRLF/LF round-trip
//! codecs, `AppendedTail` external reload fast-path, and dirty-buffer conflict protection.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use kode_buffer::save_reload::{
    DiskStamp, EncodingSpec, ExternalReloadKind, SaveJobResult, save_atomic, stamp_file_streaming,
};
#[cfg(test)]
use kode_buffer::save_reload::check_external_change;
use kode_buffer::TextEncoding;
use kode_core::services::DocumentId;

use super::super::KodeWorkbench;

mod auto_save;
#[cfg(test)]
mod persistence_tests;
#[cfg(test)]
mod trash_tests;
#[cfg(test)]
mod e4_tests;
mod encoding_ops;
mod external_conflict;
mod missing_on_disk;
#[cfg(test)]
mod missing_on_disk_tests;
mod permanent_delete;
mod save_actions;
#[cfg(test)]
mod save_actions_tests;

pub(crate) use self::auto_save::{AutoSaveMode, AutoSaveScheduler};
pub(crate) use self::save_actions::SaveActionsPolicy;
#[cfg(test)]
pub(crate) use self::permanent_delete::TrashAttemptOutcome;

impl KodeWorkbench {
    /// Records the authoritative on-disk `DiskStamp` for `doc_id` inside this workbench.
    pub(crate) fn record_document_disk_stamp(&mut self, doc_id: DocumentId, path: &Path) {
        if let Some(stamp) = read_disk_stamp(path) {
            self.w8.disk_stamps.insert(doc_id, stamp);
        }
    }

    /// Removes retained `DiskStamp` metadata when a document is closed in this workbench.
    pub(crate) fn clear_document_disk_stamp(&mut self, doc_id: DocumentId) {
        self.w8.disk_stamps.remove(&doc_id);
        self.w8.missing_on_disk.remove(&doc_id);
        self.w8.auto_save_scheduler.clear_clean(doc_id);
    }

    /// Captures the active document's `EncodingSpec` (encoding, BOM policy, line ending),
    /// reading at most 4 leading bytes to probe BOM markers.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn active_encoding_spec(&self) -> EncodingSpec {
        let Some(tab) = self.active_tab() else {
            return EncodingSpec::default();
        };
        let buf = tab.buffer();
        let has_bom = buf.metadata().path().is_some_and(read_has_bom);
        EncodingSpec {
            encoding: buf.metadata().encoding(),
            has_bom,
            line_ending: buf.metadata().line_ending(),
        }
    }

    /// Computes a `DiskStamp` for the active file-backed document directly from disk.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn disk_stamp_for_active(&self) -> Option<DiskStamp> {
        let path = self.active_tab()?.buffer().metadata().path()?.to_path_buf();
        read_disk_stamp(&path)
    }

    /// Saves `doc_id` atomically via `kode_buffer::save_reload::save_atomic` when the on-disk
    /// file uses a non-UTF-8 encoding or BOM so saving never silently strips BOM or encoding.
    pub(crate) fn save_document_atomic_if_encoded(
        &mut self,
        doc_id: DocumentId,
    ) -> Result<Option<SaveJobResult>, String> {
        let Some((path, text, spec, captured_revision)) =
            self.registry.document(doc_id).and_then(|tab| {
                let path = tab.buffer().metadata().path()?.to_path_buf();
                let has_bom = read_has_bom(&path);
                let encoding = tab.buffer().metadata().encoding();
                if !has_bom && matches!(encoding, TextEncoding::Utf8) {
                    return None;
                }
                let text = tab.buffer().read_text().ok()?;
                Some((
                    path,
                    text,
                    EncodingSpec {
                        encoding,
                        has_bom,
                        line_ending: tab.buffer().metadata().line_ending(),
                    },
                    tab.buffer().revision(),
                ))
            })
        else {
            return Ok(None);
        };
        let result =
            save_atomic(&path, &text, spec).map_err(|e| format!("atomic save failed: {e}"))?;
        // Revision fence: clear the dirty flag only if the live revision still matches the one
        // captured when this save started. Concurrent edits keep the document dirty.
        if let Some(tab) = self.registry.document_mut(doc_id) {
            tab.buffer_mut().set_encoding(spec.encoding);
            tab.buffer_mut().set_line_ending(spec.line_ending);
            if tab.buffer().revision() == captured_revision {
                let _ = tab.buffer_mut().mark_saved_current();
            }
        }
        if self
            .registry
            .document(doc_id)
            .is_some_and(|tab| tab.buffer().revision() == captured_revision)
            && let Some(entry) = self.undo_history.get_mut(&doc_id)
        {
            entry.mark_saved();
        }
        self.w8.disk_stamps.insert(doc_id, result.stamp);
        self.w8.missing_on_disk.remove(&doc_id);
        self.git_refresh_dirty = true;
        Ok(Some(result))
    }

    /// Saves the active file-backed document atomically via `kode_buffer::save_reload::save_atomic`
    /// while preserving exact encoding, BOM, and line-ending metadata, then marks `GroupedHistory`
    /// clean and seals the undo merge window.
    #[cfg(test)]
    pub(crate) fn save_active_atomic(&mut self) -> Result<SaveJobResult, String> {
        let (doc_id, path, text, spec) = {
            let tab = self
                .active_tab()
                .ok_or_else(|| "no active document to save".to_string())?;
            let path = tab
                .buffer()
                .metadata()
                .path()
                .ok_or_else(|| "untitled document has no target path".to_string())?
                .to_path_buf();
            let text = tab
                .buffer()
                .read_text()
                .map_err(|e| format!("failed to read buffer for atomic save: {e}"))?;
            let spec = self.active_encoding_spec();
            let doc_id = self
                .registry
                .active_document_id()
                .ok_or_else(|| "no active document id".to_string())?;
            (doc_id, path, text, spec)
        };
        let result =
            save_atomic(&path, &text, spec).map_err(|e| format!("atomic save failed: {e}"))?;
        if let Some(tab) = self.registry.document_mut(doc_id) {
            tab.buffer_mut().set_encoding(spec.encoding);
            tab.buffer_mut().set_line_ending(spec.line_ending);
            // Reload metadata/clean flag through buffer's own clean transition when unchanged.
            let _ = tab.buffer_mut().mark_saved_current();
        }
        if let Some(entry) = self.undo_history.get_mut(&doc_id) {
            entry.mark_saved();
        }
        self.w8.disk_stamps.insert(doc_id, result.stamp);
        self.w8.missing_on_disk.remove(&doc_id);
        self.git_refresh_dirty = true;
        Ok(result)
    }

    /// Reconciles the active open document against disk after a `WorkspaceWatcher` batch.
    pub(crate) fn poll_active_external_reload(&mut self) -> bool {
        let Some(doc_id) = self.registry.active_document_id() else {
            return false;
        };
        self.poll_document_external_reload(doc_id, true)
    }

    /// Checks the active file-backed document against `baseline` for external changes on disk,
    /// using the `AppendedTail` fast-path and protecting unsaved edits with `ConflictDirty`.
    #[cfg(test)]
    pub(crate) fn check_active_external_change(
        &self,
        baseline: &DiskStamp,
    ) -> Result<ExternalReloadKind, String> {
        let tab = self
            .active_tab()
            .ok_or_else(|| "no active document".to_string())?;
        let path = tab
            .buffer()
            .metadata()
            .path()
            .ok_or_else(|| "untitled document has no disk path".to_string())?;
        let spec = self.active_encoding_spec();
        check_external_change(path, baseline, tab.buffer().is_dirty(), spec)
            .map_err(|e| format!("external change check failed: {e}"))
    }

    /// Applies an `ExternalReloadKind` outcome safely onto the active document buffer.
    ///
    /// Returns `Ok(true)` when the buffer or missing-on-disk state changed, and `Ok(false)` on
    /// `Unchanged`, `ConflictDirty`, or repeated `MissingOnDisk`.
    pub(crate) fn apply_active_external_reload(
        &mut self,
        kind: &ExternalReloadKind,
    ) -> Result<bool, String> {
        let Some(doc_id) = self.registry.active_document_id() else {
            return Ok(false);
        };
        match kind {
            ExternalReloadKind::Unchanged | ExternalReloadKind::ConflictDirty => Ok(false),
            ExternalReloadKind::MissingOnDisk => Ok(self.mark_missing_on_disk(doc_id)),
            ExternalReloadKind::AppendedTail(tail) if tail.is_empty() => Ok(false),
            ExternalReloadKind::AppendedTail(tail) => {
                self.apply_reload_edit_for_doc(doc_id, tail, None, true)?;
                self.clear_missing_on_disk(doc_id);
                Ok(true)
            }
            ExternalReloadKind::FullReload(content, spec) => {
                self.apply_reload_edit_for_doc(doc_id, content, Some(*spec), true)?;
                self.clear_missing_on_disk(doc_id);
                Ok(true)
            }
        }
    }

    /// Saves dirty file-backed documents silently through the full atomic/encoded save path,
    /// refreshing `disk_stamps` and `undo_history` so auto-save never causes false conflicts.
    pub(crate) fn auto_save_dirty_file_backed(&mut self) -> Result<usize, String> {
        let _ = self.flush_deferred_analysis();
        let active_doc_id = self.registry.active_document_id();
        let targets: Vec<(DocumentId, kode_core::services::ResourceId)> = self
            .registry
            .documents()
            .filter(|entry| {
                entry.buffer().is_dirty()
                    && entry.buffer().metadata().path().is_some()
                    && !self.w8.external_conflicts.contains_key(&entry.document_id())
                    && !self.w8.missing_on_disk.contains(&entry.document_id())
            })
            .map(|entry| (entry.document_id(), entry.resource_id()))
            .collect();
        let mut saved = 0_usize;
        for (doc_id, resource_id) in targets {
            if self.save_single_document_for_auto_save(doc_id, resource_id, active_doc_id)? {
                saved = saved.saturating_add(1);
            }
        }
        Ok(saved)
    }

    /// Saves one file-backed document with encoding/BOM fidelity, disk-stamp refresh, and LSP sync.
    pub(super) fn save_single_document_for_auto_save(
        &mut self,
        doc_id: DocumentId,
        resource_id: kode_core::services::ResourceId,
        active_doc_id: Option<DocumentId>,
    ) -> Result<bool, String> {
        use kode_buffer::SaveOutcome;
        if let Some(_atomic) = self.save_document_atomic_if_encoded(doc_id)? {
            self.sync_lsp_after_auto_save(doc_id, active_doc_id);
            return Ok(true);
        }
        let (before_gen, outcome, after_gen, path) = {
            let tab = self
                .registry
                .document_mut(doc_id)
                .ok_or_else(|| "dirty document state is unavailable".to_string())?;
            let before_gen = tab.buffer().source_generation();
            let path = tab.buffer().metadata().path().map(Path::to_path_buf);
            let outcome = tab
                .buffer_mut()
                .save()
                .map_err(|error| format!("auto-save failed: {error}"))?;
            let after_gen = tab.buffer().source_generation();
            (before_gen, outcome, after_gen, path)
        };
        let published = matches!(
            outcome,
            SaveOutcome::Committed { .. }
                | SaveOutcome::CommittedRemapPending { .. }
                | SaveOutcome::CommittedDurabilityUncertain { .. }
        );
        self.record_save_outcome(doc_id, resource_id, &outcome);
        if published {
            if let Some(path) = path.as_deref() {
                self.record_document_disk_stamp(doc_id, path);
            }
            if let Some(entry) = self.undo_history.get_mut(&doc_id) {
                entry.mark_saved();
            }
        }
        // Invalidate/refresh LSP whenever source_generation actually advanced (including
        // RecoveryRequired after digest adoption), independent of committed-save count.
        if published || after_gen != before_gen {
            self.sync_lsp_after_auto_save(doc_id, active_doc_id);
        }
        Ok(published)
    }

    /// Updates editor identity and LSP diagnostics state after a published auto-save.
    fn sync_lsp_after_auto_save(
        &mut self,
        doc_id: DocumentId,
        active_doc_id: Option<DocumentId>,
    ) {
        let Some(tab) = self.registry.document(doc_id) else {
            return;
        };
        if active_doc_id == Some(doc_id) {
            let buffer = tab.buffer();
            self.editor.note_document_identity(
                doc_id,
                buffer.revision().raw(),
                buffer.source_generation().raw(),
                buffer.line_count(),
            );
            let grammar_generation = self.editor.grammar_generation();
            let _ = self.lsp.refresh_stamp(buffer, grammar_generation);
            let _ = self.lsp.sync_did_save(buffer.id().raw());
            self.request_analysis(doc_id);
        } else {
            self.lsp
                .invalidate_document_diagnostics(tab.buffer().id().raw());
        }
    }

    /// Reads the raw on-disk encoding label for the active document (exposing BOM/UTF-16/CJK).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn active_encoding_kind(&self) -> TextEncoding {
        self.active_encoding_spec().encoding
    }
}

/// Reads at most 4 leading bytes to detect UTF-8/UTF-16/UTF-32 BOM markers without loading
/// the full file into memory.
fn read_has_bom(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut head = [0_u8; 4];
    let Ok(read) = file.read(&mut head) else {
        return false;
    };
    let prefix = &head[..read];
    let (_, has_bom) = kode_buffer::save_reload::detect_encoding(prefix);
    has_bom
        || prefix.starts_with(&[0xFF, 0xFE, 0x00, 0x00])
        || prefix.starts_with(&[0x00, 0x00, 0xFE, 0xFF])
}

/// Streams `path` in fixed 64 KiB chunks into a `DiskStamp` without full-file allocation.
fn read_disk_stamp(path: &Path) -> Option<DiskStamp> {
    stamp_file_streaming(path).ok()
}
