// @author kongweiguang

//! Protected, deduplicated Trash and permanent deletion state machines.

use std::path::{Path, PathBuf};

use kpui::TrashOutcome;

use super::super::identity::{FileIdentity, FileKind, TargetIdentitySnapshot};
use super::digest::{
    ContentVerification, EntryVerification, verify_directory_after_children, verify_entry,
};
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
    for (path, _) in &prepared {
        super::protection::ensure_tree(lifecycle, path)?;
    }
    let mut outcomes = Vec::with_capacity(prepared.len());
    for (path, expected) in prepared {
        lifecycle.verify_present(&expected)?;
        super::protection::ensure_tree(lifecycle, &path)?;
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
    remove_file_native(path)
}

/// Performs only the native file removal after all required checks complete.
fn remove_file_native(path: &Path) -> Result<(), FileOpError> {
    std::fs::remove_file(path).map_err(|error| FileOpError::io(FileOperation::Delete, path, error))
}

/// Removes only a link; Windows directory links require `RemoveDirectory` semantics.
fn remove_link(lifecycle: &FileOpLifecycle, path: &Path) -> Result<(), FileOpError> {
    lifecycle
        .interceptor
        .before_remove(path, FileKind::Symlink)
        .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?;
    remove_link_native(path)
}

/// Performs native link removal without traversing its referent.
fn remove_link_native(path: &Path) -> Result<(), FileOpError> {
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
    remove_file_native(path)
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
        super::protection::ensure_entry(lifecycle, &child)?;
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
    super::protection::ensure_entry(lifecycle, path)?;
    lifecycle
        .interceptor
        .before_remove(path, FileKind::Directory)
        .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?;
    std::fs::remove_dir(path).map_err(|error| FileOpError::io(FileOperation::Delete, path, error))
}

/// Removes a source tree only while every leaf still matches its staged manifest.
pub(super) fn remove_verified_tree(
    lifecycle: &FileOpLifecycle,
    root: &Path,
    expected: &ContentVerification,
) -> Result<(), FileOpError> {
    super::protection::ensure_tree(lifecycle, root)?;
    let root_entry = expected
        .root_entry()
        .ok_or_else(|| FileOpError::IdentityChanged(root.to_path_buf()))?;
    remove_verified_node(lifecycle, root, root_entry, expected, 0)
}

/// Recurses only through manifest entries and re-verifies each leaf before removal.
fn remove_verified_node(
    lifecycle: &FileOpLifecycle,
    root: &Path,
    expected: &EntryVerification,
    manifest: &ContentVerification,
    depth: usize,
) -> Result<(), FileOpError> {
    if depth > 128 {
        return Err(FileOpError::DepthLimitExceeded(root.to_path_buf()));
    }
    let path = if expected.relative().as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        root.join(expected.relative())
    };
    super::protection::ensure_entry(lifecycle, &path)?;
    ensure_source_entry(expected, &path)?;
    match expected.kind() {
        FileKind::File => remove_verified_file(lifecycle, &path, expected),
        FileKind::Symlink => remove_verified_link(lifecycle, &path, expected),
        FileKind::Directory => {
            remove_verified_directory(lifecycle, root, &path, expected, manifest, depth)
        }
        FileKind::Other => Err(FileOpError::Unsupported(format!(
            "unsupported native entry kind at {}",
            path.display()
        ))),
    }
}

/// Re-verifies file identity and content on both sides of the interception boundary.
fn remove_verified_file(
    lifecycle: &FileOpLifecycle,
    path: &Path,
    expected: &EntryVerification,
) -> Result<(), FileOpError> {
    lifecycle
        .interceptor
        .before_remove(path, FileKind::File)
        .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?;
    ensure_source_entry(expected, path)?;
    remove_file_native(path)
}

/// Re-verifies link identity and target on both sides of interception.
fn remove_verified_link(
    lifecycle: &FileOpLifecycle,
    path: &Path,
    expected: &EntryVerification,
) -> Result<(), FileOpError> {
    lifecycle
        .interceptor
        .before_remove(path, FileKind::Symlink)
        .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?;
    ensure_source_entry(expected, path)?;
    remove_link_native(path)
}

/// Deletes only manifested children, then re-verifies an empty directory before removal.
fn remove_verified_directory(
    lifecycle: &FileOpLifecycle,
    root: &Path,
    path: &Path,
    expected: &EntryVerification,
    manifest: &ContentVerification,
    depth: usize,
) -> Result<(), FileOpError> {
    let children = manifest.direct_children(expected.relative());
    ensure_child_names(path, &children)?;
    for child in children {
        remove_verified_node(lifecycle, root, child, manifest, depth + 1)?;
    }
    ensure_directory_boundary(lifecycle, path, expected)?;
    std::fs::remove_dir(path).map_err(|error| FileOpError::io(FileOperation::Delete, path, error))
}

/// Rechecks stable ownership and exact metadata across the final directory boundary.
fn ensure_directory_boundary(
    lifecycle: &FileOpLifecycle,
    path: &Path,
    expected: &EntryVerification,
) -> Result<(), FileOpError> {
    ensure_directory_owner(expected, path)?;
    ensure_empty_directory(path)?;
    let before = FileIdentity::capture(path)
        .map_err(|error| FileOpError::io(FileOperation::Identity, path, error))?;
    lifecycle
        .interceptor
        .before_remove(path, FileKind::Directory)
        .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?;
    let after = FileIdentity::capture(path)
        .map_err(|error| FileOpError::io(FileOperation::Identity, path, error))?;
    if before != after {
        return Err(FileOpError::IdentityChanged(path.to_path_buf()));
    }
    ensure_empty_directory(path)?;
    super::protection::ensure_entry(lifecycle, path)
}

/// Converts any missing or changed leaf into the typed source-mismatch signal.
fn ensure_source_entry(expected: &EntryVerification, path: &Path) -> Result<(), FileOpError> {
    if verify_entry(expected, path)? {
        Ok(())
    } else {
        Err(FileOpError::IdentityChanged(path.to_path_buf()))
    }
}

/// Converts directory ownership loss into the typed source-mismatch signal.
fn ensure_directory_owner(expected: &EntryVerification, path: &Path) -> Result<(), FileOpError> {
    if verify_directory_after_children(expected, path)? {
        Ok(())
    } else {
        Err(FileOpError::IdentityChanged(path.to_path_buf()))
    }
}

/// Rejects missing and unexpected direct children before any child is removed.
fn ensure_child_names(path: &Path, expected: &[&EntryVerification]) -> Result<(), FileOpError> {
    let mut actual = std::fs::read_dir(path)
        .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?
        .into_iter()
        .map(|entry| entry.file_name())
        .collect::<Vec<_>>();
    let mut expected = expected
        .iter()
        .map(|entry| {
            entry
                .relative()
                .file_name()
                .unwrap_or_else(|| entry.relative().as_os_str())
                .to_os_string()
        })
        .collect::<Vec<_>>();
    actual.sort();
    expected.sort();
    if actual == expected {
        Ok(())
    } else {
        Err(FileOpError::IdentityChanged(path.to_path_buf()))
    }
}

/// Refuses to remove a directory if another process added any occupant.
fn ensure_empty_directory(path: &Path) -> Result<(), FileOpError> {
    let mut entries = std::fs::read_dir(path)
        .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?;
    let occupant = entries
        .next()
        .transpose()
        .map_err(|error| FileOpError::io(FileOperation::Delete, path, error))?;
    if occupant.is_none() {
        Ok(())
    } else {
        Err(FileOpError::IdentityChanged(path.to_path_buf()))
    }
}
