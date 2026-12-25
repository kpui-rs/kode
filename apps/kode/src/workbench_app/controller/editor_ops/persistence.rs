// @author kongweiguang
#![deny(unsafe_code)]

//! Controller facade wiring `kode_buffer::save_reload` (`WP-ED-1d`) into live editor
//! documents: atomic save (`temp + sync_all + rename`), BOM/UTF-8/UTF-16/CRLF/LF round-trip
//! codecs, `AppendedTail` external reload fast-path, and dirty-buffer conflict protection.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use kode_buffer::save_reload::{
    DiskStamp, EncodingSpec, ExternalReloadKind, SaveJobResult, check_external_change, save_atomic,
    stamp_file_bytes,
};
use kode_buffer::{ByteOffset, EditTransaction, TextEncoding};
use kode_core::services::DocumentId;

use super::super::KodeWorkbench;

thread_local! {
    /// Tracks last known on-disk `DiskStamp` per open `DocumentId` so `WorkspaceWatcher`
    /// batches trigger live `AppendedTail` / `FullReload` / `ConflictDirty` reconciliation.
    static DOCUMENT_DISK_STAMPS: RefCell<BTreeMap<DocumentId, DiskStamp>> =
        const { RefCell::new(BTreeMap::new()) };
}

/// Records the authoritative on-disk `DiskStamp` for `doc_id` after open, save, or reload.
pub(crate) fn record_document_disk_stamp(doc_id: DocumentId, path: &Path) {
    if let Some(stamp) = read_disk_stamp(path) {
        DOCUMENT_DISK_STAMPS.with(|map| {
            if let Ok(mut guard) = map.try_borrow_mut() {
                guard.insert(doc_id, stamp);
            }
        });
    }
}

/// Removes retained `DiskStamp` metadata when a document is closed.
pub(crate) fn clear_document_disk_stamp(doc_id: DocumentId) {
    DOCUMENT_DISK_STAMPS.with(|map| {
        if let Ok(mut guard) = map.try_borrow_mut() {
            guard.remove(&doc_id);
        }
    });
}

fn lookup_document_disk_stamp(doc_id: DocumentId) -> Option<DiskStamp> {
    DOCUMENT_DISK_STAMPS.with(|map| map.try_borrow().ok()?.get(&doc_id).copied())
}

impl KodeWorkbench {
    /// Captures the active document's `EncodingSpec` (encoding, BOM policy, line ending).
    #[must_use]
    pub(crate) fn active_encoding_spec(&self) -> EncodingSpec {
        let Some(tab) = self.active_tab() else {
            return EncodingSpec::default();
        };
        let buf = tab.buffer();
        let has_bom = buf
            .metadata()
            .path()
            .and_then(|p| fs::read(p).ok())
            .is_some_and(|raw| {
                let (_, bom) = kode_buffer::save_reload::detect_encoding(&raw);
                bom
            });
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
        let Some((path, text, spec)) = self.registry.document(doc_id).and_then(|tab| {
            let path = tab.buffer().metadata().path()?.to_path_buf();
            let raw = fs::read(&path).ok()?;
            let (_, has_bom) = kode_buffer::save_reload::detect_encoding(&raw);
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
            ))
        }) else {
            return Ok(None);
        };
        let result = save_atomic(&path, &text, spec).map_err(|e| format!("atomic save failed: {e}"))?;
        if let Some(tab) = self.registry.document_mut(doc_id) {
            tab.buffer_mut().set_encoding(spec.encoding);
            tab.buffer_mut().set_line_ending(spec.line_ending);
            let _ = tab.buffer_mut().mark_saved_current();
        }
        if let Some(entry) = self.undo_history.get_mut(&doc_id) {
            entry.mark_saved();
        }
        DOCUMENT_DISK_STAMPS.with(|map| {
            if let Ok(mut guard) = map.try_borrow_mut() {
                guard.insert(doc_id, result.stamp);
            }
        });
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
        let result = save_atomic(&path, &text, spec)
            .map_err(|e| format!("atomic save failed: {e}"))?;
        if let Some(tab) = self.registry.document_mut(doc_id) {
            tab.buffer_mut().set_encoding(spec.encoding);
            tab.buffer_mut().set_line_ending(spec.line_ending);
            // Reload metadata/clean flag through buffer's own clean transition when unchanged.
            let _ = tab.buffer_mut().mark_saved_current();
        }
        if let Some(entry) = self.undo_history.get_mut(&doc_id) {
            entry.mark_saved();
        }
        DOCUMENT_DISK_STAMPS.with(|map| {
            if let Ok(mut guard) = map.try_borrow_mut() {
                guard.insert(doc_id, result.stamp);
            }
        });
        self.git_refresh_dirty = true;
        Ok(result)
    }

    /// Reconciles the active open document against disk after a `WorkspaceWatcher` batch.
    pub(crate) fn poll_active_external_reload(&mut self) -> bool {
        let Some(doc_id) = self.registry.active_document_id() else {
            return false;
        };
        let Some(path) = self
            .active_tab()
            .and_then(|t| t.buffer().metadata().path().map(Path::to_path_buf))
        else {
            return false;
        };
        let Some(baseline) = lookup_document_disk_stamp(doc_id) else {
            record_document_disk_stamp(doc_id, &path);
            return false;
        };
        match self.check_active_external_change(&baseline) {
            Ok(ExternalReloadKind::Unchanged) => false,
            Ok(ExternalReloadKind::ConflictDirty) => {
                self.push_service_error(
                    "external disk change conflicts with unsaved edits".to_string(),
                );
                false
            }
            Ok(kind) => match self.apply_active_external_reload(&kind) {
                Ok(changed) => {
                    if changed {
                        record_document_disk_stamp(doc_id, &path);
                    }
                    changed
                }
                Err(err) => {
                    self.push_service_error(err);
                    false
                }
            },
            Err(err) => {
                self.push_service_error(err);
                false
            }
        }
    }

    /// Checks the active file-backed document against `baseline` for external changes on disk,
    /// using the `AppendedTail` fast-path and protecting unsaved edits with `ConflictDirty`.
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
    /// Returns `Ok(true)` when the buffer updated, `Ok(false)` on `Unchanged`/`ConflictDirty`.
    pub(crate) fn apply_active_external_reload(
        &mut self,
        kind: &ExternalReloadKind,
    ) -> Result<bool, String> {
        match kind {
            ExternalReloadKind::Unchanged | ExternalReloadKind::ConflictDirty => Ok(false),
            ExternalReloadKind::MissingOnDisk => {
                Err("document was deleted or moved on disk".to_string())
            }
            ExternalReloadKind::AppendedTail(tail) => {
                if tail.is_empty() {
                    return Ok(false);
                }
                let doc_id = self
                    .registry
                    .active_document_id()
                    .ok_or_else(|| "no active document id".to_string())?;
                {
                    let tab = self
                        .registry
                        .document_mut(doc_id)
                        .ok_or_else(|| "active document unavailable".to_string())?;
                    let eof = ByteOffset(tab.buffer().len());
                    let tx = EditTransaction::single(tab.buffer().revision(), eof, eof, tail);
                    let entry = self.undo_history.entry(doc_id).or_default();
                    entry.apply_external_transaction(tab.buffer_mut(), tx)?;
                    let _ = tab.buffer_mut().mark_saved_current();
                    entry.mark_saved();
                    self.editor.refresh(tab)?;
                }
                self.sync_cursor_from_active_view();
                Ok(true)
            }
            ExternalReloadKind::FullReload(content, spec) => {
                let doc_id = self
                    .registry
                    .active_document_id()
                    .ok_or_else(|| "no active document id".to_string())?;
                {
                    let tab = self
                        .registry
                        .document_mut(doc_id)
                        .ok_or_else(|| "active document unavailable".to_string())?;
                    let end = ByteOffset(tab.buffer().len());
                    let tx =
                        EditTransaction::single(tab.buffer().revision(), ByteOffset::ZERO, end, content);
                    let entry = self.undo_history.entry(doc_id).or_default();
                    entry.apply_external_transaction(tab.buffer_mut(), tx)?;
                    tab.buffer_mut().set_encoding(spec.encoding);
                    tab.buffer_mut().set_line_ending(spec.line_ending);
                    let _ = tab.buffer_mut().mark_saved_current();
                    entry.mark_saved();
                    self.editor.refresh(tab)?;
                }
                self.sync_cursor_from_active_view();
                Ok(true)
            }
        }
    }

    /// Reads the raw on-disk encoding label for the active document (exposing BOM/UTF-16/CJK).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn active_encoding_kind(&self) -> TextEncoding {
        self.active_encoding_spec().encoding
    }
}

/// Reads bytes + mtime for `path` into a `DiskStamp`.
fn read_disk_stamp(path: &Path) -> Option<DiskStamp> {
    let bytes = fs::read(path).ok()?;
    let modified_ns = fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos());
    Some(stamp_file_bytes(&bytes, modified_ns))
}
