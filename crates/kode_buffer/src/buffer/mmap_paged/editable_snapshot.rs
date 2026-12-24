// @author kongweiguang
#![deny(unsafe_code)]

//! Editable snapshot copying with verified handle transfer and cleanup.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::BufferError;
use crate::buffer::mmap_paged::{FileFingerprint, same_physical_identity};
use crate::buffer::mmap_win32;

/// A verified editable snapshot and the exact handle that supplied its bytes.
#[derive(Debug)]
pub struct EditableSnapshot {
    path: PathBuf,
    file: File,
    fingerprint: FileFingerprint,
}

impl EditableSnapshot {
    /// Returns the snapshot path without reopening it.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the content-strengthened identity captured from the retained handle.
    #[must_use]
    pub const fn fingerprint(&self) -> FileFingerprint {
        self.fingerprint
    }

    /// Transfers the verified handle directly into a backing source.
    pub(crate) fn into_file(self) -> File {
        self.file
    }
}

/// Copies a live source into a create-new editable snapshot without clobbering foreigners.
pub fn copy_editable_snapshot(
    source: &Path,
    destination: &Path,
) -> Result<EditableSnapshot, BufferError> {
    let before = mmap_win32::fingerprint(source).map_err(|_| BufferError::IoFailure)?;
    let mut input = File::open(source).map_err(|_| BufferError::IoFailure)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                BufferError::ExternalConflict
            } else {
                BufferError::IoFailure
            }
        })?;
    let identity = mmap_win32::fingerprint_of_file(&file).map_err(|_| BufferError::IoFailure)?;
    let mut guard = SnapshotGuard {
        #[cfg(unix)]
        path: destination.to_path_buf(),
        file: Some(file),
        identity,
        armed: true,
    };
    let mut chunk = vec![0_u8; 256 * 1024];
    loop {
        let count = input.read(&mut chunk).map_err(|_| BufferError::IoFailure)?;
        if count == 0 {
            break;
        }
        guard
            .file_mut()?
            .write_all(&chunk[..count])
            .map_err(|_| BufferError::IoFailure)?;
    }
    guard
        .file_mut()?
        .flush()
        .map_err(|_| BufferError::IoFailure)?;
    mmap_win32::flush_file(guard.file()?).map_err(|_| BufferError::IoFailure)?;
    let after = mmap_win32::fingerprint(source).map_err(|_| BufferError::IoFailure)?;
    if before != after {
        return Err(BufferError::ExternalConflict);
    }
    let fingerprint =
        mmap_win32::fingerprint_open_file(guard.file()?).map_err(|_| BufferError::IoFailure)?;
    let file = guard.into_file()?;
    Ok(EditableSnapshot {
        path: destination.to_path_buf(),
        file,
        fingerprint,
    })
}

/// Identity-checked owner for an editable snapshot copy.
#[derive(Debug)]
struct SnapshotGuard {
    #[cfg(unix)]
    path: PathBuf,
    file: Option<File>,
    identity: FileFingerprint,
    armed: bool,
}

impl SnapshotGuard {
    fn file(&self) -> std::io::Result<&File> {
        self.file
            .as_ref()
            .ok_or_else(|| std::io::Error::other("snapshot handle is closed"))
    }

    fn file_mut(&mut self) -> std::io::Result<&mut File> {
        self.file
            .as_mut()
            .ok_or_else(|| std::io::Error::other("snapshot handle is closed"))
    }

    fn into_file(mut self) -> std::io::Result<File> {
        self.armed = false;
        self.file
            .take()
            .ok_or_else(|| std::io::Error::other("snapshot handle is closed"))
    }
}

impl Drop for SnapshotGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let Ok(file) = self.file() else {
            return;
        };
        let Ok(actual) = mmap_win32::fingerprint_of_file(file) else {
            return;
        };
        if !same_physical_identity(&actual, &self.identity) {
            return;
        }
        #[cfg(windows)]
        {
            let _ = mmap_win32::delete_owned_handle(file);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;

            if let Ok(metadata) = std::fs::metadata(&self.path)
                && metadata.dev() == self.identity.volume_serial
                && metadata.ino() == self.identity.file_index
            {
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }
}
