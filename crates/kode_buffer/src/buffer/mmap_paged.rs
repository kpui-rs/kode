// @author kongweiguang
#![deny(unsafe_code)]

//! Segmented copied-read facade and 64-bit sparse line checkpoints.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::buffer::index::ProgressiveSparseIndex;
pub use crate::buffer::source::{BackingSource, SparseAsciiSource};
use crate::buffer::source::{FileSource, SourceConsistencyPolicy};
use crate::{BufferError, PieceSummary};

/// File identity and mutation fingerprint used to reconcile external changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileFingerprint {
    /// Volume serial number on Windows, or device ID on Unix.
    pub volume_serial: u64,
    /// Stable file index on Windows, or inode number on Unix.
    pub file_index: u64,
    /// Captured file byte size.
    pub file_size: u64,
    /// Mutation stamp combining the write timestamp with a small-file content digest.
    pub last_write_time: u64,
}

/// FNV-1a offset basis shared by file fingerprints and save digests.
pub(crate) const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// Updates an FNV-1a digest with one byte slice.
pub(crate) fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for byte in bytes {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Mixes a content digest into the platform mutation timestamp.
pub(crate) fn mix_mutation_stamp(modified: u64, digest: u64) -> u64 {
    modified ^ digest.rotate_left(29).wrapping_add(0x9e37_79b9_7f4a_7c15)
}

/// Returns whether `path` has multiple hard links, or `None` when unsupported.
///
/// Atomic replacement publishes a new file identity and therefore breaks hardlink sharing.
pub fn has_multiple_hardlinks(path: &Path) -> Option<bool> {
    super::mmap_win32::has_multiple_hardlinks(path)
}

/// Compares only stable physical identity, never size or mutation stamps.
pub(crate) fn same_physical_identity(actual: &FileFingerprint, expected: &FileFingerprint) -> bool {
    (expected.volume_serial != 0 || expected.file_index != 0)
        && actual.volume_serial == expected.volume_serial
        && actual.file_index == expected.file_index
}

/// Opens the default source policy selected for a file's size.
pub fn open_source(path: &Path) -> std::io::Result<(Arc<dyn BackingSource>, FileFingerprint)> {
    #[cfg(windows)]
    {
        let length = std::fs::metadata(path)?.len();
        if length >= crate::MMAP_STRATEGY_THRESHOLD_BYTES {
            let source = Arc::new(super::mmap_win32::NativeFile::open(path)?);
            let fingerprint = source.fingerprint();
            return Ok((source, fingerprint));
        }
    }
    let source = Arc::new(FileSource::open(path)?);
    let fingerprint = super::mmap_win32::fingerprint(path)?;
    Ok((source, fingerprint))
}

/// Opens a source under an explicitly requested consistency policy.
pub(crate) fn open_source_with_policy(
    path: &Path,
    policy: SourceConsistencyPolicy,
) -> std::io::Result<(Arc<dyn BackingSource>, FileFingerprint)> {
    #[cfg(windows)]
    {
        let source = Arc::new(super::mmap_win32::NativeFile::open_with_policy(
            path, policy,
        )?);
        let fingerprint = source.fingerprint();
        Ok((source, fingerprint))
    }
    #[cfg(not(windows))]
    {
        let source = Arc::new(FileSource::open_with_policy(path, policy)?);
        let fingerprint = super::mmap_win32::fingerprint(path)?;
        Ok((source, fingerprint))
    }
}

/// Opens a source wrapped in the copied-window lease manager.
pub fn open_paged_source(
    path: &Path,
) -> std::io::Result<(Arc<dyn BackingSource>, FileFingerprint)> {
    let (source, fingerprint) = open_source(path)?;
    Ok((
        Arc::new(PagedReadOnlyMmap::from_source(source, fingerprint)),
        fingerprint,
    ))
}

/// Opens a paged source under an explicitly requested consistency policy.
pub(crate) fn open_paged_source_with_policy(
    path: &Path,
    policy: SourceConsistencyPolicy,
) -> std::io::Result<(Arc<dyn BackingSource>, FileFingerprint)> {
    let (source, fingerprint) = open_source_with_policy(path, policy)?;
    Ok((
        Arc::new(PagedReadOnlyMmap::from_source(source, fingerprint)),
        fingerprint,
    ))
}

/// Copies a live source into a create-new editable snapshot without clobbering foreigners.
///
/// This is the collision-safe primitive for `TextBuffer::create_editable_snapshot`.
/// An `AlreadyExists` destination is reported as `ExternalConflict` and is never removed.
/// The source identity is checked before and after the copy.
pub fn copy_editable_snapshot(source: &Path, destination: &Path) -> Result<PathBuf, BufferError> {
    let before = super::mmap_win32::fingerprint(source).map_err(|_| BufferError::IoFailure)?;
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
    let identity =
        super::mmap_win32::fingerprint_of_file(&file).map_err(|_| BufferError::IoFailure)?;
    let mut guard = SnapshotGuard {
        path: destination.to_path_buf(),
        file,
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
            .file_mut()
            .write_all(&chunk[..count])
            .map_err(|_| BufferError::IoFailure)?;
    }
    guard
        .file_mut()
        .flush()
        .map_err(|_| BufferError::IoFailure)?;
    super::mmap_win32::flush_file(guard.file()).map_err(|_| BufferError::IoFailure)?;
    let after = super::mmap_win32::fingerprint(source).map_err(|_| BufferError::IoFailure)?;
    if before != after {
        return Err(BufferError::ExternalConflict);
    }
    guard.armed = false;
    Ok(destination.to_path_buf())
}

/// Identity-checked owner for an editable snapshot copy.
#[derive(Debug)]
struct SnapshotGuard {
    path: PathBuf,
    file: File,
    identity: FileFingerprint,
    armed: bool,
}

impl SnapshotGuard {
    fn file(&self) -> &File {
        &self.file
    }

    fn file_mut(&mut self) -> &mut File {
        &mut self.file
    }
}

impl Drop for SnapshotGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let same = File::open(&self.path)
            .ok()
            .and_then(|file| super::mmap_win32::fingerprint_of_file(&file).ok())
            .is_some_and(|actual| same_physical_identity(&actual, &self.identity));
        if same {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// A copied read lease over one bounded portion of a file.
#[derive(Debug)]
pub struct ViewLease {
    state: Arc<Mutex<LeaseState>>,
    generation: u64,
    start: u64,
    length: u64,
}

impl ViewLease {
    /// Returns the byte range associated with this lease.
    #[must_use]
    pub const fn range(&self) -> (u64, u64) {
        (self.start, self.length)
    }
    /// Returns the source generation pinned by the lease.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

impl Drop for ViewLease {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.lock() {
            state.active = state.active.saturating_sub(1);
        }
    }
}

#[derive(Debug, Default)]
struct LeaseState {
    generation: u64,
    active: u64,
    remap_pending: bool,
}

/// Sparse line-start samples with 64-bit offsets.
#[derive(Clone, Debug, Default)]
pub struct SparseLineIndex {
    checkpoints: Vec<(u64, u64)>,
}

impl SparseLineIndex {
    /// Adds a monotonic byte and line checkpoint, replacing a duplicate byte position.
    pub fn record(&mut self, byte: u64, line: u64) {
        if let Some(last) = self.checkpoints.last_mut() {
            if byte < last.0 {
                return;
            }
            if byte == last.0 {
                *last = (byte, line);
                return;
            }
        }
        self.checkpoints.push((byte, line));
    }
    /// Returns the nearest checkpoint at or before a byte position.
    #[must_use]
    pub fn nearest_byte(&self, byte: u64) -> Option<(u64, u64)> {
        let index = self.checkpoints.partition_point(|item| item.0 <= byte);
        index
            .checked_sub(1)
            .and_then(|at| self.checkpoints.get(at).copied())
    }
    /// Returns the nearest checkpoint at or before a line number.
    #[must_use]
    pub fn nearest_line(&self, line: u64) -> Option<(u64, u64)> {
        let index = self.checkpoints.partition_point(|item| item.1 <= line);
        index
            .checked_sub(1)
            .and_then(|at| self.checkpoints.get(at).copied())
    }
}

/// Paged source manager that limits every copied read to 64 KiB through 4 MiB.
#[derive(Debug)]
pub struct PagedReadOnlyMmap {
    source: Arc<dyn BackingSource>,
    fingerprint: FileFingerprint,
    window_bytes: usize,
    state: Arc<Mutex<LeaseState>>,
    line_index: Mutex<SparseLineIndex>,
}

impl PagedReadOnlyMmap {
    /// Opens a source and initializes an empty lazy sparse line index.
    pub fn open(path: &Path) -> std::io::Result<Self> {
        let (source, fingerprint) = open_source(path)?;
        Ok(Self::from_source(source, fingerprint))
    }

    /// Wraps a synthetic or custom source for deterministic large-offset tests.
    #[must_use]
    pub fn from_source(source: Arc<dyn BackingSource>, fingerprint: FileFingerprint) -> Self {
        Self {
            source,
            fingerprint,
            window_bytes: 1024 * 1024,
            state: Arc::new(Mutex::new(LeaseState::default())),
            line_index: Mutex::new(SparseLineIndex::default()),
        }
    }

    /// Returns the file fingerprint captured when the source was opened.
    #[must_use]
    pub const fn fingerprint(&self) -> FileFingerprint {
        self.fingerprint
    }

    /// Returns the virtual source length without narrowing to `usize`.
    #[must_use]
    pub fn len(&self) -> u64 {
        self.source.len()
    }

    /// Returns `true` when the source has no bytes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Acquires a bounded read lease or reports that a remap is pending.
    pub fn lease(&self, start: u64, length: u64) -> Result<ViewLease, BufferError> {
        if start.checked_add(length).is_none_or(|end| end > self.len()) {
            return Err(BufferError::SelectionOutOfBounds {
                offset: crate::ByteOffset(start.saturating_add(length)),
                doc_len: crate::ByteOffset(self.len()),
            });
        }
        if length > self.window_bytes as u64 {
            return Err(BufferError::IoFailure);
        }
        let mut state = self.state.lock().map_err(|_| BufferError::IoFailure)?;
        if state.remap_pending {
            return Err(BufferError::IoFailure);
        }
        state.active += 1;
        Ok(ViewLease {
            state: Arc::clone(&self.state),
            generation: state.generation,
            start,
            length,
        })
    }

    /// Copies a range through bounded sliding windows into caller-owned storage.
    pub fn read_copy(&self, start: u64, length: u64) -> Result<Vec<u8>, BufferError> {
        if start.checked_add(length).is_none_or(|end| end > self.len()) {
            return Err(BufferError::SelectionOutOfBounds {
                offset: crate::ByteOffset(start.saturating_add(length)),
                doc_len: crate::ByteOffset(self.len()),
            });
        }
        let capacity = usize::try_from(length).map_err(|_| BufferError::OffsetOverflow)?;
        let mut output = Vec::with_capacity(capacity);
        let mut cursor = start;
        while cursor < start + length {
            let amount = (start + length - cursor).min(self.window_bytes as u64);
            let _lease = self.lease(cursor, amount)?;
            let old_len = output.len();
            let new_len = old_len + amount as usize;
            output.resize(new_len, 0);
            let mut read = 0;
            while read < amount as usize {
                let count = self
                    .source
                    .read_at(cursor + read as u64, &mut output[old_len + read..new_len])
                    .map_err(|_| BufferError::IoFailure)?;
                if count == 0 {
                    return Err(BufferError::IoFailure);
                }
                read += count;
            }
            cursor += amount;
        }
        Ok(output)
    }

    /// Marks remapping pending while a target file is replaced.
    pub fn set_remap_pending(&self, pending: bool) -> Result<(), BufferError> {
        let mut state = self.state.lock().map_err(|_| BufferError::IoFailure)?;
        if !pending {
            state.generation = state.generation.saturating_add(1);
        }
        state.remap_pending = pending;
        Ok(())
    }

    /// Records a lazy 64 KiB line-index sample.
    pub fn record_line_checkpoint(&self, byte: u64, line: u64) -> Result<(), BufferError> {
        self.line_index
            .lock()
            .map_err(|_| BufferError::IoFailure)?
            .record(byte, line);
        Ok(())
    }

    /// Returns a copy of the current sparse line index.
    pub fn line_index(&self) -> Result<SparseLineIndex, BufferError> {
        self.line_index
            .lock()
            .map(|index| index.clone())
            .map_err(|_| BufferError::IoFailure)
    }
}

impl BackingSource for PagedReadOnlyMmap {
    fn len(&self) -> u64 {
        self.source.len()
    }
    fn read_at(&self, offset: u64, destination: &mut [u8]) -> std::io::Result<usize> {
        if offset >= self.len() || destination.is_empty() {
            return Ok(0);
        }
        let amount = destination
            .len()
            .min(self.window_bytes)
            .min((self.len() - offset) as usize);
        let copied = self
            .read_copy(offset, amount as u64)
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        destination[..copied.len()].copy_from_slice(&copied);
        Ok(copied.len())
    }
    fn summarize(&self, start: u64, end: u64) -> std::io::Result<PieceSummary> {
        self.source.summarize(start, end)
    }
    fn is_boundary(&self, offset: u64) -> std::io::Result<bool> {
        self.source.is_boundary(offset)
    }
    fn consistency_policy(&self) -> SourceConsistencyPolicy {
        self.source.consistency_policy()
    }
    fn progressive_index(&self) -> Option<Arc<ProgressiveSparseIndex>> {
        self.source.progressive_index()
    }
}
