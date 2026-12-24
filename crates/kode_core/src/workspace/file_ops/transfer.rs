// @author kongweiguang

//! Symlink-preserving staged copy with content verification and cycle detection.

use std::io;
use std::path::{Path, PathBuf};

use super::super::identity::{FileIdentity, FileKind, TargetIdentitySnapshot};
use super::digest::{ContentVerification, DirectoryTrail, capture};
use super::outcomes::CopyOutcome;
use super::publication::publish_no_replace_checked;
use super::rename::{capture as capture_snapshot, capture_present};
use super::types::{CreateKind, FileOpError, FileOperation, RecoveryState};
use super::{FileOpLifecycle, path_starts_with};

/// One verified temporary copy awaiting publication on the destination volume.
#[derive(Debug)]
pub(super) struct StagedCopy {
    pub(super) source_expected: TargetIdentitySnapshot,
    pub(super) temporary: PathBuf,
    pub(super) temporary_expected: TargetIdentitySnapshot,
    pub(super) verification: ContentVerification,
}

/// Copies through a temporary sibling and verifies both staging and publication.
pub(super) fn copy(
    lifecycle: &FileOpLifecycle,
    source_relative: &Path,
    destination_relative: &Path,
) -> Result<CopyOutcome, FileOpError> {
    let source = lifecycle.resolve_mutable(source_relative, false)?;
    let destination = lifecycle.resolve_mutable(destination_relative, false)?;
    let destination_expected = capture_missing(&destination)?;
    let staged = stage_copy(lifecycle, &source, &destination, "kode-copy")?;
    publish_staged(
        lifecycle,
        &staged.temporary,
        &destination,
        &staged.temporary_expected,
        &destination_expected,
    )
    .map_err(|error| preserved_copy_error(&source, &destination, &staged.temporary, error))?;
    verify_published(&destination, &staged.verification)
        .map_err(|error| preserved_copy_error(&source, &destination, &staged.temporary, error))?;
    Ok(CopyOutcome::new(source, destination))
}

/// Copies to a temporary sibling, verifies size/digest, and retains evidence on failure.
pub(super) fn stage_copy(
    lifecycle: &FileOpLifecycle,
    source: &Path,
    destination: &Path,
    prefix: &str,
) -> Result<StagedCopy, FileOpError> {
    let source_expected = capture_present(source)?;
    ensure_destination_outside_source(source, destination)?;
    let verification = capture(source)?;
    let temporary = lifecycle.temporary_sibling(destination, prefix)?;
    if let Err(error) = copy_node(
        lifecycle,
        source,
        &temporary,
        0,
        &mut DirectoryTrail::default(),
    ) {
        return Err(match std::fs::symlink_metadata(&temporary) {
            Err(lookup) if lookup.kind() == io::ErrorKind::NotFound => error,
            _ => preserved_copy_error(source, destination, &temporary, error),
        });
    }
    let actual = capture(&temporary)
        .map_err(|error| preserved_copy_error(source, destination, &temporary, error))?;
    if actual != verification {
        return Err(verification_mismatch(source, &temporary));
    }
    lifecycle
        .verify_present(&source_expected)
        .map_err(|error| preserved_copy_error(source, destination, &temporary, error))?;
    let temporary_expected = capture_present(&temporary)?;
    Ok(StagedCopy {
        source_expected,
        temporary,
        temporary_expected,
        verification,
    })
}

/// Publishes a staged copy without replacing a destination created during staging.
pub(super) fn publish_staged(
    lifecycle: &FileOpLifecycle,
    temporary: &Path,
    destination: &Path,
    temporary_expected: &TargetIdentitySnapshot,
    destination_expected: &TargetIdentitySnapshot,
) -> Result<(), FileOpError> {
    publish_no_replace_checked(
        lifecycle,
        temporary,
        destination,
        temporary_expected,
        destination_expected,
    )
}

/// Captures a destination that must remain absent until publication.
pub(super) fn capture_missing(path: &Path) -> Result<TargetIdentitySnapshot, FileOpError> {
    let snapshot = capture_snapshot(path)?;
    if snapshot.exists() {
        Err(FileOpError::AlreadyExists(path.to_path_buf()))
    } else {
        Ok(snapshot)
    }
}

/// Re-reads a published tree and compares it with the verified staging digest.
pub(super) fn verify_published(
    destination: &Path,
    expected: &ContentVerification,
) -> Result<(), FileOpError> {
    let actual = capture(destination)?;
    let diff = expected.compare_content(&actual);
    if diff.is_empty() {
        Ok(())
    } else {
        Err(FileOpError::RecoveryRequired(RecoveryState::new(
            FileOperation::Copy,
            vec![destination.to_path_buf()],
            format!(
                "published copy verification mismatch; the artifact was preserved: {}",
                diff.describe()
            ),
        )))
    }
}

/// Copies one native entry without following links or exceeding the depth bound.
fn copy_node(
    lifecycle: &FileOpLifecycle,
    source: &Path,
    destination: &Path,
    depth: usize,
    trail: &mut DirectoryTrail,
) -> Result<(), FileOpError> {
    if depth > 128 {
        return Err(FileOpError::DepthLimitExceeded(source.to_path_buf()));
    }
    let identity = FileIdentity::capture(source)
        .map_err(|error| FileOpError::io(FileOperation::Identity, source, error))?;
    match identity.kind() {
        FileKind::File => copy_file(lifecycle, source, destination),
        FileKind::Symlink => copy_link(lifecycle, source, destination),
        FileKind::Directory => {
            copy_directory(lifecycle, source, destination, depth, &identity, trail)
        }
        FileKind::Other => Err(FileOpError::Unsupported(format!(
            "cannot copy native entry kind at {}",
            source.display()
        ))),
    }
}

/// Copies one regular file with create-new ownership and bounded standard-library buffering.
fn copy_file(
    lifecycle: &FileOpLifecycle,
    source: &Path,
    destination: &Path,
) -> Result<(), FileOpError> {
    lifecycle
        .interceptor
        .before_create(destination, CreateKind::File)
        .map_err(|error| FileOpError::io(FileOperation::Copy, destination, error))?;
    let mut reader = std::fs::File::open(source)
        .map_err(|error| FileOpError::io(FileOperation::Copy, source, error))?;
    let mut writer = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(|error| FileOpError::io(FileOperation::Copy, destination, error))?;
    io::copy(&mut reader, &mut writer)
        .map_err(|error| FileOpError::io(FileOperation::Copy, destination, error))?;
    writer
        .sync_all()
        .map_err(|error| FileOpError::io(FileOperation::Copy, destination, error))
}

/// Creates a real directory and copies each child without following directory links.
fn copy_directory(
    lifecycle: &FileOpLifecycle,
    source: &Path,
    destination: &Path,
    depth: usize,
    identity: &FileIdentity,
    trail: &mut DirectoryTrail,
) -> Result<(), FileOpError> {
    trail.push(source, identity)?;
    let result = copy_directory_children(lifecycle, source, destination, depth, trail);
    trail.pop();
    result
}

/// Creates the destination directory before recursively copying its direct children.
fn copy_directory_children(
    lifecycle: &FileOpLifecycle,
    source: &Path,
    destination: &Path,
    depth: usize,
    trail: &mut DirectoryTrail,
) -> Result<(), FileOpError> {
    lifecycle
        .interceptor
        .before_create(destination, CreateKind::Directory)
        .map_err(|error| FileOpError::io(FileOperation::Copy, destination, error))?;
    std::fs::create_dir(destination)
        .map_err(|error| FileOpError::io(FileOperation::Copy, destination, error))?;
    for entry in std::fs::read_dir(source)
        .map_err(|error| FileOpError::io(FileOperation::Copy, source, error))?
    {
        let entry = entry.map_err(|error| FileOpError::io(FileOperation::Copy, source, error))?;
        copy_node(
            lifecycle,
            &entry.path(),
            &destination.join(entry.file_name()),
            depth + 1,
            trail,
        )?;
    }
    Ok(())
}

/// Reproduces the exact link target and never recursively copies its referent.
fn copy_link(
    lifecycle: &FileOpLifecycle,
    source: &Path,
    destination: &Path,
) -> Result<(), FileOpError> {
    let target = std::fs::read_link(source)
        .map_err(|error| FileOpError::io(FileOperation::Copy, source, error))?;
    create_link(lifecycle, &target, source, destination)
}

/// Creates a Unix link without needing to know or follow its target kind.
#[cfg(unix)]
fn create_link(
    lifecycle: &FileOpLifecycle,
    target: &Path,
    _source: &Path,
    destination: &Path,
) -> Result<(), FileOpError> {
    lifecycle
        .interceptor
        .before_create(destination, CreateKind::File)
        .map_err(|error| FileOpError::io(FileOperation::Copy, destination, error))?;
    std::os::unix::fs::symlink(target, destination)
        .map_err(|error| FileOpError::io(FileOperation::Copy, destination, error))
}

/// Uses Windows' typed safe symlink APIs and refuses to guess broken-link target kinds.
#[cfg(windows)]
fn create_link(
    lifecycle: &FileOpLifecycle,
    target: &Path,
    source: &Path,
    destination: &Path,
) -> Result<(), FileOpError> {
    let kind = std::fs::metadata(source)
        .ok()
        .map(|metadata| metadata.is_dir());
    let create_kind = match kind {
        Some(true) => CreateKind::Directory,
        Some(false) => CreateKind::File,
        None => {
            return Err(FileOpError::Unsupported(format!(
                "cannot preserve broken link target kind at {}",
                source.display()
            )));
        }
    };
    lifecycle
        .interceptor
        .before_create(destination, create_kind)
        .map_err(|error| FileOpError::io(FileOperation::Copy, destination, error))?;
    let result = match create_kind {
        CreateKind::Directory => std::os::windows::fs::symlink_dir(target, destination),
        CreateKind::File => std::os::windows::fs::symlink_file(target, destination),
    };
    result.map_err(|error| link_creation_error(destination, error))
}

/// Reports privilege-limited links as an explicit target-content choice, never a silent fallback.
#[cfg(windows)]
fn link_creation_error(path: &Path, error: io::Error) -> FileOpError {
    if error.raw_os_error() == Some(1314) {
        FileOpError::Unsupported(
            "symbolic-link preservation requires additional Windows privileges; explicitly choose target-content copy instead"
                .to_string(),
        )
    } else {
        FileOpError::io(FileOperation::Copy, path, error)
    }
}

/// Prevents recursive destination creation inside the source tree.
fn ensure_destination_outside_source(source: &Path, destination: &Path) -> Result<(), FileOpError> {
    let identity = FileIdentity::capture(source)
        .map_err(|error| FileOpError::io(FileOperation::Identity, source, error))?;
    if identity.kind() != FileKind::Directory {
        return Ok(());
    }
    let canonical_source = std::fs::canonicalize(source)
        .map_err(|error| FileOpError::io(FileOperation::Copy, source, error))?;
    let parent = destination
        .parent()
        .ok_or_else(|| FileOpError::AlreadyExists(destination.to_path_buf()))?;
    let canonical_parent = std::fs::canonicalize(parent)
        .map_err(|error| FileOpError::io(FileOperation::Copy, parent, error))?;
    if path_starts_with(&canonical_parent, &canonical_source) {
        Err(FileOpError::CopyCycle(destination.to_path_buf()))
    } else {
        Ok(())
    }
}

/// Builds an explicit preserved-artifacts error for staging or publication failures.
fn preserved_copy_error(
    source: &Path,
    destination: &Path,
    temporary: &Path,
    error: FileOpError,
) -> FileOpError {
    FileOpError::RecoveryRequired(RecoveryState::new(
        FileOperation::Copy,
        vec![
            source.to_path_buf(),
            destination.to_path_buf(),
            temporary.to_path_buf(),
        ],
        format!("copy requires reconciliation; all known artifacts preserved: {error}"),
    ))
}

/// Builds a verification failure that deliberately retains both trees.
fn verification_mismatch(source: &Path, temporary: &Path) -> FileOpError {
    FileOpError::RecoveryRequired(RecoveryState::new(
        FileOperation::Copy,
        vec![source.to_path_buf(), temporary.to_path_buf()],
        "copy verification mismatch; source and temporary destination were preserved",
    ))
}
