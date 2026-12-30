// @author kongweiguang

//! Controller-side worktree/remote synchronization after branch operations.

use std::io::Read;
use std::path::Path;

use kode_buffer::save_reload::{EncodingSpec, ExternalReloadKind, check_external_change};
use kode_buffer::{ByteOffset, EditTransaction};
use kode_core::services::DocumentId;

use crate::workbench_app::controller::KodeWorkbench;

/// Schedules explorer, open buffers, Git snapshot, and log reload after a worktree change.
impl KodeWorkbench {
    /// Synchronizes dock views, open buffers (E4 rules), explorer, Git snapshot, and log.
    pub(crate) fn sync_after_branch_worktree_change(&mut self) {
        let _ = self.reload_open_buffers_after_checkout();
        let _ = self.refresh_workspace();
        self.request_git_async_refresh();
        self.git_log_mut().spawn_log_reload_async();
        self.git_refresh_dirty = true;
    }

    /// Refreshes branch/log metadata after remote-tracking refs change without touching buffers.
    pub(crate) fn sync_after_branch_remote_ref_change(&mut self) {
        let wake = self.wake.clone();
        let _ = self.git.request_async_refresh(move || {
            if let Some(handle) = wake.as_ref() {
                handle.notify();
            }
        });
        self.git_log_mut().spawn_log_reload_async();
        self.git_refresh_dirty = true;
    }

    /// Reloads clean buffers and records conflicts for dirty ones following E4 semantics.
    pub(crate) fn reload_open_buffers_after_checkout(&mut self) -> Result<usize, String> {
        let root = self.root.clone();
        let docs: Vec<(DocumentId, std::path::PathBuf, bool, EncodingSpec)> = self
            .registry
            .documents()
            .filter_map(|entry| {
                let path = entry.buffer().metadata().path()?.to_path_buf();
                if !path.starts_with(&root) {
                    return None;
                }
                let buffer = entry.buffer();
                let path_has_bom = path_has_bom(&path);
                let spec = EncodingSpec {
                    encoding: buffer.metadata().encoding(),
                    has_bom: path_has_bom,
                    line_ending: buffer.metadata().line_ending(),
                };
                Some((entry.document_id(), path, entry.buffer().is_dirty(), spec))
            })
            .collect();
        let active = self.registry.active_document_id();
        let mut changed = 0_usize;
        for (doc_id, path, dirty, spec) in docs {
            let Some(baseline) = self.w8.disk_stamps.get(&doc_id).copied() else {
                self.record_document_disk_stamp(doc_id, &path);
                continue;
            };
            let kind = match check_external_change(&path, &baseline, dirty, spec) {
                Ok(kind) => kind,
                Err(_) => continue,
            };
            match kind {
                ExternalReloadKind::Unchanged => {
                    if self.clear_missing_on_disk(doc_id) {
                        changed = changed.saturating_add(1);
                    }
                }
                ExternalReloadKind::ConflictDirty => {
                    self.clear_missing_on_disk(doc_id);
                    self.record_external_conflict(doc_id, &path);
                    changed = changed.saturating_add(1);
                }
                ExternalReloadKind::MissingOnDisk => {
                    if self.mark_missing_on_disk(doc_id) {
                        changed = changed.saturating_add(1);
                    }
                }
                ExternalReloadKind::AppendedTail(tail) if tail.is_empty() => {
                    if self.clear_missing_on_disk(doc_id) {
                        changed = changed.saturating_add(1);
                    }
                }
                ExternalReloadKind::AppendedTail(_) | ExternalReloadKind::FullReload(_, _) => {
                    let applied = if active == Some(doc_id) {
                        self.apply_active_external_reload(&kind).unwrap_or(false)
                    } else {
                        self.apply_external_reload_to_doc(doc_id, &kind)
                            .unwrap_or(false)
                    };
                    if applied {
                        self.clear_missing_on_disk(doc_id);
                        self.record_document_disk_stamp(doc_id, &path);
                        changed = changed.saturating_add(1);
                    }
                }
            }
        }
        Ok(changed)
    }

    /// Applies one external reload outcome onto a non-active document buffer.
    fn apply_external_reload_to_doc(
        &mut self,
        doc_id: DocumentId,
        kind: &ExternalReloadKind,
    ) -> Result<bool, String> {
        let path = self
            .registry
            .document(doc_id)
            .and_then(|tab| tab.buffer().metadata().path().map(Path::to_path_buf));
        match kind {
            ExternalReloadKind::Unchanged | ExternalReloadKind::ConflictDirty => Ok(false),
            ExternalReloadKind::MissingOnDisk => Ok(self.mark_missing_on_disk(doc_id)),
            ExternalReloadKind::AppendedTail(tail) => {
                if tail.is_empty() {
                    return Ok(false);
                }
                {
                    let tab = self
                        .registry
                        .document_mut(doc_id)
                        .ok_or_else(|| "document state is unavailable".to_owned())?;
                    // Adopt the new on-disk baseline before applying the reload transaction.
                    if let Some(path) = path.as_deref() {
                        tab.buffer_mut()
                            .adopt_external_write_baseline(path)
                            .map_err(|e| format!("external baseline adopt failed: {e}"))?;
                    }
                    let eof = ByteOffset(tab.buffer().len());
                    let tx = EditTransaction::single(tab.buffer().revision(), eof, eof, tail);
                    let entry = self.undo_history.entry(doc_id).or_default();
                    entry.apply_external_transaction(tab.buffer_mut(), tx)?;
                    let _ = tab.buffer_mut().mark_saved_current();
                    if let Some(path) = path.as_deref() {
                        let _ = tab.buffer_mut().adopt_external_write_baseline(path);
                    }
                    entry.mark_saved();
                }
                self.finish_non_active_reload(doc_id)?;
                Ok(true)
            }
            ExternalReloadKind::FullReload(content, spec) => {
                {
                    let tab = self
                        .registry
                        .document_mut(doc_id)
                        .ok_or_else(|| "document state is unavailable".to_owned())?;
                    // Adopt the new on-disk baseline before applying the reload transaction.
                    if let Some(path) = path.as_deref() {
                        tab.buffer_mut()
                            .adopt_external_write_baseline(path)
                            .map_err(|e| format!("external baseline adopt failed: {e}"))?;
                    }
                    let end = ByteOffset(tab.buffer().len());
                    let tx = EditTransaction::single(
                        tab.buffer().revision(),
                        ByteOffset::ZERO,
                        end,
                        content,
                    );
                    let entry = self.undo_history.entry(doc_id).or_default();
                    entry.apply_external_transaction(tab.buffer_mut(), tx)?;
                    tab.buffer_mut().set_encoding(spec.encoding);
                    tab.buffer_mut().set_line_ending(spec.line_ending);
                    let _ = tab.buffer_mut().mark_saved_current();
                    if let Some(path) = path.as_deref() {
                        let _ = tab.buffer_mut().adopt_external_write_baseline(path);
                    }
                    entry.mark_saved();
                }
                self.finish_non_active_reload(doc_id)?;
                Ok(true)
            }
        }
    }

    /// Refreshes editor projection, LSP diagnostics, analysis, and view clamps for one doc.
    fn finish_non_active_reload(&mut self, doc_id: DocumentId) -> Result<(), String> {
        if let Some(tab) = self.registry.document(doc_id) {
            let buffer_id = tab.buffer().id().raw();
            self.editor.replace_document(tab)?;
            self.lsp.invalidate_document_diagnostics(buffer_id);
        }
        self.request_analysis(doc_id);
        self.clamp_doc_views_after_reload(doc_id);
        Ok(())
    }

    /// Clamps every view referencing `doc_id` back to valid UTF-8 boundaries.
    fn clamp_doc_views_after_reload(&mut self, doc_id: DocumentId) {
        let Some(doc) = self.registry.document(doc_id) else {
            return;
        };
        let buffer = doc.buffer();
        let doc_len = buffer.len();
        let views = self.registry.views_for_document(doc_id);
        for view_id in views {
            if let Some(state) = self.view_states.get_mut(&view_id) {
                state.offset = crate::workbench_app::util::floor_utf8_boundary(
                    buffer,
                    state.offset.min(doc_len),
                )
                .unwrap_or(0);
                state.selection_anchor = state.selection_anchor.map(|anchor| {
                    crate::workbench_app::util::floor_utf8_boundary(buffer, anchor.min(doc_len))
                        .unwrap_or(0)
                });
                state.preferred_col = None;
            }
        }
    }
}

/// Probes up to three leading bytes for BOM markers without reading the whole file.
fn path_has_bom(path: &Path) -> bool {
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut prefix = [0_u8; 3];
    let Ok(read) = file.read(&mut prefix) else {
        return false;
    };
    matches!(
        &prefix[..read],
        [0xef, 0xbb, 0xbf] | [0xff, 0xfe, ..] | [0xfe, 0xff, ..]
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use kode_buffer::ByteOffset;
    use kode_buffer::save_reload::ExternalReloadKind;

    use crate::workbench_app::controller::KodeWorkbench;

    static NEXT_SYNC_IO_DIR: AtomicU64 = AtomicU64::new(1);

    fn temp_ws(tag: &str) -> PathBuf {
        let seq = NEXT_SYNC_IO_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w20-sync-io-{tag}-{}-{}",
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        dir
    }

    #[test]
    fn checkout_reload_marks_deleted_files_missing_without_error_and_clears_on_reappear() {
        let dir = temp_ws("missing-roundtrip");
        let active_path = dir.join("active.rs");
        let bg_path = dir.join("bg.rs");
        fs::write(&active_path, "fn active() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
        fs::write(&bg_path, "fn bg() {}\n").unwrap_or_else(|e| panic!("write: {e}"));

        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        let doc_bg = wb
            .open_file("bg.rs")
            .unwrap_or_else(|e| panic!("open bg: {e}"))
            .document_id();
        let doc_active = wb
            .open_file("active.rs")
            .unwrap_or_else(|e| panic!("open active: {e}"))
            .document_id();

        fs::remove_file(&active_path).unwrap_or_else(|e| panic!("rm active: {e}"));
        fs::remove_file(&bg_path).unwrap_or_else(|e| panic!("rm bg: {e}"));

        // First checkout reload marks both documents missing with zero raw error strings.
        assert_eq!(wb.reload_open_buffers_after_checkout(), Ok(2));
        assert!(wb.is_document_missing_on_disk(doc_active));
        assert!(wb.is_document_missing_on_disk(doc_bg));
        assert!(wb.oldest_service_error().is_none());
        // Repeated reload is idempotent.
        assert_eq!(wb.reload_open_buffers_after_checkout(), Ok(0));

        // Reappearing unchanged clears missing_on_disk via the Unchanged branch.
        fs::write(&active_path, "fn active() {}\n").unwrap_or_else(|e| panic!("restore: {e}"));
        // Reappearing with new content clears missing_on_disk via FullReload.
        fs::write(&bg_path, "fn bg() { let v = 2; }\n")
            .unwrap_or_else(|e| panic!("restore bg: {e}"));
        assert_eq!(wb.reload_open_buffers_after_checkout(), Ok(2));
        assert!(!wb.is_document_missing_on_disk(doc_active));
        assert!(!wb.is_document_missing_on_disk(doc_bg));
        let bg_text = wb
            .registry
            .document(doc_bg)
            .and_then(|d| d.buffer().read_text().ok())
            .unwrap_or_default();
        assert_eq!(bg_text, "fn bg() { let v = 2; }\n");

        // Direct helper transitions MissingOnDisk cleanly instead of returning a raw Err.
        assert_eq!(
            wb.apply_external_reload_to_doc(doc_bg, &ExternalReloadKind::MissingOnDisk),
            Ok(true)
        );
        assert!(wb.is_document_missing_on_disk(doc_bg));
        assert_eq!(
            wb.apply_external_reload_to_doc(doc_bg, &ExternalReloadKind::MissingOnDisk),
            Ok(false)
        );
        assert!(wb.oldest_service_error().is_none());

        drop(wb);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn checkout_reload_clears_missing_flag_on_conflict_dirty_reappear() {
        let dir = temp_ws("conflict-dirty");
        let path = dir.join("note.txt");
        fs::write(&path, "base\n").unwrap_or_else(|e| panic!("write: {e}"));

        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        let doc = wb
            .open_file("note.txt")
            .unwrap_or_else(|e| panic!("open: {e}"))
            .document_id();
        wb.edit_active(ByteOffset::ZERO, ByteOffset::ZERO, "local ")
            .unwrap_or_else(|e| panic!("edit: {e}"));

        fs::remove_file(&path).unwrap_or_else(|e| panic!("rm: {e}"));
        assert_eq!(wb.reload_open_buffers_after_checkout(), Ok(1));
        assert!(wb.is_document_missing_on_disk(doc));

        // File reappears on target branch with divergent bytes -> ConflictDirty clears missing.
        fs::write(&path, "branch-version\n").unwrap_or_else(|e| panic!("recreate: {e}"));
        assert_eq!(wb.reload_open_buffers_after_checkout(), Ok(1));
        assert!(!wb.is_document_missing_on_disk(doc));
        assert!(wb.active_buffer_text().unwrap_or_default().starts_with("local "));
        assert!(wb.oldest_service_error().is_none());

        drop(wb);
        let _ = fs::remove_dir_all(&dir);
    }
}
