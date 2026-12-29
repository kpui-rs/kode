// @author kongweiguang
#![deny(unsafe_code)]

//! Facade for atomic save jobs, external change detection with append fast-path,
//! encoding/line-ending round-trip codecs, and advisory backup-directory locks.

mod backup_lock;
mod disk_sync;
mod encoding;
#[cfg(test)]
mod tests;

use std::fmt;
use std::io;

pub use backup_lock::BackupDirLock;
pub use disk_sync::{
    DiskStamp, ExternalReloadKind, SaveJobResult, check_external_change, save_atomic,
    stamp_file_bytes, stamp_file_streaming, stamp_reader_streaming,
};
pub use encoding::{EncodingSpec, decode_bytes, detect_encoding, detect_line_ending, encode_text};

/// Error returned by atomic save, reload, encoding conversion, or backup-lock operations.
#[derive(Debug)]
pub enum SaveReloadError {
    /// Underlying filesystem error.
    Io(io::Error),
    /// Supplied bytes are malformed for the requested encoding (e.g. odd-length UTF-16).
    InvalidEncoding(&'static str),
    /// Another live instance holds the backup directory advisory lock.
    BackupLockContended,
    /// Target path has no parent directory or file name component.
    InvalidPath,
}

impl fmt::Display for SaveReloadError {
    /// Formats a concise diagnostic message for logs and recovery dialogs.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(formatter, "io error: {err}"),
            Self::InvalidEncoding(msg) => write!(formatter, "invalid encoding: {msg}"),
            Self::BackupLockContended => formatter.write_str("backup directory lock is held"),
            Self::InvalidPath => formatter.write_str("invalid save target path"),
        }
    }
}

impl std::error::Error for SaveReloadError {}

impl From<io::Error> for SaveReloadError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}
