// @author kongweiguang

//! Tree-wide protection preflight for recursive destructive operations.

use std::path::Path;

use super::super::identity::{FileIdentity, FileKind};
use super::types::{FileOpError, FileOperation};
use super::{FileOpLifecycle, path_starts_with};

/// Rejects a target that contains or resides within any protected filesystem subtree.
pub(super) fn ensure_tree(lifecycle: &FileOpLifecycle, path: &Path) -> Result<(), FileOpError> {
    ensure_entry(lifecycle, path)?;
    let identity = FileIdentity::capture(path)
        .map_err(|error| FileOpError::io(FileOperation::Identity, path, error))?;
    if identity.kind() == FileKind::Directory {
        ensure_children(lifecycle, path, 0)?;
    }
    Ok(())
}

/// Checks lexical protection without following a final symbolic link.
pub(super) fn ensure_entry(lifecycle: &FileOpLifecycle, path: &Path) -> Result<(), FileOpError> {
    let root_is_within_target = path_starts_with(&lifecycle.root, path);
    let git_component = path.strip_prefix(&lifecycle.root).is_ok_and(|relative| {
        relative.components().any(|component| {
            component
                .as_os_str()
                .as_encoded_bytes()
                .eq_ignore_ascii_case(b".git")
        })
    });
    let recovery_overlap = lifecycle.recovery_dir.as_ref().is_some_and(|recovery| {
        path_starts_with(path, recovery) || path_starts_with(recovery, path)
    });
    if root_is_within_target || git_component || recovery_overlap {
        Err(FileOpError::ProtectedPath(path.to_path_buf()))
    } else {
        Ok(())
    }
}

/// Finds protected descendants before the caller performs its first removal.
fn ensure_children(
    lifecycle: &FileOpLifecycle,
    directory: &Path,
    depth: usize,
) -> Result<(), FileOpError> {
    if depth > 128 {
        return Err(FileOpError::DepthLimitExceeded(directory.to_path_buf()));
    }
    let entries = std::fs::read_dir(directory)
        .map_err(|error| FileOpError::io(FileOperation::Delete, directory, error))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| FileOpError::io(FileOperation::Delete, directory, error))?;
        let path = entry.path();
        ensure_entry(lifecycle, &path)?;
        let identity = FileIdentity::capture(&path)
            .map_err(|error| FileOpError::io(FileOperation::Identity, &path, error))?;
        if identity.kind() == FileKind::Directory {
            ensure_children(lifecycle, &path, depth + 1)?;
        }
    }
    Ok(())
}
