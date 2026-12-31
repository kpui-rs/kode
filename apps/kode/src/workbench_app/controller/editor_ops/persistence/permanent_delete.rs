// @author kongweiguang
#![deny(unsafe_code)]

//! E0-009: safe second-stage permanent delete after `TrashOutcome::Unavailable`.
//!
//! Deletion always attempts the OS Recycle Bin first. Only `TrashOutcome::Unavailable` (for
//! example `NukeOnDelete=1`, network shares, or removable drives) may escalate to an explicit
//! second-stage confirmation modal whose default focus is Cancel.

use std::fs;
use std::path::{Component, Path, PathBuf};

use kode_core::services::DocumentId;
use kpui::TrashOutcome;

use super::super::super::KodeWorkbench;
use super::super::super::explorer_ops::ExplorerOpError;

/// Result of attempting an OS Recycle Bin move prior to any permanent-delete escalation.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TrashAttemptOutcome {
    /// Entry moved cleanly to the OS Recycle Bin.
    Trashed(String),
    /// Volume does not support Recycle Bin; UI must show a 2nd-stage confirmation with Cancel default.
    UnavailableNeedsPermanentConfirm { path: String, is_dir: bool },
    /// Trash failed for another reason (permission denied, cancelled, uncertain); never escalate.
    Failed(String),
}

impl KodeWorkbench {
    /// Attempts to move the pending Explorer target to the OS Recycle Bin.
    ///
    /// Returns `Ok(Ok(trashed_path))` on success, `Ok(Err((path, is_dir)))` strictly when
    /// `TrashOutcome::Unavailable` requires second-stage permanent-delete confirmation, and
    /// `Err(message)` for all other errors without escalating.
    pub(crate) fn attempt_explorer_trash(
        &mut self,
        expected_gen: u64,
    ) -> Result<Result<String, (String, bool)>, String> {
        let is_dir = self
            .explorer_ops_mut()
            .state_mut()
            .trash_confirmation()
            .is_some_and(|c| c.is_dir);
        let result = self.explorer_ops_mut().confirm_trash(expected_gen);
        self.classify_trash_result(result, is_dir)
    }

    /// Injectable variant of [`Self::attempt_explorer_trash`] used by regression tests.
    #[cfg(test)]
    pub(crate) fn attempt_explorer_trash_with<F>(
        &mut self,
        expected_gen: u64,
        trash_fn: F,
    ) -> TrashAttemptOutcome
    where
        F: FnOnce(&Path) -> TrashOutcome,
    {
        let is_dir = self
            .explorer_ops_mut()
            .state_mut()
            .trash_confirmation()
            .is_some_and(|c| c.is_dir);
        let result = self
            .explorer_ops_mut()
            .state_mut()
            .confirm_trash_with(expected_gen, trash_fn);
        match self.classify_trash_result(result, is_dir) {
            Ok(Ok(path)) => TrashAttemptOutcome::Trashed(path),
            Ok(Err((path, dir))) => {
                TrashAttemptOutcome::UnavailableNeedsPermanentConfirm { path, is_dir: dir }
            }
            Err(err) => TrashAttemptOutcome::Failed(err),
        }
    }

    /// Classifies a trash move result so only `TrashOutcome::Unavailable` can escalate.
    fn classify_trash_result(
        &mut self,
        result: Result<String, ExplorerOpError>,
        is_dir: bool,
    ) -> Result<Result<String, (String, bool)>, String> {
        match result {
            Ok(path) => {
                self.reconcile_deleted_path(&path, is_dir);
                self.invalidate_quick_open_index();
                let _ = self.refresh_workspace();
                Ok(Ok(path))
            }
            Err(ExplorerOpError::TrashFailed {
                path,
                outcome: TrashOutcome::Unavailable,
            }) => {
                let target_is_dir = is_dir || self.root.join(&path).is_dir();
                Ok(Err((path, target_is_dir)))
            }
            Err(err) => Err(err.to_string()),
        }
    }

    /// Executes an explicitly confirmed permanent delete inside the active workspace root.
    ///
    /// Enforces generation fencing, rejects traversal or deleting the workspace root itself,
    /// closes clean open views for the deleted target, and keeps dirty buffers alive in memory.
    pub(crate) fn confirm_permanent_delete(
        &mut self,
        relative_path: &str,
        is_dir: bool,
        expected_gen: u64,
    ) -> Result<String, String> {
        if expected_gen != self.workspace_gen() {
            return Err("workspace changed before permanent delete completed".to_string());
        }
        let target = validate_contained_target(&self.root, relative_path)?;
        let actually_dir = target.is_dir() || is_dir;
        if actually_dir && target.is_dir() {
            fs::remove_dir_all(&target)
                .map_err(|e| format!("permanent directory delete failed: {e}"))?;
        } else if target.exists() {
            fs::remove_file(&target).map_err(|e| format!("permanent file delete failed: {e}"))?;
        } else {
            return Err(format!("delete target does not exist: {relative_path}"));
        }
        self.explorer_ops_mut().state_mut().cancel_trash();
        self.reconcile_deleted_path(relative_path, actually_dir);
        self.invalidate_quick_open_index();
        self.refresh_workspace()?;
        Ok(relative_path.to_owned())
    }

    /// Closes clean views backed by the deleted path and clears stale stamps/conflicts.
    pub(in crate::workbench_app::controller) fn reconcile_deleted_path(
        &mut self,
        relative_path: &str,
        is_dir: bool,
    ) {
        let normalized = relative_path.replace('\\', "/");
        let affected_docs: Vec<(DocumentId, bool)> = self
            .registry
            .documents()
            .filter(|doc| path_matches_deleted(doc.display_path(), &normalized, is_dir))
            .map(|doc| (doc.document_id(), doc.buffer().is_dirty()))
            .collect();
        for (doc_id, dirty) in affected_docs {
            self.w8.disk_stamps.remove(&doc_id);
            self.w8.missing_on_disk.remove(&doc_id);
            self.w8.external_conflicts.remove(&doc_id);
            if !dirty {
                let views = self.registry.views_for_document(doc_id);
                for view_id in views {
                    let _ = self.close_view(view_id);
                }
            }
        }
        self.explorer.remove_deleted_selection(&normalized, is_dir);
        self.git_refresh_dirty = true;
        self.sync_split_layout();
    }
}

/// Validates that `relative_path` is strictly nested inside `root` with no traversal escapes.
fn validate_contained_target(root: &Path, relative_path: &str) -> Result<PathBuf, String> {
    let trimmed = relative_path.trim().replace('\\', "/");
    if trimmed.is_empty() || trimmed == "." || trimmed == "/" {
        return Err("refusing to permanently delete the workspace root".to_string());
    }
    let rel = Path::new(&trimmed);
    for comp in rel.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(format!("invalid delete path: {relative_path}"));
        }
    }
    let canonical_root =
        fs::canonicalize(root).map_err(|e| format!("workspace root unavailable: {e}"))?;
    let joined = canonical_root.join(rel);
    if !joined.exists() {
        return Err(format!("delete target does not exist: {relative_path}"));
    }
    let canonical_target =
        fs::canonicalize(&joined).map_err(|e| format!("delete target unavailable: {e}"))?;
    if !canonical_target.starts_with(&canonical_root) || canonical_target == canonical_root {
        return Err(format!("delete target escapes workspace: {relative_path}"));
    }
    Ok(canonical_target)
}

/// Matches either the exact deleted file or any descendant under a deleted directory.
fn path_matches_deleted(display_path: &str, deleted: &str, is_dir: bool) -> bool {
    let norm = display_path.replace('\\', "/");
    if norm == deleted {
        return true;
    }
    if is_dir && let Some(rest) = norm.strip_prefix(deleted) {
        return rest.starts_with('/');
    }
    false
}
