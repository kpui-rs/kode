// @author kongweiguang
#![deny(unsafe_code)]

//! E0-003: explicit external-modification conflict capture and resolution.
//!
//! Offers Compare, Keep Mine (Overwrite), Reload Disk, and Save As without ever discarding the
//! in-memory buffer implicitly. Every resolution clears the recorded conflict so `Ctrl+S` recovers.

use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use kode_buffer::save_reload::{EncodingSpec, decode_bytes, save_atomic, stamp_file_bytes};
use kode_buffer::{ByteOffset, DocumentRevision, EditTransaction};
use kode_core::services::DocumentId;
use kode_git::{DiffCompareMode, DiffDocument, RepositoryRevision};

use super::super::super::KodeWorkbench;
use super::read_has_bom;

/// UI-ready summary of an active external disk modification conflict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExternalConflictBannerView {
    pub(crate) display_name: String,
    pub(crate) disk_bytes: usize,
    pub(crate) local_bytes: usize,
    pub(crate) byte_delta: i64,
}

impl KodeWorkbench {
    /// Records the external disk conflict for `doc_id` so the user can resolve it explicitly.
    ///
    /// E0-003: this preserves the in-memory buffer untouched while capturing the disk version for
    /// Compare, Keep Mine (overwrite), Reload Disk, or Save As. Saving is never permanently blocked
    /// because any resolution clears the conflict and re-enables ordinary `Ctrl+S`.
    pub(crate) fn record_external_conflict(&mut self, doc_id: DocumentId, path: &Path) {
        let Ok(bytes) = fs::read(path) else {
            return;
        };
        let Ok((disk_text, spec)) = decode_bytes(&bytes, None) else {
            return;
        };
        let modified_ns = fs::metadata(path)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos());
        let disk_stamp = stamp_file_bytes(&bytes, modified_ns);
        self.w8.external_conflicts.insert(
            doc_id,
            super::super::super::workspace_dialog_state::ExternalConflictSnapshot {
                path: path.to_path_buf(),
                disk_text,
                spec,
                disk_stamp,
            },
        );
    }

    /// Returns a compact banner summary for the active document's conflict, if one exists.
    pub(crate) fn active_external_conflict_banner(&self) -> Option<ExternalConflictBannerView> {
        let doc_id = self.registry.active_document_id()?;
        let conflict = self.w8.external_conflicts.get(&doc_id)?;
        let tab = self.registry.document(doc_id)?;
        let local_bytes = tab.buffer().len() as usize;
        let disk_bytes = conflict.disk_text.len();
        let raw_path = tab.display_path();
        let display_name = raw_path
            .rsplit(['/', '\\'])
            .next()
            .filter(|part| !part.is_empty())
            .unwrap_or(raw_path)
            .to_owned();
        Some(ExternalConflictBannerView {
            display_name,
            disk_bytes,
            local_bytes,
            byte_delta: local_bytes as i64 - disk_bytes as i64,
        })
    }

    /// Returns the recorded external conflict for the active document, if any.
    #[cfg(test)]
    pub(crate) fn active_external_conflict(
        &self,
    ) -> Option<(
        DocumentId,
        &super::super::super::workspace_dialog_state::ExternalConflictSnapshot,
    )> {
        let doc_id = self.registry.active_document_id()?;
        self.w8.external_conflicts.get(&doc_id).map(|c| (doc_id, c))
    }

    /// Returns the recorded external conflict for one document, if any.
    #[cfg(test)]
    pub(crate) fn external_conflict(
        &self,
        doc_id: DocumentId,
    ) -> Option<&super::super::super::workspace_dialog_state::ExternalConflictSnapshot> {
        self.w8.external_conflicts.get(&doc_id)
    }

    /// Returns `(mine, disk)` text for an explicit side-by-side comparison request.
    #[cfg(test)]
    pub(crate) fn external_conflict_compare(&self, doc_id: DocumentId) -> Option<(String, String)> {
        let conflict = self.w8.external_conflicts.get(&doc_id)?;
        let mine = self.registry.document(doc_id)?.buffer().read_text().ok()?;
        Some((mine, conflict.disk_text.clone()))
    }

    /// Opens a read-only Disk vs Local diff inside the workbench's side-by-side Diff viewer.
    pub(crate) fn open_external_conflict_diff(&mut self, doc_id: DocumentId) -> Result<(), String> {
        let conflict = self
            .w8
            .external_conflicts
            .get(&doc_id)
            .ok_or_else(|| "no external conflict to compare".to_string())?;
        let tab = self
            .registry
            .document(doc_id)
            .ok_or_else(|| "conflict document is unavailable".to_string())?;
        let local_text = tab
            .buffer()
            .read_text()
            .map_err(|e| format!("failed to read local buffer for diff: {e}"))?;
        let raw_name = tab.display_path();
        let name = raw_name
            .rsplit(['/', '\\'])
            .next()
            .filter(|part| !part.is_empty())
            .unwrap_or(raw_name);
        let left_label = format!("{name} (Disk)");
        let right_label = format!("{name} (Local)");
        let label = format!("{left_label} ↔ {right_label}");
        let doc = DiffDocument::compute(
            1,
            label,
            DiffCompareMode::HeadVsWorktree,
            &conflict.disk_text,
            &local_text,
            RepositoryRevision::new(1),
            DocumentRevision::new(1),
        )
        .map_err(|e| format!("failed to compute conflict diff: {e}"))?;
        self.git_log
            .set_standalone_diff_doc_with_sides(doc, left_label, right_label);
        self.sync_diff_active();
        Ok(())
    }

    /// Resolves the active document's conflict by opening the Disk vs Local diff.
    pub(crate) fn open_active_external_conflict_diff(&mut self) -> Result<(), String> {
        let doc_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| "no active document with conflict".to_string())?;
        self.open_external_conflict_diff(doc_id)
    }

    /// Resolves the active document's conflict by reloading from disk.
    pub(crate) fn resolve_active_external_conflict_reload_disk(&mut self) -> Result<(), String> {
        let doc_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| "no active document with conflict".to_string())?;
        self.resolve_external_conflict_reload_disk(doc_id)
    }

    /// Resolves the active document's conflict by overwriting disk with the local buffer.
    pub(crate) fn resolve_active_external_conflict_keep_mine(&mut self) -> Result<(), String> {
        let doc_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| "no active document with conflict".to_string())?;
        self.resolve_external_conflict_keep_mine(doc_id)
    }

    /// Resolves the active document's conflict by saving a sibling copy (`stem.mine.ext`).
    pub(crate) fn resolve_active_external_conflict_save_as_copy(
        &mut self,
    ) -> Result<String, String> {
        let doc_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| "no active document with conflict".to_string())?;
        self.resolve_external_conflict_save_as_copy(doc_id)
    }

    /// Saves the local buffer to a unique sibling copy (`stem.mine.ext`) and clears the conflict.
    pub(crate) fn resolve_external_conflict_save_as_copy(
        &mut self,
        doc_id: DocumentId,
    ) -> Result<String, String> {
        let rel = self
            .registry
            .document(doc_id)
            .map(|tab| tab.display_path().to_owned())
            .ok_or_else(|| "conflict document is unavailable".to_string())?;
        let target_rel = unique_conflict_copy_relative(&self.root, &rel);
        self.resolve_external_conflict_save_as(doc_id, &target_rel)?;
        Ok(target_rel)
    }

    /// Resolves an external conflict by overwriting the disk file with the in-memory buffer.
    ///
    /// This is the explicit "Keep Mine (Overwrite)" choice. It writes atomically through the same
    /// directory, preserving encoding/BOM/line endings, then marks the buffer clean and clears the
    /// conflict so a following `Ctrl+S` succeeds normally.
    pub(crate) fn resolve_external_conflict_keep_mine(
        &mut self,
        doc_id: DocumentId,
    ) -> Result<(), String> {
        let (path, text, spec) = self
            .registry
            .document(doc_id)
            .and_then(|tab| {
                let path = tab.buffer().metadata().path()?.to_path_buf();
                let text = tab.buffer().read_text().ok()?;
                let has_bom = read_has_bom(&path);
                Some((
                    path,
                    text,
                    EncodingSpec {
                        encoding: tab.buffer().metadata().encoding(),
                        has_bom,
                        line_ending: tab.buffer().metadata().line_ending(),
                    },
                ))
            })
            .ok_or_else(|| "external conflict target is unavailable".to_string())?;
        let result =
            save_atomic(&path, &text, spec).map_err(|e| format!("overwrite save failed: {e}"))?;
        if let Some(tab) = self.registry.document_mut(doc_id) {
            tab.buffer_mut().set_encoding(spec.encoding);
            tab.buffer_mut().set_line_ending(spec.line_ending);
            let _ = tab.buffer_mut().adopt_external_write_baseline(&path);
        }
        if let Some(entry) = self.undo_history.get_mut(&doc_id) {
            entry.mark_saved();
        }
        self.w8.disk_stamps.insert(doc_id, result.stamp);
        self.w8.missing_on_disk.remove(&doc_id);
        self.w8.external_conflicts.remove(&doc_id);
        self.w8.discarded_recovery.remove(&doc_id);
        self.git_refresh_dirty = true;
        Ok(())
    }

    /// Resolves an external conflict by reloading the disk version into the buffer.
    ///
    /// Caret and scroll are preserved because the reload is applied as one external edit through
    /// the same doc pipeline rather than recreating the view. The conflict is cleared afterwards.
    pub(crate) fn resolve_external_conflict_reload_disk(
        &mut self,
        doc_id: DocumentId,
    ) -> Result<(), String> {
        let conflict = self
            .w8
            .external_conflicts
            .get(&doc_id)
            .cloned()
            .ok_or_else(|| "no external conflict to reload".to_string())?;
        {
            let tab = self
                .registry
                .document_mut(doc_id)
                .ok_or_else(|| "conflict document is unavailable".to_string())?;
            // Adopt the new on-disk baseline before applying the reload transaction so
            // `ensure_recovery()` never fails with BaselineMismatch if the stream was retired.
            tab.buffer_mut()
                .adopt_external_write_baseline(&conflict.path)
                .map_err(|e| format!("external baseline adopt failed: {e}"))?;
            let end = ByteOffset(tab.buffer().len());
            let tx = EditTransaction::single(
                tab.buffer().revision(),
                ByteOffset::ZERO,
                end,
                &conflict.disk_text,
            );
            let entry = self.undo_history.entry(doc_id).or_default();
            entry.apply_external_transaction(tab.buffer_mut(), tx)?;
            tab.buffer_mut().set_encoding(conflict.spec.encoding);
            tab.buffer_mut().set_line_ending(conflict.spec.line_ending);
            let _ = tab
                .buffer_mut()
                .adopt_external_write_baseline(&conflict.path);
            entry.mark_saved();
        }
        self.w8.disk_stamps.insert(doc_id, conflict.disk_stamp);
        self.w8.missing_on_disk.remove(&doc_id);
        self.w8.external_conflicts.remove(&doc_id);
        if self.registry.active_document_id() == Some(doc_id) {
            self.replace_active_document_analysis()?;
            self.sync_cursor_from_active_view();
        }
        Ok(())
    }

    /// Resolves an external conflict by writing the in-memory buffer to a new path ("Save As").
    pub(crate) fn resolve_external_conflict_save_as(
        &mut self,
        doc_id: DocumentId,
        target_relative: &str,
    ) -> Result<(), String> {
        let (text, spec) = self
            .registry
            .document(doc_id)
            .and_then(|tab| {
                let text = tab.buffer().read_text().ok()?;
                Some((
                    text,
                    EncodingSpec {
                        encoding: tab.buffer().metadata().encoding(),
                        has_bom: tab.buffer().metadata().has_bom(),
                        line_ending: tab.buffer().metadata().line_ending(),
                    },
                ))
            })
            .ok_or_else(|| "conflict document is unavailable".to_string())?;
        let target = self.root.join(target_relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("save-as directory creation failed: {e}"))?;
        }
        let result =
            save_atomic(&target, &text, spec).map_err(|e| format!("save-as write failed: {e}"))?;
        let resource_id = self
            .registry
            .document(doc_id)
            .map(|tab| tab.resource_id())
            .ok_or_else(|| "conflict document is unavailable".to_string())?;
        // Rebind through the registry so the document keeps identity, undo history, and views.
        let rebind_id = self
            .registry
            .rebind_file_path(resource_id, &target, target_relative)
            .map_err(|e| format!("save-as rebind failed: {e}"))?;
        debug_assert_eq!(rebind_id, doc_id);
        if let Some(tab) = self.registry.document_mut(doc_id) {
            let _ = tab.buffer_mut().adopt_external_write_baseline(&target);
        }
        if let Some(entry) = self.undo_history.get_mut(&doc_id) {
            entry.mark_saved();
        }
        self.w8.disk_stamps.insert(doc_id, result.stamp);
        self.w8.missing_on_disk.remove(&doc_id);
        self.w8.external_conflicts.remove(&doc_id);
        self.git_refresh_dirty = true;
        Ok(())
    }
}

/// Computes a non-existing sibling copy path such as `src/app.mine.rs` or `src/app.mine-2.rs`.
fn unique_conflict_copy_relative(root: &Path, relative_path: &str) -> String {
    let normalized = relative_path.replace('\\', "/");
    let (dir, filename) = match normalized.rsplit_once('/') {
        Some((d, f)) => (Some(d), f),
        None => (None, normalized.as_str()),
    };
    let (stem, ext) = match filename.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, Some(e)),
        _ => (filename, None),
    };
    for idx in 1..=999_u32 {
        let candidate_name = match (idx, ext) {
            (1, Some(e)) => format!("{stem}.mine.{e}"),
            (1, None) => format!("{stem}.mine"),
            (n, Some(e)) => format!("{stem}.mine-{n}.{e}"),
            (n, None) => format!("{stem}.mine-{n}"),
        };
        let candidate_rel = match dir {
            Some(d) => format!("{d}/{candidate_name}"),
            None => candidate_name,
        };
        if !root.join(&candidate_rel).exists() {
            return candidate_rel;
        }
    }
    match dir {
        Some(d) => format!("{d}/{stem}.mine-copy"),
        None => format!("{stem}.mine-copy"),
    }
}
