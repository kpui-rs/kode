// @author kongweiguang

//! Tree-wide protection preflight for recursive destructive operations.

use std::path::{Component, Path, PathBuf};

use super::super::identity::{FileIdentity, FileKind};
use super::types::{FileOpError, FileOperation};
use super::{FileOpLifecycle, path_starts_with};

/// Resolves existing ancestors and lexically collapses the nonexistent suffix.
///
/// Canonicalizing the longest existing ancestor preserves symlink semantics for that
/// ancestor, while appending normalized suffix components ensures no uncollapsed `..`
/// remains. Callers repeat resolution at execution because filesystem entries can change.
pub(super) fn resolve_equivalent_path(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    if let Ok(resolved) = std::fs::canonicalize(&absolute) {
        return resolved;
    }
    let components = absolute.components().collect::<Vec<_>>();
    for len in (0..components.len()).rev() {
        let ancestor = components_path(&components[..len]);
        if let Ok(mut resolved) = std::fs::canonicalize(&ancestor) {
            for component in &components[len..] {
                append_normalized(&mut resolved, component);
            }
            return resolved;
        }
    }
    let mut normalized = PathBuf::new();
    for component in &components {
        append_normalized(&mut normalized, component);
    }
    normalized
}

/// Applies canonical protected-path checks to a mutation target that may not exist yet.
pub(super) fn ensure_mutable(lifecycle: &FileOpLifecycle, path: &Path) -> Result<(), FileOpError> {
    ensure_entry_paths(lifecycle, path)
}

/// Rejects a target that contains or resides within any protected filesystem subtree.
pub(super) fn ensure_tree(lifecycle: &FileOpLifecycle, path: &Path) -> Result<(), FileOpError> {
    let identity = capture_entry(lifecycle, path)?;
    if identity.kind() == FileKind::Directory {
        ensure_children(lifecycle, path, 0)?;
    }
    Ok(())
}

/// Checks one entry without following its final symbolic link during identity capture.
pub(super) fn ensure_entry(lifecycle: &FileOpLifecycle, path: &Path) -> Result<(), FileOpError> {
    capture_entry(lifecycle, path).map(|_| ())
}

/// Checks canonical and physical protection, then returns the captured native identity.
pub(super) fn capture_entry(
    lifecycle: &FileOpLifecycle,
    path: &Path,
) -> Result<FileIdentity, FileOpError> {
    ensure_entry_paths(lifecycle, path)?;
    let identity = FileIdentity::capture(path)
        .map_err(|error| FileOpError::io(FileOperation::Identity, path, error))?;
    ensure_physical_overlap(lifecycle, path, &identity)?;
    Ok(identity)
}

/// Compares canonical paths for root, Git metadata, and active recovery overlap.
fn ensure_entry_paths(lifecycle: &FileOpLifecycle, path: &Path) -> Result<(), FileOpError> {
    let resolved_path = resolve_equivalent_path(path);
    let resolved_root = resolve_equivalent_path(&lifecycle.root);
    let root_is_within_target = path_starts_with(&resolved_root, &resolved_path);
    let git_component =
        has_git_relative(path, &lifecycle.root) || has_git_relative(&resolved_path, &resolved_root);
    if root_is_within_target || git_component || recovery_overlap(lifecycle, &resolved_path) {
        Err(FileOpError::ProtectedPath(path.to_path_buf()))
    } else {
        Ok(())
    }
}

/// Adds physical-ID equality where the host exposes it, complementing canonical ancestry.
fn ensure_physical_overlap(
    lifecycle: &FileOpLifecycle,
    path: &Path,
    identity: &FileIdentity,
) -> Result<(), FileOpError> {
    if identity.physical_id().is_none() {
        return Ok(());
    }
    let root = FileIdentity::capture(&lifecycle.root)
        .map_err(|error| FileOpError::io(FileOperation::Identity, &lifecycle.root, error))?;
    if identity.same_physical_file(&root) {
        return Err(FileOpError::ProtectedPath(path.to_path_buf()));
    }
    let Some(recovery) = lifecycle.recovery_dir.as_ref() else {
        return Ok(());
    };
    match FileIdentity::capture(recovery) {
        Ok(recovery) if identity.same_physical_file(&recovery) => {
            Err(FileOpError::ProtectedPath(path.to_path_buf()))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(FileOpError::io(FileOperation::Identity, recovery, error)),
    }
}

/// Detects either direction of recovery ancestry after equivalent-path resolution.
fn recovery_overlap(lifecycle: &FileOpLifecycle, resolved_path: &Path) -> bool {
    lifecycle.recovery_dir.as_ref().is_some_and(|recovery| {
        let resolved_recovery = resolve_equivalent_path(recovery);
        path_starts_with(resolved_path, &resolved_recovery)
            || path_starts_with(&resolved_recovery, resolved_path)
    })
}

/// Checks a root-relative path for every Git metadata component.
fn has_git_relative(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|relative| {
        relative.components().any(|component| {
            component
                .as_os_str()
                .as_encoded_bytes()
                .eq_ignore_ascii_case(b".git")
        })
    })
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
        let identity = capture_entry(lifecycle, &path)?;
        if identity.kind() == FileKind::Directory {
            ensure_children(lifecycle, &path, depth + 1)?;
        }
    }
    Ok(())
}

/// Builds a path prefix without discarding prefixes, roots, or parent components.
fn components_path(components: &[Component<'_>]) -> PathBuf {
    let mut path = PathBuf::new();
    for component in components {
        path.push(component.as_os_str());
    }
    path
}

/// Appends one suffix component while collapsing `.` and resolving `..` lexically.
fn append_normalized(path: &mut PathBuf, component: &Component<'_>) {
    match component {
        Component::CurDir => {}
        Component::ParentDir => {
            let _ = path.pop();
        }
        Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
            path.push(component.as_os_str());
        }
    }
}
