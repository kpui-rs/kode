// @author kongweiguang
#![deny(unsafe_code)]

//! Sibling duplicate destination naming and batch multi-select Recycle Bin trash execution.

use std::path::Path;

#[cfg(test)]
use kpui::TrashOutcome;

use super::super::KodeWorkbench;
use super::ExplorerOpError;

/// Outcome of draining and trashing one or more queued Explorer items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExplorerBatchTrashOutcome {
    /// Every queued item moved cleanly to the OS Recycle Bin.
    Trashed(Vec<String>),
    /// One item hit `TrashOutcome::Unavailable`; remaining queued items are reported, not trapped.
    Unavailable {
        trashed: Vec<String>,
        path: String,
        is_dir: bool,
        remaining: usize,
    },
    /// A non-escalating trash or workspace error stopped the batch.
    Failed { trashed: Vec<String>, error: String },
}

/// Computes a non-colliding sibling duplicate path (`foo_copy.rs`, `foo_copy2.rs`, `dir_copy`).
///
/// Uses `symlink_metadata` so broken symlinks are never overwritten, and preserves dotfiles
/// (`.gitignore_copy`) and directory names containing dots (`v1.0_copy`) intact.
pub(super) fn next_duplicate_destination(
    root: &Path,
    relative_path: &str,
) -> Result<String, ExplorerOpError> {
    let normalized = relative_path.trim().replace('\\', "/");
    let trimmed = normalized.trim_matches('/');
    if trimmed.is_empty() {
        return Err(ExplorerOpError::RootProtected);
    }
    let (parent, leaf) = trimmed
        .rsplit_once('/')
        .map_or(("", trimmed), |(dir, name)| (dir, name));
    let is_dir = std::fs::symlink_metadata(root.join(trimmed))
        .map(|meta| meta.file_type().is_dir())
        .unwrap_or(false);
    let (stem, ext) = if is_dir {
        (leaf, "")
    } else {
        split_duplicate_stem_ext(leaf)
    };
    let join = |candidate_leaf: String| {
        if parent.is_empty() {
            candidate_leaf
        } else {
            format!("{parent}/{candidate_leaf}")
        }
    };
    let first = join(format!("{stem}_copy{ext}"));
    if std::fs::symlink_metadata(root.join(&first)).is_err() {
        return Ok(first);
    }
    let mut counter: u32 = 2;
    loop {
        let candidate = join(format!("{stem}_copy{counter}{ext}"));
        if std::fs::symlink_metadata(root.join(&candidate)).is_err() {
            return Ok(candidate);
        }
        counter = counter.saturating_add(1);
    }
}

/// Splits `file_name` into `(stem, ext)` at the last dot while keeping leading dotfiles intact.
fn split_duplicate_stem_ext(file_name: &str) -> (&str, &str) {
    match file_name.rfind('.') {
        Some(dot) if dot > 0 => (&file_name[..dot], &file_name[dot..]),
        _ => (file_name, ""),
    }
}

impl KodeWorkbench {
    /// Drains `pending_trash_batch` (or falls back to the single pending trash target) and moves
    /// every queued item to the OS Recycle Bin cleanly.
    pub(crate) fn attempt_explorer_trash_batch(
        &mut self,
        expected_gen: u64,
    ) -> ExplorerBatchTrashOutcome {
        let batch = self.explorer_ops_mut().take_pending_trash_batch();
        if batch.is_empty() {
            return match self.attempt_explorer_trash(expected_gen) {
                Ok(Ok(path)) => ExplorerBatchTrashOutcome::Trashed(vec![path]),
                Ok(Err((path, is_dir))) => ExplorerBatchTrashOutcome::Unavailable {
                    trashed: Vec::new(),
                    path,
                    is_dir,
                    remaining: 0,
                },
                Err(error) => ExplorerBatchTrashOutcome::Failed {
                    trashed: Vec::new(),
                    error,
                },
            };
        }
        let mut trashed = Vec::with_capacity(batch.len());
        let total = batch.len();
        for (idx, path) in batch.into_iter().enumerate() {
            let is_dir = Path::new(&self.workspace_root_str()).join(&path).is_dir();
            if let Err(err) = self
                .explorer_ops_mut()
                .state_mut()
                .request_trash(&path, is_dir, expected_gen)
            {
                return ExplorerBatchTrashOutcome::Failed {
                    trashed,
                    error: err.to_string(),
                };
            }
            match self.attempt_explorer_trash(expected_gen) {
                Ok(Ok(done)) => trashed.push(done),
                Ok(Err((failed_path, failed_dir))) => {
                    return ExplorerBatchTrashOutcome::Unavailable {
                        trashed,
                        path: failed_path,
                        is_dir: failed_dir,
                        remaining: total.saturating_sub(idx + 1),
                    };
                }
                Err(error) => return ExplorerBatchTrashOutcome::Failed { trashed, error },
            }
        }
        ExplorerBatchTrashOutcome::Trashed(trashed)
    }

    /// Injectable variant of [`Self::attempt_explorer_trash_batch`] for deterministic unit tests.
    #[cfg(test)]
    pub(crate) fn attempt_explorer_trash_batch_with<F>(
        &mut self,
        expected_gen: u64,
        mut trash_fn: F,
    ) -> ExplorerBatchTrashOutcome
    where
        F: FnMut(&Path) -> TrashOutcome,
    {
        let batch = self.explorer_ops_mut().take_pending_trash_batch();
        if batch.is_empty() {
            return match self
                .explorer_ops_mut()
                .state_mut()
                .confirm_trash_with(expected_gen, |p| trash_fn(p))
            {
                Ok(path) => {
                    self.reconcile_deleted_path(&path, self.root.join(&path).is_dir());
                    self.invalidate_quick_open_index();
                    let _ = self.refresh_workspace();
                    ExplorerBatchTrashOutcome::Trashed(vec![path])
                }
                Err(ExplorerOpError::TrashFailed {
                    path,
                    outcome: TrashOutcome::Unavailable,
                }) => {
                    let is_dir = self.root.join(&path).is_dir();
                    ExplorerBatchTrashOutcome::Unavailable {
                        trashed: Vec::new(),
                        path,
                        is_dir,
                        remaining: 0,
                    }
                }
                Err(err) => ExplorerBatchTrashOutcome::Failed {
                    trashed: Vec::new(),
                    error: err.to_string(),
                },
            };
        }
        let mut trashed = Vec::with_capacity(batch.len());
        let total = batch.len();
        for (idx, path) in batch.into_iter().enumerate() {
            let is_dir = Path::new(&self.workspace_root_str()).join(&path).is_dir();
            if let Err(err) = self
                .explorer_ops_mut()
                .state_mut()
                .request_trash(&path, is_dir, expected_gen)
            {
                return ExplorerBatchTrashOutcome::Failed {
                    trashed,
                    error: err.to_string(),
                };
            }
            match self
                .explorer_ops_mut()
                .state_mut()
                .confirm_trash_with(expected_gen, |p| trash_fn(p))
            {
                Ok(done) => {
                    self.reconcile_deleted_path(&done, is_dir);
                    self.invalidate_quick_open_index();
                    let _ = self.refresh_workspace();
                    trashed.push(done);
                }
                Err(ExplorerOpError::TrashFailed {
                    path: failed_path,
                    outcome: TrashOutcome::Unavailable,
                }) => {
                    let failed_dir = is_dir || self.root.join(&failed_path).is_dir();
                    return ExplorerBatchTrashOutcome::Unavailable {
                        trashed,
                        path: failed_path,
                        is_dir: failed_dir,
                        remaining: total.saturating_sub(idx + 1),
                    };
                }
                Err(err) => {
                    return ExplorerBatchTrashOutcome::Failed {
                        trashed,
                        error: err.to_string(),
                    };
                }
            }
        }
        ExplorerBatchTrashOutcome::Trashed(trashed)
    }
}
