// @author kongweiguang

//! Nested create with ownership-tracked empty-parent cleanup.

use std::io;
use std::path::{Path, PathBuf};

use super::super::identity::{FileIdentity, FileKind};
use super::FileOpLifecycle;
use super::path::validate_relative_path;
use super::types::{CreateKind, FileOpError, FileOperation, RecoveryState};

/// One parent directory created by this operation and its initial identity.
#[derive(Debug)]
struct CreatedDirectory {
    path: PathBuf,
    identity: FileIdentity,
}

/// Creates missing parents one at a time so cleanup never owns pre-existing directories.
pub(super) fn create(
    lifecycle: &FileOpLifecycle,
    relative: &Path,
    kind: CreateKind,
) -> Result<PathBuf, FileOpError> {
    let normalized = validate_relative_path(relative)?;
    let target = lifecycle.resolve_mutable(&normalized, false)?;
    let mut created = Vec::new();
    if let Err(error) = create_parents(lifecycle, &normalized, &mut created) {
        return Err(with_cleanup(lifecycle, error, &created));
    }
    if let Err(error) = create_leaf(lifecycle, &target, kind) {
        return Err(with_cleanup(lifecycle, error, &created));
    }
    Ok(target)
}

/// Creates each missing parent and records its identity for constrained rollback.
fn create_parents(
    lifecycle: &FileOpLifecycle,
    relative: &Path,
    created: &mut Vec<CreatedDirectory>,
) -> Result<(), FileOpError> {
    let Some(parent) = relative.parent() else {
        return Ok(());
    };
    let mut current = lifecycle.root.clone();
    for component in parent.components() {
        current.push(component.as_os_str());
        match std::fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
            Ok(_) => return Err(FileOpError::AlreadyExists(current)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                create_parent(lifecycle, &current, created)?;
            }
            Err(error) => {
                return Err(FileOpError::io(FileOperation::Create, &current, error));
            }
        }
    }
    Ok(())
}

/// Creates and captures exactly one new parent directory.
fn create_parent(
    lifecycle: &FileOpLifecycle,
    path: &Path,
    created: &mut Vec<CreatedDirectory>,
) -> Result<(), FileOpError> {
    lifecycle
        .interceptor
        .before_create(path, CreateKind::Directory)
        .map_err(|error| FileOpError::io(FileOperation::Create, path, error))?;
    std::fs::create_dir(path)
        .map_err(|error| FileOpError::io(FileOperation::Create, path, error))?;
    let identity = FileIdentity::capture(path)
        .map_err(|error| FileOpError::io(FileOperation::Identity, path, error))?;
    created.push(CreatedDirectory {
        path: path.to_path_buf(),
        identity,
    });
    Ok(())
}

/// Creates the requested leaf without replacing an existing filesystem entry.
fn create_leaf(
    lifecycle: &FileOpLifecycle,
    path: &Path,
    kind: CreateKind,
) -> Result<(), FileOpError> {
    lifecycle
        .interceptor
        .before_create(path, kind)
        .map_err(|error| FileOpError::io(FileOperation::Create, path, error))?;
    let result = match kind {
        CreateKind::File => std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map(|_| ()),
        CreateKind::Directory => std::fs::create_dir(path),
    };
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            Err(FileOpError::AlreadyExists(path.to_path_buf()))
        }
        Err(error) => Err(FileOpError::io(FileOperation::Create, path, error)),
    }
}

/// Removes only unchanged, empty directories created by this operation, deepest first.
fn with_cleanup(
    lifecycle: &FileOpLifecycle,
    error: FileOpError,
    created: &[CreatedDirectory],
) -> FileOpError {
    let mut preserved = Vec::new();
    for directory in created.iter().rev() {
        if let Err(cleanup) = cleanup_empty(lifecycle, directory) {
            preserved.push(cleanup);
        }
    }
    if preserved.is_empty() {
        return error;
    }
    let mut paths: Vec<_> = created
        .iter()
        .map(|directory| directory.path.clone())
        .collect();
    paths.extend(preserved);
    FileOpError::RecoveryRequired(RecoveryState::new(
        FileOperation::Create,
        paths,
        format!("create failed: {error}; empty-parent cleanup was incomplete"),
    ))
}

/// Removes one directory only when its identity is unchanged and it is still empty.
fn cleanup_empty(lifecycle: &FileOpLifecycle, directory: &CreatedDirectory) -> Result<(), PathBuf> {
    let current = match FileIdentity::capture(&directory.path) {
        Ok(identity) => identity,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(directory.path.clone()),
    };
    if !same_owned_directory(&directory.identity, &current) {
        return Err(directory.path.clone());
    }
    lifecycle
        .interceptor
        .before_remove(&directory.path, FileKind::Directory)
        .map_err(|_| directory.path.clone())?;
    std::fs::remove_dir(&directory.path).map_err(|_| directory.path.clone())
}

/// Compares stable directory ownership while ignoring child-driven size and mtime changes.
fn same_owned_directory(expected: &FileIdentity, actual: &FileIdentity) -> bool {
    if expected.kind() != FileKind::Directory || actual.kind() != FileKind::Directory {
        return false;
    }
    match (expected.physical_id(), actual.physical_id()) {
        (Some(left), Some(right)) => left == right,
        (None, None) => match (expected.created(), actual.created()) {
            (Some(left), Some(right)) => left == right,
            _ => false,
        },
        _ => false,
    }
}
