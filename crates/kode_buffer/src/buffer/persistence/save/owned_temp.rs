// @author kongweiguang
#![deny(unsafe_code)]

//! Identity-bound temporary ownership shared by every persistence writer.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::buffer::mmap_paged::{
    FNV_OFFSET, FileFingerprint, fnv1a_update, same_physical_identity,
};
use crate::{BufferError, DocumentId};

const MAX_CREATE_ATTEMPTS: u32 = 32;
const DIGEST_CHUNK_BYTES: usize = 64 * 1024;

static NEXT_TEMP_SERIAL: AtomicU64 = AtomicU64::new(1);

/// Selects no-overwrite creation or identity-checked replacement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PublishMode {
    CreateNew,
    Replace,
}

/// A created sibling whose cleanup and publication are bound to its retained handle.
#[derive(Debug)]
pub(crate) struct OwnedTempFile {
    path: PathBuf,
    file: Option<File>,
    identity: FileFingerprint,
    armed: bool,
}

/// Preserves a publication backup until durability and identity are confirmed.
#[derive(Debug)]
pub(crate) struct OwnedPublication {
    backup: Option<PathBuf>,
    expected_target_identity: Option<FileFingerprint>,
}

pub(crate) use crate::buffer::mmap_paged::{
    is_recovery_required_error as is_recovery_required,
    is_target_mismatch_error as is_target_mismatch, recovery_required_error as recovery_required,
    target_mismatch_error as target_mismatch,
};

/// Captures a target's content-strengthened identity, or `None` when absent.
pub(crate) fn target_identity(path: &Path) -> io::Result<Option<FileFingerprint>> {
    match crate::buffer::mmap_win32::fingerprint(path) {
        Ok(identity) => Ok(Some(identity)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

impl OwnedTempFile {
    /// Creates a collision-safe sibling with bounded create-new retries.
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

    /// Creates an owned sibling for journal rotation or replay spooling.
    pub(crate) fn create_sibling(target: &Path) -> io::Result<Self> {
        Self::create(target, DocumentId::new(0)).map_err(io::Error::other)
    }

    /// Creates an owned scratch spool in the OS temporary directory.
    pub(crate) fn create_scratch() -> io::Result<Self> {
        Self::create_sibling(&std::env::temp_dir().join("kode-replay.spool"))
    }

    /// Opens one exact candidate with create-new semantics and captures its handle identity.
    pub(crate) fn create_at(candidate: &Path) -> io::Result<Self> {
        let file = crate::buffer::mmap_win32::create_temp_file(candidate)?;
        let identity = crate::buffer::mmap_win32::fingerprint_of_file(&file)?;
        Ok(Self {
            path: candidate.to_path_buf(),
            file: Some(file),
            identity,
            armed: true,
        })
    }

    #[cfg(test)]
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn file(&self) -> io::Result<&File> {
        self.file
            .as_ref()
            .ok_or_else(|| io::Error::other("temporary handle is closed"))
    }

    pub(crate) fn file_mut(&mut self) -> io::Result<&mut File> {
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("temporary handle is closed"))
    }

    /// Leaves the path in place for an external atomic publication protocol.
    #[cfg(test)]
    pub(crate) fn disarm(mut self) {
        self.armed = false;
    }

    /// Publishes through the platform primitive with identity, digest verification, and backoff.
    pub(crate) fn publish(
        self,
        target: &Path,
        mode: PublishMode,
        expected_target_identity: Option<FileFingerprint>,
    ) -> io::Result<OwnedPublication> {
        self.publish_with_retry(target, expected_target_identity, |t, src, exp| match mode {
            PublishMode::CreateNew => {
                crate::buffer::mmap_win32::move_new_file(t, src, exp).map(|()| None)
            }
            PublishMode::Replace => crate::buffer::mmap_win32::replace_file(t, src, exp),
        })
    }

    /// Publishes through a deterministic single-shot seam without weakening ownership checks.
    pub(crate) fn publish_with<F>(
        self,
        target: &Path,
        expected_target_identity: Option<FileFingerprint>,
        publish: F,
    ) -> io::Result<OwnedPublication>
    where
        F: FnOnce(&Path, &Path, Option<FileFingerprint>) -> io::Result<Option<PathBuf>>,
    {
        let mut publish_opt = Some(publish);
        self.publish_with_retry(target, expected_target_identity, |t, src, exp| {
            let Some(f) = publish_opt.take() else {
                return Err(io::Error::other("single-shot publish seam exhausted"));
            };
            f(t, src, exp)
        })
    }

    /// Publishes with `[50, 150, 400]ms` retry on transient sharing/lock violations.
    fn publish_with_retry<F>(
        mut self,
        target: &Path,
        expected_target_identity: Option<FileFingerprint>,
        mut publish: F,
    ) -> io::Result<OwnedPublication>
    where
        F: FnMut(&Path, &Path, Option<FileFingerprint>) -> io::Result<Option<PathBuf>>,
    {
        self.file()?.sync_all()?;
        self.verify_handle()?;
        let actual_target_identity = target_identity(target)?;
        if actual_target_identity != expected_target_identity {
            return Err(target_mismatch());
        }
        let expected_digest = digest_file(self.file()?)?;
        let source = publication_source(&self)?;
        // ReplaceFileW requires a closed replacement handle. Identity and the current
        // handle path have already been captured, and failed calls preserve the artifact.
        #[cfg(windows)]
        {
            drop(self.file.take());
            self.armed = false;
        }
        let backup = super::retry_transient_with_thread_sleep(|| {
            publish(target, &source, expected_target_identity)
        })
        .map_err(|error| {
            if is_target_mismatch(&error)
                || is_recovery_required(&error)
                || super::classify_save_io_error(&error)
                    == super::SaveFailureKind::ReadOnlyOrPermissionDenied
            {
                error
            } else {
                io::Error::new(
                    error.kind(),
                    format!(
                        "publication call failed for {} from {}: {error}",
                        target.display(),
                        source.display()
                    ),
                )
            }
        })?;
        #[cfg(not(windows))]
        {
            self.armed = false;
        }
        let actual_digest = match digest_path(target) {
            Ok(digest) => digest,
            Err(error) => {
                return Err(indeterminate(
                    target,
                    backup.as_deref(),
                    io::Error::new(
                        error.kind(),
                        format!("post-publication digest failed: {error}"),
                    ),
                ));
            }
        };
        if actual_digest != expected_digest {
            return Err(restore_mismatch(target, backup, expected_target_identity));
        }
        Ok(OwnedPublication {
            backup,
            expected_target_identity,
        })
    }

    /// Verifies that the retained handle still has its captured physical identity.
    fn verify_handle(&self) -> io::Result<()> {
        let actual = crate::buffer::mmap_win32::fingerprint_of_file(self.file()?)?;
        if same_physical_identity(&actual, &self.identity) {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "temporary handle identity changed",
            ))
        }
    }
}

impl OwnedPublication {
    /// Returns the preserved backup path for failure-injection verification.
    #[cfg(test)]
    pub(crate) fn backup_path(&self) -> Option<&Path> {
        self.backup.as_deref()
    }

    /// Removes a verified backup only after the caller confirms publication durability.
    pub(crate) fn commit(&mut self) -> io::Result<()> {
        let Some(backup) = self.backup.as_deref() else {
            return Ok(());
        };
        let expected = self
            .expected_target_identity
            .ok_or_else(recovery_required)?;
        let actual =
            crate::buffer::mmap_win32::fingerprint(backup).map_err(|_| recovery_required())?;
        if actual != expected {
            return Err(recovery_required());
        }
        std::fs::remove_file(backup).map_err(|_| recovery_required())?;
        self.backup = None;
        Ok(())
    }
}

impl Drop for OwnedTempFile {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if self.verify_handle().is_err() {
            preserved();
            return;
        }
        match self.file.as_ref() {
            Some(file) => cleanup_owned_path(&self.path, file, &self.identity),
            None => preserved(),
        }
    }
}

/// Uses handle-bound deletion on Windows and metadata identity on Unix.
#[cfg(windows)]
fn cleanup_owned_path(_path: &Path, file: &File, _identity: &FileFingerprint) {
    if crate::buffer::mmap_win32::delete_owned_handle(file).is_err() {
        preserved();
    }
}

/// Compares directory-entry and retained-handle identities without reopening the file.
#[cfg(unix)]
fn cleanup_owned_path(path: &Path, _file: &File, identity: &FileFingerprint) {
    use std::os::unix::fs::MetadataExt;

    match std::fs::metadata(path) {
        Ok(metadata)
            if metadata.dev() == identity.volume_serial
                && metadata.ino() == identity.file_index =>
        {
            let _ = std::fs::remove_file(path);
        }
        Ok(_) => preserved(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => preserved(),
    }
}

#[cfg(not(any(windows, unix)))]
fn cleanup_owned_path(_path: &Path, _file: &File, _identity: &FileFingerprint) {
    preserved();
}

/// Returns the owned handle's current path on Windows and its created path elsewhere.
#[cfg(windows)]
fn publication_source(temporary: &OwnedTempFile) -> io::Result<PathBuf> {
    crate::buffer::mmap_win32::handle_path(temporary.file()?)
}

/// Verifies the created directory entry through metadata, never a second file open.
#[cfg(unix)]
fn publication_source(temporary: &OwnedTempFile) -> io::Result<PathBuf> {
    use std::os::unix::fs::MetadataExt;

    let metadata = std::fs::metadata(&temporary.path)?;
    if metadata.dev() != temporary.identity.volume_serial
        || metadata.ino() != temporary.identity.file_index
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "temporary path identity changed before publication",
        ));
    }
    Ok(temporary.path.clone())
}

#[cfg(not(any(windows, unix)))]
fn publication_source(temporary: &OwnedTempFile) -> io::Result<PathBuf> {
    Ok(temporary.path.clone())
}

/// Restores the old target when published bytes fail their digest check.
fn restore_mismatch(
    target: &Path,
    backup: Option<PathBuf>,
    previous_identity: Option<FileFingerprint>,
) -> io::Error {
    let Some(backup) = backup else {
        return indeterminate(target, None, io::Error::other("published digest mismatch"));
    };
    let identity_matches = previous_identity.is_some_and(|expected| {
        crate::buffer::mmap_win32::fingerprint(&backup).is_ok_and(|actual| actual == expected)
    });
    if identity_matches {
        let current_identity = match target_identity(target) {
            Ok(identity) => identity,
            Err(_) => return recovery_required(),
        };
        match crate::buffer::mmap_win32::replace_file(target, &backup, current_identity) {
            Ok(_foreign_backup) => return recovery_required(),
            Err(_) => return recovery_required(),
        }
    }
    recovery_required()
}

fn indeterminate(_target: &Path, _backup: Option<&Path>, _error: io::Error) -> io::Error {
    recovery_required()
}

fn preserved() {}

/// Builds a unique sibling candidate without pretending a hash is an OS CSPRNG.
fn candidate_path(target: &Path, id: DocumentId, attempt: u32) -> PathBuf {
    let serial = NEXT_TEMP_SERIAL.fetch_add(1, Ordering::Relaxed);
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    target.with_file_name(format!(
        ".{name}.kode-{}-{}-{serial}-{attempt}.tmp",
        id.raw(),
        std::process::id()
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Digest {
    hash: u64,
    length: u64,
}

/// Hashes one open handle in bounded chunks and detects mutation during the read.
fn digest_file(file: &File) -> io::Result<Digest> {
    let before = crate::buffer::mmap_win32::fingerprint_of_file(file)?;
    let mut digest = Digest {
        hash: FNV_OFFSET,
        length: 0,
    };
    let mut offset = 0_u64;
    let mut buffer = vec![0_u8; DIGEST_CHUNK_BYTES];
    while offset < before.file_size {
        let wanted = buffer
            .len()
            .min(usize::try_from(before.file_size - offset).unwrap_or(usize::MAX));
        let count = read_at(file, offset, &mut buffer[..wanted])?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "file ended while hashing",
            ));
        }
        digest.hash = fnv1a_update(digest.hash, &buffer[..count]);
        digest.length += count as u64;
        offset += count as u64;
    }
    let after = crate::buffer::mmap_win32::fingerprint_of_file(file)?;
    if before.file_size != after.file_size || before.last_write_time != after.last_write_time {
        return Err(io::Error::other("file changed while hashing"));
    }
    Ok(digest)
}

fn digest_path(path: &Path) -> io::Result<Digest> {
    digest_file(&File::open(path)?)
}

#[cfg(windows)]
fn read_at(file: &File, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buffer, offset)
}

#[cfg(unix)]
fn read_at(file: &File, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buffer, offset)
}

#[cfg(not(any(windows, unix)))]
fn read_at(file: &File, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
    use std::io::{Read, Seek, SeekFrom};

    let mut clone = file.try_clone()?;
    clone.seek(SeekFrom::Start(offset))?;
    clone.read(buffer)
}
