// @author kongweiguang

//! Protected, deduplicated Trash and permanent deletion state machines.

use std::path::{Path, PathBuf};

use kpui::TrashOutcome;

use super::super::identity::{FileIdentity, FileKind, TargetIdentitySnapshot};
use super::types::{
    DeleteMode, DeleteOutcome, DeleteTarget, DirtyDocumentDelete, FileOpError, FileOperation,
};
use super::{FileOpLifecycle, os_str_eq, path_starts_with};

/// Validates the dirty-document choice against the selected deletion mode.
pub fn validate_dirty_delete_decision(
    decision: DirtyDocumentDelete,
    mode: DeleteMode,
) -> Result<(), FileOpError> {
    match decision {
        DirtyDocumentDelete::Cancel => Err(FileOpError::OperationCancelled),
        DirtyDocumentDelete::SaveThenTrash if mode != DeleteMode::Trash => Err(
            FileOpError::Unsupported("SaveThenTrash requires DeleteMode::Trash".to_string()),
        ),
        _ => Ok(()),
    }
}

/// Deduplicates exact and ancestor/descendant selections before any deletion begins.
#[must_use]
pub fn deduplicate_delete_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut sorted = paths.to_vec();
    sorted.sort_by(|left, right| {
        left.components()
            .count()
            .cmp(&right.components().count())
            .then_with(|| left.cmp(right))
    });
    let mut retained: Vec<PathBuf> = Vec::new();
    for path in sorted {
        let covered = retained.iter().any(|parent| {
            os_str_eq(parent.as_os_str(), path.as_os_str()) || path_starts_with(&path, parent)
        });
        if !covered {
            retained.push(path);
        }
    }
    retained
}

/// Prevalidates every target, then re-verifies identity immediately before each deletion.
pub(super) fn delete(
    lifecycle: &FileOpLifecycle,
    targets: &[DeleteTarget],
    mode: DeleteMode,
) -> Result<Vec<DeleteOutcome>, FileOpError> {
    if matches!(
        mode,
        DeleteMode::Permanent(confirmation) if !confirmation.is_confirmed()
    ) {
        return Err(FileOpError::ConfirmationRequired);
    }
    let prepared = prepare_targets(lifecycle, targets)?;
    let mut outcomes = Vec::with_capacity(prepared.len());
    for (path, expected) in prepared {
        lifecycle.verify_present(&expected)?;
        let outcome = match mode {
            DeleteMode::Trash => trash(lifecycle, &path)?,
            DeleteMode::Permanent(_) => permanent(lifecycle, &path, &expected)?,
        };
        outcomes.push(outcome);
    }
    Ok(outcomes)
}

/// Resolves and deduplicates all targets before the first destructive side effect.
fn prepare_targets(
    lifecycle: &FileOpLifecycle,
    targets: &[DeleteTarget],
) -> Result<Vec<(PathBuf, TargetIdentitySnapshot)>, FileOpError> {
    let mut prepared = Vec::with_capacity(targets.len());
    for target in targets {
        let path = lifecycle.resolve_mutable(target.relative_path(), true)?;
        if !os_str_eq(path.as_os_str(), target.expected().path().as_os_str()) {
            return Err(FileOpError::IdentityChanged(path));
        }
        prepared.push((path, target.expected().clone()));
    }
    let paths: Vec<_> = prepared.iter().map(|(path, _)| path.clone()).collect();
    let retained = deduplicate_delete_paths(&paths);
    let mut remaining = prepared;
    let mut deduplicated = Vec::with_capacity(retained.len());
    for path in retained {
        if let Some(index) = remaining
            .iter()
            .position(|(candidate, _)| candidate == &path)
        {
            deduplicated.push(remaining.remove(index));
        }
    }
    Ok(deduplicated)
}

/// Uses only the native Trash result and never substitutes permanent deletion.
fn trash(lifecycle: &FileOpLifecycle, path: &Path) -> Result<DeleteOutcome, FileOpError> {
    let outcome = lifecycle
        .interceptor
        .trash(path)
        .unwrap_or_else(|| crate::services::os::trash_path(path));
    if outcome != TrashOutcome::Trashed {
        return Err(FileOpError::TrashFailed {
            path: path.to_path_buf(),
            outcome,
        });
    }
    Ok(DeleteOutcome::new(path.to_path_buf(), false))
}

/// Permanently removes one verified entry without following a final symbolic link.
fn permanent(
    lifecycle: &FileOpLifecycle,
    path: &Path,
    expected: &TargetIdentitySnapshot,
) -> Result<DeleteOutcome, FileOpError> {
    let identity = expected
        .identity()
        .ok_or_else(|| FileOpError::IdentityChanged(path.to_path_buf()))?;
    match identity.kind() {
        FileKind::File => remove_file(lifecycle, path, identity.kind())?,
        FileKind::Symlink => remove_link(lifecycle, path)?,
        FileKind::Directory => remove_directory(lifecycle, path, 0)?,
        FileKind::Other => {
            return Err(FileOpError::Unsupported(format!(
                "unsupported native entry kind at {}",
                path.display()
            )));
        }
    }
    Ok(DeleteOutcome::new(path.to_path_buf(), true))
}

/// Removes one file or non-directory link after interception.
fn remove_file(
    lifecycle: &FileOpLifecycle,
    path: &Path,
    kind: FileKind,
) -> Result<(), FileOpError> {
    lifecycle
        .interceptor
        .before_remove(path, kind)
        .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?;
    std::fs::remove_file(path).map_err(|error| FileOpError::io(FileOperation::Delete, path, error))
}

/// Removes only a link; Windows directory links require `RemoveDirectory` semantics.
fn remove_link(lifecycle: &FileOpLifecycle, path: &Path) -> Result<(), FileOpError> {
    lifecycle
        .interceptor
        .before_remove(path, FileKind::Symlink)
        .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        let metadata = std::fs::symlink_metadata(path)
            .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?;
        if metadata.file_type().is_symlink_dir() {
            return std::fs::remove_dir(path)
                .map_err(|error| FileOpError::io(FileOperation::Delete, path, error));
        }
    }
    std::fs::remove_file(path).map_err(|error| FileOpError::io(FileOperation::Delete, path, error))
}

/// Recursively removes real directories while deleting links rather than traversing them.
fn remove_directory(
    lifecycle: &FileOpLifecycle,
    path: &Path,
    depth: usize,
) -> Result<(), FileOpError> {
    if depth > 128 {
        return Err(FileOpError::DepthLimitExceeded(path.to_path_buf()));
    }
    let entries = std::fs::read_dir(path)
        .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?;
    for entry in entries {
        let entry = entry.map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?;
        let child = entry.path();
        let identity = FileIdentity::capture(&child)
            .map_err(|error| FileOpError::io(FileOperation::Identity, &child, error))?;
        match identity.kind() {
            FileKind::Directory => remove_directory(lifecycle, &child, depth + 1)?,
            FileKind::Symlink => remove_link(lifecycle, &child)?,
            FileKind::File => remove_file(lifecycle, &child, identity.kind())?,
            FileKind::Other => {
                return Err(FileOpError::Unsupported(format!(
                    "unsupported native entry kind at {}",
                    child.display()
                )));
            }
        }
    }
    lifecycle
        .interceptor
        .before_remove(path, FileKind::Directory)
        .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?;
    std::fs::remove_dir(path).map_err(|error| FileOpError::io(FileOperation::Delete, path, error))
}

/// Shares the safe recursive remover with verified cross-volume source cleanup.
pub(super) fn remove_permanent_tree(
    lifecycle: &FileOpLifecycle,
    path: &Path,
    identity: &FileIdentity,
) -> Result<(), FileOpError> {
    match identity.kind() {
        FileKind::Directory => remove_directory(lifecycle, path, 0),
        FileKind::Symlink => remove_link(lifecycle, path),
        FileKind::File => remove_file(lifecycle, path, identity.kind()),
        FileKind::Other => Err(FileOpError::Unsupported(format!(
            "unsupported native entry kind at {}",
            path.display()
        ))),
    }
}
