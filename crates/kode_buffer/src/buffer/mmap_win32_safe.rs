// @author kongweiguang
#![deny(unsafe_code)]

//! Pure-safe read policy, source trait forwarding, and identity capture for the Win32 adapter.

use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::{Arc, TryLockError};
use std::thread;

use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;

use super::mmap_win32::NativeFile;
use crate::PieceSummary;
use crate::buffer::index::{MAX_POSITIONAL_READ_BYTES, ProgressiveSparseIndex};
use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::source::{
    BackingSource, ReadCancellation, ReadClass, SourceConsistencyPolicy, summarize_source,
};

impl NativeFile {
    /// Opens a stable handle or falls back to live read-only on sharing violation.
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        match Self::open_with_policy(path, SourceConsistencyPolicy::StableHandle) {
            Ok(source) => Ok(source),
            Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => {
                Self::open_with_policy(path, SourceConsistencyPolicy::LiveReadOnly)
            }
            Err(error) => Err(error),
        }
    }

    /// Selects a reserved slot and waits for its prior request to finish before reuse.
    fn read_with_class(
        &self,
        offset: u64,
        destination: &mut [u8],
        class: ReadClass,
        cancellation: Option<&ReadCancellation>,
    ) -> io::Result<usize> {
        if offset >= self.length || destination.is_empty() {
            return Ok(0);
        }
        if cancellation.is_some_and(ReadCancellation::is_cancelled) {
            return Err(io::Error::new(
                ErrorKind::Interrupted,
                "positional read cancelled",
            ));
        }
        let candidates: [usize; 2] = match class {
            ReadClass::Background => [0, 1],
            ReadClass::Interactive => [2, 3],
        };
        loop {
            for index in candidates {
                let slot = &self.slots[index];
                match slot.state.try_lock() {
                    Ok(state) => {
                        return self.read_in_slot(slot, state, offset, destination, cancellation);
                    }
                    Err(TryLockError::Poisoned(_)) => {
                        return Err(io::Error::other("overlapped read slot poisoned"));
                    }
                    Err(TryLockError::WouldBlock) => {}
                }
            }
            thread::yield_now();
        }
    }
}

impl BackingSource for NativeFile {
    /// Returns the stable file length captured at open time.
    fn len(&self) -> u64 {
        self.length
    }

    /// Copies at most one 256 KiB interactive positional read.
    fn read_at(&self, offset: u64, destination: &mut [u8]) -> io::Result<usize> {
        self.read_with_class(offset, destination, ReadClass::Interactive, None)
    }

    /// Copies a bounded positional range using the requested slot reservation.
    fn read_at_with_class(
        &self,
        offset: u64,
        destination: &mut [u8],
        class: ReadClass,
    ) -> io::Result<usize> {
        self.read_with_class(offset, destination, class, None)
    }

    /// Copies a bounded range and drains cancelled I/O before returning its buffer.
    fn read_at_cancellable(
        &self,
        offset: u64,
        destination: &mut [u8],
        class: ReadClass,
        cancellation: &ReadCancellation,
    ) -> io::Result<usize> {
        self.read_with_class(offset, destination, class, Some(cancellation))
    }

    /// Returns an exact summary, a bounded local summary, or an index-pending placeholder.
    fn summarize(&self, start: u64, end: u64) -> io::Result<PieceSummary> {
        if start > end || end > self.length {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "summary range out of bounds",
            ));
        }
        if let Some(summary) = self
            .index
            .as_ref()
            .and_then(|index| index.summary_if_ready(start, end))
        {
            return Ok(summary);
        }
        if end - start > MAX_POSITIONAL_READ_BYTES as u64 && self.index.is_some() {
            return Ok(PieceSummary::pending(end - start));
        }
        summarize_source(self, start, end)
    }

    /// Checks the UTF-8 continuation-byte boundary at one source offset.
    fn is_boundary(&self, offset: u64) -> io::Result<bool> {
        if offset > self.length {
            return Ok(false);
        }
        if offset == 0 || offset == self.length {
            return Ok(true);
        }
        let mut byte = [0_u8; 1];
        if self.read_at(offset, &mut byte)? == 0 {
            return Ok(false);
        }
        Ok(byte[0] & 0b1100_0000 != 0b1000_0000)
    }

    /// Returns the consistency mode captured when the handle was opened.
    fn consistency_policy(&self) -> SourceConsistencyPolicy {
        self.policy
    }

    /// Returns the progressive index attached to this file source.
    fn progressive_index(&self) -> Option<Arc<ProgressiveSparseIndex>> {
        self.index.as_ref().map(Arc::clone)
    }
}

/// Returns a file identity by opening and querying a read-only source.
pub(crate) fn fingerprint(path: &Path) -> io::Result<FileFingerprint> {
    let metadata = std::fs::metadata(path)?;
    if metadata.len() < crate::MMAP_STRATEGY_THRESHOLD_BYTES {
        let last_write_time = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |duration| duration.as_nanos() as u64);
        return Ok(FileFingerprint {
            volume_serial: 0,
            file_index: 0,
            file_size: metadata.len(),
            last_write_time,
        });
    }
    Ok(NativeFile::open(path)?.fingerprint())
}
