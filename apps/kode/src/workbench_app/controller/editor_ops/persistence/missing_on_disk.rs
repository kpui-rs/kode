// @author kongweiguang
#![deny(unsafe_code)]

//! Graceful `ExternalReloadKind::MissingOnDisk` state, restore flow, and inactive-tab reloads.
//!
//! External deletion never pushes a raw error toast or drops the in-memory buffer. Instead each
//! document records membership in `w8.missing_on_disk`, enabling a calm recovery banner with
//! `Save to Restore` and `Close Tab` plus a subtle tab indicator.

use std::fs;
use std::path::Path;

use kode_buffer::save_reload::{
    EncodingSpec, ExternalReloadKind, SaveJobResult, check_external_change, save_atomic,
};
use kode_buffer::{ByteOffset, EditTransaction};
use kode_core::services::DocumentId;

use super::super::super::KodeWorkbench;
use super::read_has_bom;

impl KodeWorkbench {
    /// Returns whether `doc_id` is currently marked as deleted or moved on disk.
    #[must_use]
    pub(crate) fn is_document_missing_on_disk(&self, doc_id: DocumentId) -> bool {
        self.w8.missing_on_disk.contains(&doc_id)
    }

    /// Returns whether the active document is currently marked as deleted or moved on disk.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_active_missing_on_disk(&self) -> bool {
        self.registry
            .active_document_id()
            .is_some_and(|doc_id| self.is_document_missing_on_disk(doc_id))
    }

    /// Returns sorted raw view IDs for every open tab whose document is missing on disk.
    ///
    /// Returns an empty `Vec` with zero heap allocation in the common case where no file is gone.
    #[must_use]
    pub(crate) fn missing_on_disk_view_ids(&self) -> Vec<u64> {
        if self.w8.missing_on_disk.is_empty() {
            return Vec::new();
        }
        let mut views = Vec::new();
        for &doc_id in &self.w8.missing_on_disk {
            for view_id in self.registry.views_for_document(doc_id) {
                views.push(view_id.raw());
            }
        }
        views.sort_unstable();
        views.dedup();
        views
    }

    /// Returns a cheap order-stable signature of all documents currently missing on disk.
    ///
    /// Short-circuits to `0` when empty so `ImpactSnapshot::capture` pays zero hashing cost on
    /// normal idle, typing, and scroll frames.
    #[must_use]
    pub(crate) fn missing_on_disk_signature(&self) -> u64 {
        if self.w8.missing_on_disk.is_empty() {
            return 0;
        }
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for doc_id in &self.w8.missing_on_disk {
            hash ^= doc_id.raw();
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3_u64);
        }
        hash ^ (self.w8.missing_on_disk.len() as u64).rotate_left(32)
    }

    /// Marks `doc_id` as missing on disk without touching its in-memory buffer.
    ///
    /// Returns `true` only when the flag transitioned from present to missing.
    pub(crate) fn mark_missing_on_disk(&mut self, doc_id: DocumentId) -> bool {
        self.w8.missing_on_disk.insert(doc_id)
    }

    /// Clears the missing-on-disk marker for `doc_id`.
    ///
    /// Returns `true` only when the flag transitioned from missing to present.
    pub(crate) fn clear_missing_on_disk(&mut self, doc_id: DocumentId) -> bool {
        self.w8.missing_on_disk.remove(&doc_id)
    }

    /// Writes `doc_id`'s in-memory buffer back to its original path to restore a deleted file.
    ///
    /// Recreates any deleted parent directories, preserves encoding/BOM/line endings via atomic
    /// save, refreshes `disk_stamps`, and clears `missing_on_disk` and any stale conflict state.
    pub(crate) fn restore_missing_document(
        &mut self,
        doc_id: DocumentId,
    ) -> Result<SaveJobResult, String> {
        let (path, text, spec) = self
            .registry
            .document(doc_id)
            .and_then(|tab| {
                let path = tab.buffer().metadata().path()?.to_path_buf();
                let text = tab.buffer().read_text().ok()?;
                Some((
                    path,
                    text,
                    EncodingSpec {
                        encoding: tab.buffer().metadata().encoding(),
                        has_bom: tab.buffer().metadata().has_bom(),
                        line_ending: tab.buffer().metadata().line_ending(),
                    },
                ))
            })
            .ok_or_else(|| "missing document target is unavailable".to_string())?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to recreate parent directory: {e}"))?;
        }
        let result =
            save_atomic(&path, &text, spec).map_err(|e| format!("restore save failed: {e}"))?;
        if let Some(tab) = self.registry.document_mut(doc_id) {
            tab.buffer_mut().set_encoding(spec.encoding);
            tab.buffer_mut().set_line_ending(spec.line_ending);
            let _ = tab.buffer_mut().mark_saved_current();
            let _ = tab.buffer_mut().adopt_external_write_baseline(&path);
        }
        if let Some(entry) = self.undo_history.get_mut(&doc_id) {
            entry.mark_saved();
        }
        self.w8.disk_stamps.insert(doc_id, result.stamp);
        self.w8.missing_on_disk.remove(&doc_id);
        self.w8.external_conflicts.remove(&doc_id);
        self.git_refresh_dirty = true;
        if self.registry.active_document_id() == Some(doc_id) {
            let _ = self.replace_active_document_analysis();
        }
        Ok(result)
    }

    /// Reconciles every open file-backed tab (active and inactive) after a watcher batch.
    ///
    /// Clean inactive tabs reload silently on external modification; deleted active and inactive
    /// tabs transition to `missing_on_disk = true` while preserving their buffers intact.
    /// Because callers invoke this only after a `WorkspaceWatcher` batch arrives, idle, typing,
    /// and scroll frames pay zero overhead.
    pub(crate) fn poll_all_open_external_reloads(&mut self) -> bool {
        let active_doc_id = self.registry.active_document_id();
        let targets: Vec<(DocumentId, bool)> = self
            .registry
            .documents()
            .filter(|tab| tab.buffer().metadata().path().is_some())
            .map(|tab| {
                let doc_id = tab.document_id();
                (doc_id, active_doc_id == Some(doc_id))
            })
            .collect();
        let mut changed = false;
        for (doc_id, is_active) in targets {
            if self.poll_document_external_reload(doc_id, is_active) {
                changed = true;
            }
        }
        changed
    }

    /// Reconciles one file-backed document against its recorded `DiskStamp` baseline.
    pub(crate) fn poll_document_external_reload(
        &mut self,
        doc_id: DocumentId,
        is_active: bool,
    ) -> bool {
        let Some((path, is_dirty, spec)) = self.registry.document(doc_id).and_then(|tab| {
            let path = tab.buffer().metadata().path()?.to_path_buf();
            let has_bom = if path.exists() {
                read_has_bom(&path)
            } else {
                tab.buffer().metadata().has_bom()
            };
            Some((
                path,
                tab.buffer().is_dirty(),
                EncodingSpec {
                    encoding: tab.buffer().metadata().encoding(),
                    has_bom,
                    line_ending: tab.buffer().metadata().line_ending(),
                },
            ))
        }) else {
            return false;
        };
        let Some(baseline) = self.w8.disk_stamps.get(&doc_id).copied() else {
            self.record_document_disk_stamp(doc_id, &path);
            return false;
        };
        match check_external_change(&path, &baseline, is_dirty, spec) {
            Ok(ExternalReloadKind::Unchanged) => self.clear_missing_on_disk(doc_id),
            Ok(ExternalReloadKind::MissingOnDisk) => self.mark_missing_on_disk(doc_id),
            Ok(ExternalReloadKind::ConflictDirty) => {
                let cleared_missing = self.clear_missing_on_disk(doc_id);
                self.record_external_conflict(doc_id, &path);
                if is_active {
                    self.push_service_error(
                        "external disk change conflicts with unsaved edits".to_string(),
                    );
                }
                cleared_missing
            }
            Ok(ExternalReloadKind::AppendedTail(tail)) if tail.is_empty() => {
                self.clear_missing_on_disk(doc_id)
            }
            Ok(ExternalReloadKind::AppendedTail(tail)) => {
                match self.apply_reload_edit_for_doc(doc_id, &tail, None, is_active) {
                    Ok(()) => {
                        self.clear_missing_on_disk(doc_id);
                        self.record_document_disk_stamp(doc_id, &path);
                        true
                    }
                    Err(err) => {
                        if is_active {
                            self.push_service_error(err);
                        }
                        false
                    }
                }
            }
            Ok(ExternalReloadKind::FullReload(content, full_spec)) => {
                match self.apply_reload_edit_for_doc(doc_id, &content, Some(full_spec), is_active) {
                    Ok(()) => {
                        self.clear_missing_on_disk(doc_id);
                        self.record_document_disk_stamp(doc_id, &path);
                        true
                    }
                    Err(err) => {
                        if is_active {
                            self.push_service_error(err);
                        }
                        false
                    }
                }
            }
            Err(err) => {
                if is_active {
                    self.push_service_error(format!("external change check failed: {err}"));
                }
                false
            }
        }
    }

    /// Re-baselines `doc_id` on disk and applies an external reload edit cleanly.
    ///
    /// Active documents refresh analysis and cursor immediately; inactive documents drop stale
    /// analysis and invalidate LSP diagnostics so switching back reflects the reloaded text.
    pub(super) fn apply_reload_edit_for_doc(
        &mut self,
        doc_id: DocumentId,
        text: &str,
        full_spec: Option<EncodingSpec>,
        is_active: bool,
    ) -> Result<(), String> {
        let path: Option<std::path::PathBuf> = self
            .registry
            .document(doc_id)
            .and_then(|t| t.buffer().metadata().path().map(Path::to_path_buf));
        let buf_id_raw = {
            let tab = self
                .registry
                .document_mut(doc_id)
                .ok_or_else(|| "reload target document unavailable".to_string())?;
            if let Some(path) = path.as_deref() {
                tab.buffer_mut()
                    .adopt_external_write_baseline(path)
                    .map_err(|e| format!("external baseline adopt failed: {e}"))?;
            }
            let end = ByteOffset(tab.buffer().len());
            let start = if full_spec.is_some() {
                ByteOffset::ZERO
            } else {
                end
            };
            let tx = EditTransaction::single(tab.buffer().revision(), start, end, text);
            let entry = self.undo_history.entry(doc_id).or_default();
            entry.apply_external_transaction(tab.buffer_mut(), tx)?;
            if let Some(spec) = full_spec {
                tab.buffer_mut().set_encoding(spec.encoding);
                tab.buffer_mut().set_line_ending(spec.line_ending);
            }
            let _ = tab.buffer_mut().mark_saved_current();
            if let Some(path) = path.as_deref() {
                let _ = tab.buffer_mut().adopt_external_write_baseline(path);
            }
            entry.mark_saved();
            tab.buffer().id().raw()
        };
        if is_active {
            self.replace_active_document_analysis()?;
            self.sync_cursor_from_active_view();
        } else {
            self.editor.remove_document_analysis(doc_id);
            self.lsp.invalidate_document_diagnostics(buf_id_raw);
        }
        Ok(())
    }
}
