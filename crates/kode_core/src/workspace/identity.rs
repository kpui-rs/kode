// @author kongweiguang

//! Native filesystem identity snapshots used at destructive-operation boundaries.

use std::fs::Metadata;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Broad native entry kind captured without following a symbolic link.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FileKind {
    /// A regular file.
    File,
    /// A real directory rather than a link to one.
    Directory,
    /// A symbolic link itself.
    Symlink,
    /// A platform-specific entry that safe recursive operations will not follow.
    Other,
}

impl FileKind {
    /// Classifies metadata obtained from `symlink_metadata`.
    pub(crate) fn from_metadata(metadata: &Metadata) -> Self {
        Self::from_file_type(metadata.file_type())
    }

    /// Classifies a native file type without following a symbolic link.
    pub(crate) fn from_file_type(kind: std::fs::FileType) -> Self {
        if kind.is_symlink() {
            Self::Symlink
        } else if kind.is_dir() {
            Self::Directory
        } else if kind.is_file() {
            Self::File
        } else {
            Self::Other
        }
    }
}

/// Stable physical identity exposed by the host filesystem, when available.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PhysicalFileId {
    volume_serial: u64,
    file_index: u64,
}

impl PhysicalFileId {
    /// Creates an identity from a volume/device serial and file index/inode.
    #[must_use]
    pub const fn new(volume_serial: u64, file_index: u64) -> Self {
        Self {
            volume_serial,
            file_index,
        }
    }

    /// Returns the volume serial on Windows or device ID on Unix.
    #[must_use]
    pub const fn volume_serial(self) -> u64 {
        self.volume_serial
    }

    /// Returns the file index on Windows or inode number on Unix.
    #[must_use]
    pub const fn file_index(self) -> u64 {
        self.file_index
    }
}

/// Mutable-identity evidence captured without following the final symbolic link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileIdentity {
    kind: FileKind,
    size: u64,
    created: Option<SystemTime>,
    modified: Option<SystemTime>,
    physical_id: Option<PhysicalFileId>,
}

impl FileIdentity {
    /// Captures one path's current identity using `symlink_metadata`.
    pub fn capture(path: &Path) -> io::Result<Self> {
        let metadata = std::fs::symlink_metadata(path)?;
        Ok(Self::from_metadata(&metadata))
    }

    /// Builds an identity from already captured native metadata.
    pub(crate) fn from_metadata(metadata: &Metadata) -> Self {
        Self {
            kind: FileKind::from_metadata(metadata),
            size: metadata.len(),
            created: metadata.created().ok(),
            modified: metadata.modified().ok(),
            physical_id: platform_physical_id(metadata),
        }
    }

    /// Returns the captured entry kind.
    #[must_use]
    pub const fn kind(&self) -> FileKind {
        self.kind
    }

    /// Returns the captured native metadata length.
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// Returns the captured creation time when the host provided one.
    #[must_use]
    pub const fn created(&self) -> Option<SystemTime> {
        self.created
    }

    /// Returns the captured modification time when the host provided one.
    #[must_use]
    pub const fn modified(&self) -> Option<SystemTime> {
        self.modified
    }

    /// Returns the stable physical ID when exposed by the safe platform API.
    #[must_use]
    pub const fn physical_id(&self) -> Option<PhysicalFileId> {
        self.physical_id
    }

    /// Compares only physical IDs; unavailable IDs never compare as equal.
    #[must_use]
    pub fn same_physical_file(&self, other: &Self) -> bool {
        match (self.physical_id, other.physical_id) {
            (Some(left), Some(right)) => left == right,
            _ => false,
        }
    }
}

/// Path-bound identity captured before a confirmation dialog or destructive operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetIdentitySnapshot {
    path: PathBuf,
    identity: Option<FileIdentity>,
}

impl TargetIdentitySnapshot {
    /// Captures a present or missing target without following a final symbolic link.
    pub fn capture(path: &Path) -> io::Result<Self> {
        let identity = match FileIdentity::capture(path) {
            Ok(identity) => Some(identity),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        Ok(Self {
            path: path.to_path_buf(),
            identity,
        })
    }

    /// Returns the exact native path represented by this snapshot.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns whether the target existed at capture time.
    #[must_use]
    pub fn exists(&self) -> bool {
        self.identity.is_some()
    }

    /// Returns the captured identity, or `None` when the target was missing.
    #[must_use]
    pub const fn identity(&self) -> Option<&FileIdentity> {
        self.identity.as_ref()
    }

    /// Returns the captured kind when the target existed.
    #[must_use]
    pub fn kind(&self) -> Option<FileKind> {
        self.identity.as_ref().map(FileIdentity::kind)
    }

    /// Returns the captured size when the target existed.
    #[must_use]
    pub fn size(&self) -> Option<u64> {
        self.identity.as_ref().map(FileIdentity::size)
    }

    /// Returns the captured modification time when available.
    #[must_use]
    pub fn modified(&self) -> Option<SystemTime> {
        self.identity.as_ref().and_then(FileIdentity::modified)
    }

    /// Returns the captured physical ID when available.
    #[must_use]
    pub fn physical_id(&self) -> Option<PhysicalFileId> {
        self.identity.as_ref().and_then(FileIdentity::physical_id)
    }

    /// Re-reads the path and reports whether every captured identity field still matches.
    pub fn verify(&self) -> io::Result<bool> {
        Ok(Self::capture(&self.path)? == *self)
    }

    /// Re-reads the path and requires the same present identity, never a missing target.
    pub fn verify_present(&self) -> io::Result<bool> {
        Ok(self.exists() && self.verify()?)
    }
}

/// Returns physical metadata exposed without unsafe code on this target.
#[cfg(unix)]
fn platform_physical_id(metadata: &Metadata) -> Option<PhysicalFileId> {
    use std::os::unix::fs::MetadataExt;
    Some(PhysicalFileId::new(metadata.dev(), metadata.ino()))
}

/// Stable Rust currently exposes no safe Windows file-index metadata getter.
#[cfg(windows)]
fn platform_physical_id(_metadata: &Metadata) -> Option<PhysicalFileId> {
    None
}

/// Returns no physical ID on targets without a safe metadata extension.
#[cfg(not(any(unix, windows)))]
fn platform_physical_id(_metadata: &Metadata) -> Option<PhysicalFileId> {
    None
}

/// Compares two directory entries by physical ID, then by canonical path as a fallback.
pub(crate) fn same_file(
    left_path: &Path,
    left: &FileIdentity,
    right_path: &Path,
    right: &FileIdentity,
) -> bool {
    if left.same_physical_file(right) {
        return true;
    }
    if left.physical_id().is_some() || right.physical_id().is_some() {
        return false;
    }
    match (
        std::fs::canonicalize(left_path),
        std::fs::canonicalize(right_path),
    ) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}
