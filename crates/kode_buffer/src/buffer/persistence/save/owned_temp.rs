// @author kongweiguang
#![deny(unsafe_code)]

//! Collision-safe sibling temporary files with identity-checked cleanup.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::{BufferError, DocumentId};

const MAX_CREATE_ATTEMPTS: u32 = 32;

static NEXT_TEMP_SERIAL: AtomicU64 = AtomicU64::new(1);
static PRESERVED_FOREIGN_DROPS: AtomicU64 = AtomicU64::new(0);

/// A created sibling file that only deletes its own path when identity still matches.
#[derive(Debug)]
pub(crate) struct OwnedTempFile {
    path: PathBuf,
    file: File,
    identity: FileFingerprint,
    armed: bool,
}

impl OwnedTempFile {
    /// Creates a randomized sibling temp file with bounded create-new retries.
    pub(crate) fn create(target: &Path, id: DocumentId) -> Result<Self, BufferError> {
        for attempt in 0..MAX_CREATE_ATTEMPTS {
            let candidate = candidate_path(target, id, attempt);
            match Self::create_at(&candidate) {
                Ok(temporary) => return Ok(temporary),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(_) => return Err(BufferError::IoFailure),
            }
        }
        Err(BufferError::IoFailure)
    }

    /// Opens one exact candidate with create-new semantics and captures its physical identity.
    pub(crate) fn create_at(candidate: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(candidate)?;
        let identity = crate::buffer::mmap_win32::fingerprint_of_file(&file)?;
        Ok(Self {
            path: candidate.to_path_buf(),
            file,
            identity,
            armed: true,
        })
    }

    /// Returns the sibling path owned by this guard.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the retained read/write handle.
    pub(crate) fn file(&self) -> &File {
        &self.file
    }

    /// Returns the retained handle for writing.
    pub(crate) fn file_mut(&mut self) -> &mut File {
        &mut self.file
    }

    /// Disarms cleanup after atomic publication consumed the sibling path.
    pub(crate) fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for OwnedTempFile {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        match File::open(&self.path) {
            Ok(file) => match crate::buffer::mmap_win32::fingerprint_of_file(&file) {
                Ok(actual)
                    if crate::buffer::mmap_paged::same_physical_identity(
                        &actual,
                        &self.identity,
                    ) =>
                {
                    let _ = std::fs::remove_file(&self.path);
                }
                Ok(_) => {
                    PRESERVED_FOREIGN_DROPS.fetch_add(1, Ordering::Relaxed);
                }
                Err(_) => {
                    PRESERVED_FOREIGN_DROPS.fetch_add(1, Ordering::Relaxed);
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => {
                PRESERVED_FOREIGN_DROPS.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

/// Returns how many drops preserved a path whose identity no longer matched.
#[cfg(test)]
pub(super) fn preserved_foreign_drops() -> u64 {
    PRESERVED_FOREIGN_DROPS.load(Ordering::Relaxed)
}

/// Builds one randomized sibling candidate name for a create-new attempt.
fn candidate_path(target: &Path, id: DocumentId, attempt: u32) -> PathBuf {
    use std::hash::{BuildHasher, Hasher};

    let serial = NEXT_TEMP_SERIAL.fetch_add(1, Ordering::Relaxed);
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(serial);
    hasher.write_u32(attempt);
    hasher.write_u32(std::process::id());
    let suffix = hasher.finish();
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    target.with_file_name(format!(".{name}.kode-{}-{suffix:016x}.tmp", id.raw()))
}
