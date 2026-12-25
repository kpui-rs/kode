// @author kongweiguang
#![deny(unsafe_code)]

//! Save error classification and bounded transient-lock retry backoff (`50/150/400ms`).

use std::io::{self, ErrorKind};
use std::time::Duration;

use crate::buffer::mmap_paged::is_target_mismatch_error;

/// Mandatory retry backoff schedule (ms) for transient sharing/AV file locks.
pub const SAVE_RETRY_BACKOFF_MS: [u64; 3] = [50, 150, 400];

/// Classified save I/O failure used by the UI for retry vs. escalation prompts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SaveFailureKind {
    /// Transient sharing or lock violation eligible for automatic backoff retry.
    TransientLock,
    /// Target file is read-only or requires elevated permissions (`Save As` / UAC).
    ReadOnlyOrPermissionDenied,
    /// Storage volume ran out of space.
    DiskFull,
    /// Disk identity changed concurrently before publication.
    ExternalConflict,
    /// Unclassified I/O failure.
    Other,
}

/// Classifies a save I/O error without relying on localized error message text.
#[must_use]
pub fn classify_save_io_error(error: &io::Error) -> SaveFailureKind {
    if is_target_mismatch_error(error) {
        return SaveFailureKind::ExternalConflict;
    }
    if let Some(code) = error.raw_os_error() {
        match code {
            // Windows ERROR_SHARING_VIOLATION (32) and ERROR_LOCK_VIOLATION (33).
            32 | 33 => return SaveFailureKind::TransientLock,
            // Windows ERROR_ACCESS_DENIED (5) and ERROR_WRITE_PROTECT (19).
            5 | 19 => return SaveFailureKind::ReadOnlyOrPermissionDenied,
            // Windows ERROR_HANDLE_DISK_FULL (39) and ERROR_DISK_FULL (112).
            39 | 112 => return SaveFailureKind::DiskFull,
            _ => {}
        }
    }
    match error.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ResourceBusy => {
            SaveFailureKind::TransientLock
        }
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
            SaveFailureKind::ReadOnlyOrPermissionDenied
        }
        ErrorKind::StorageFull => SaveFailureKind::DiskFull,
        _ => SaveFailureKind::Other,
    }
}

/// Executes `op` and retries strictly transient lock errors with `[50, 150, 400]ms` backoff.
///
/// Accepts an injectable sleep callback so unit tests verify the schedule deterministically.
pub fn retry_transient_save<T, F, S>(mut op: F, mut sleep: S) -> io::Result<T>
where
    F: FnMut() -> io::Result<T>,
    S: FnMut(Duration),
{
    let mut attempt = 0_usize;
    loop {
        match op() {
            Ok(value) => return Ok(value),
            Err(error)
                if classify_save_io_error(&error) == SaveFailureKind::TransientLock
                    && attempt < SAVE_RETRY_BACKOFF_MS.len() =>
            {
                sleep(Duration::from_millis(SAVE_RETRY_BACKOFF_MS[attempt]));
                attempt += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

/// Convenience wrapper using `std::thread::sleep` for production save paths.
pub(crate) fn retry_transient_with_thread_sleep<T, F>(op: F) -> io::Result<T>
where
    F: FnMut() -> io::Result<T>,
{
    retry_transient_save(op, std::thread::sleep)
}
