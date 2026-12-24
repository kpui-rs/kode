// @author kongweiguang

//! Bounded-memory per-entry content verification and directory-cycle detection.

use std::io::Read;
use std::path::{Path, PathBuf};

use super::super::identity::{FileIdentity, FileKind, PhysicalFileId};
pub(super) use super::manifest::{ContentVerification, EntryVerification, VerificationDiff};
use super::types::{FileOpError, FileOperation};

const MAX_TREE_DEPTH: usize = 128;
const DIGEST_BUFFER_BYTES: usize = 64 * 1024;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// One physical-or-canonical directory ancestry entry.
#[derive(Clone, Debug)]
enum DirectoryAnchor {
    Physical(PhysicalFileId),
    Canonical(PathBuf),
}

/// Ancestry stack shared by copy and verification traversals.
#[derive(Debug, Default)]
pub(super) struct DirectoryTrail {
    anchors: Vec<DirectoryAnchor>,
}

impl DirectoryTrail {
    /// Pushes one real directory, rejecting physical and canonical ancestry cycles.
    pub(super) fn push(&mut self, path: &Path, identity: &FileIdentity) -> Result<(), FileOpError> {
        let canonical = std::fs::canonicalize(path)
            .map_err(|error| FileOpError::io(FileOperation::Copy, path, error))?;
        let cycle = self.anchors.iter().any(|anchor| match anchor {
            DirectoryAnchor::Physical(id) => identity.physical_id() == Some(*id),
            DirectoryAnchor::Canonical(known) => known == &canonical,
        });
        if cycle {
            return Err(FileOpError::CopyCycle(path.to_path_buf()));
        }
        let anchor = identity.physical_id().map_or_else(
            || DirectoryAnchor::Canonical(canonical),
            DirectoryAnchor::Physical,
        );
        self.anchors.push(anchor);
        Ok(())
    }

    /// Pops the current real directory after its children have been processed.
    pub(super) fn pop(&mut self) {
        let _ = self.anchors.pop();
    }
}

/// Captures one complete per-entry manifest without following symbolic links.
pub(super) fn capture(root: &Path) -> Result<ContentVerification, FileOpError> {
    let mut state = DigestState::new();
    hash_node(root, root, 0, &mut state)?;
    Ok(ContentVerification::new(
        state.size,
        state.hash,
        state.entries,
    ))
}

/// Re-reads one entry immediately before its source removal.
pub(super) fn verify_entry(expected: &EntryVerification, path: &Path) -> Result<bool, FileOpError> {
    match capture_one(path, expected.relative()) {
        Ok(actual) => Ok(expected.source_matches(&actual)),
        Err(FileOpError::IdentityChanged(_)) => Ok(false),
        Err(FileOpError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

/// Rechecks stable directory ownership after child removal and before `remove_dir`.
pub(super) fn verify_directory_after_children(
    expected: &EntryVerification,
    path: &Path,
) -> Result<bool, FileOpError> {
    match capture_one(path, expected.relative()) {
        Ok(actual) => Ok(expected.directory_owner_matches(&actual)),
        Err(FileOpError::IdentityChanged(_)) => Ok(false),
        Err(FileOpError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

/// Mutable streaming digest state and the entries captured during one traversal.
struct DigestState {
    hash: u64,
    size: u64,
    trail: DirectoryTrail,
    entries: Vec<EntryVerification>,
}

impl DigestState {
    /// Starts a fresh FNV-1a traversal with bounded read buffering.
    fn new() -> Self {
        Self {
            hash: FNV_OFFSET,
            size: 0,
            trail: DirectoryTrail::default(),
            entries: Vec::new(),
        }
    }
}

/// Hashes one native entry, its relative name, and all real-directory descendants.
fn hash_node(
    root: &Path,
    path: &Path,
    depth: usize,
    state: &mut DigestState,
) -> Result<(), FileOpError> {
    if depth > MAX_TREE_DEPTH {
        return Err(FileOpError::DepthLimitExceeded(path.to_path_buf()));
    }
    let identity = capture_identity(path)?;
    let relative = path.strip_prefix(root).unwrap_or(path).to_path_buf();
    hash_bytes(&mut state.hash, relative.as_os_str().as_encoded_bytes());
    hash_bytes(&mut state.hash, &[identity.kind() as u8]);
    let digest = match identity.kind() {
        FileKind::File => hash_file(path, &identity, state)?,
        FileKind::Symlink => hash_link(path, &identity, state)?,
        FileKind::Directory => {
            hash_directory(root, path, depth, &identity, state)?;
            directory_digest(&relative, identity.kind())
        }
        FileKind::Other => return Err(unsupported(path)),
    };
    state
        .entries
        .push(EntryVerification::new(relative, identity, digest));
    Ok(())
}

/// Captures one non-recursive entry for the final source-deletion check.
fn capture_one(path: &Path, relative: &Path) -> Result<EntryVerification, FileOpError> {
    let identity = capture_identity(path)?;
    let mut state = DigestState::new();
    let digest = match identity.kind() {
        FileKind::File => hash_file(path, &identity, &mut state)?,
        FileKind::Symlink => hash_link(path, &identity, &mut state)?,
        FileKind::Directory => directory_digest(relative, identity.kind()),
        FileKind::Other => return Err(unsupported(path)),
    };
    Ok(EntryVerification::new(
        relative.to_path_buf(),
        identity,
        digest,
    ))
}

/// Captures native metadata without following the final symbolic link.
fn capture_identity(path: &Path) -> Result<FileIdentity, FileOpError> {
    FileIdentity::capture(path)
        .map_err(|error| FileOpError::io(FileOperation::Identity, path, error))
}

/// Streams one regular file into aggregate and per-entry digests.
fn hash_file(
    path: &Path,
    identity: &FileIdentity,
    state: &mut DigestState,
) -> Result<u64, FileOpError> {
    let mut entry_hash = FNV_OFFSET;
    hash_bytes(&mut state.hash, &identity.size().to_le_bytes());
    hash_bytes(&mut entry_hash, &identity.size().to_le_bytes());
    let mut file = std::fs::File::open(path)
        .map_err(|error| FileOpError::io(FileOperation::Copy, path, error))?;
    let mut buffer = vec![0_u8; DIGEST_BUFFER_BYTES];
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|error| FileOpError::io(FileOperation::Copy, path, error))?;
        if count == 0 {
            break;
        }
        hash_bytes(&mut state.hash, &buffer[..count]);
        hash_bytes(&mut entry_hash, &buffer[..count]);
        let count = u64::try_from(count).unwrap_or(u64::MAX);
        state.size = state.size.checked_add(count).ok_or_else(|| {
            FileOpError::Unsupported("verified tree size exceeded u64".to_string())
        })?;
    }
    let after = capture_identity(path)?;
    if after != *identity {
        return Err(FileOpError::IdentityChanged(path.to_path_buf()));
    }
    Ok(entry_hash)
}

/// Hashes the exact native link target rather than the target contents.
fn hash_link(
    path: &Path,
    identity: &FileIdentity,
    state: &mut DigestState,
) -> Result<u64, FileOpError> {
    let mut entry_hash = FNV_OFFSET;
    let target = std::fs::read_link(path)
        .map_err(|error| FileOpError::io(FileOperation::Copy, path, error))?;
    let bytes = target.as_os_str().as_encoded_bytes();
    hash_bytes(&mut state.hash, bytes);
    hash_bytes(&mut entry_hash, bytes);
    let after = capture_identity(path)?;
    if after != *identity {
        return Err(FileOpError::IdentityChanged(path.to_path_buf()));
    }
    Ok(entry_hash)
}

/// Hashes real-directory children in deterministic native-name order.
fn hash_directory(
    root: &Path,
    path: &Path,
    depth: usize,
    identity: &FileIdentity,
    state: &mut DigestState,
) -> Result<(), FileOpError> {
    state.trail.push(path, identity)?;
    let result = hash_directory_children(root, path, depth, state);
    state.trail.pop();
    result?;
    let after = capture_identity(path)?;
    if after != *identity {
        return Err(FileOpError::IdentityChanged(path.to_path_buf()));
    }
    Ok(())
}

/// Reads and sorts one directory batch so verification is stable across filesystems.
fn hash_directory_children(
    root: &Path,
    path: &Path,
    depth: usize,
    state: &mut DigestState,
) -> Result<(), FileOpError> {
    let mut names = std::fs::read_dir(path)
        .map_err(|error| FileOpError::io(FileOperation::Copy, path, error))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| FileOpError::io(FileOperation::Copy, path, error))?
        .into_iter()
        .map(|entry| entry.file_name())
        .collect::<Vec<_>>();
    names.sort();
    for name in names {
        hash_node(root, &path.join(name), depth + 1, state)?;
    }
    Ok(())
}

/// Gives real directories a stable per-entry digest; descendants have their own entries.
fn directory_digest(relative: &Path, kind: FileKind) -> u64 {
    let mut hash = FNV_OFFSET;
    hash_bytes(&mut hash, relative.as_os_str().as_encoded_bytes());
    hash_bytes(&mut hash, &[kind as u8]);
    hash
}

/// Builds a consistent unsupported-kind error.
fn unsupported(path: &Path) -> FileOpError {
    FileOpError::Unsupported(format!(
        "cannot verify native entry kind at {}",
        path.display()
    ))
}

/// Adds length-delimited bytes to the FNV-1a streaming digest.
fn hash_bytes(hash: &mut u64, bytes: &[u8]) {
    let length = bytes.len().to_le_bytes();
    for byte in length.iter().chain(bytes) {
        *hash = (*hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME);
    }
}
