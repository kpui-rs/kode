// @author kongweiguang
#![deny(unsafe_code)]

//! Structured recovery failures and conversions at the stream boundary.

use std::fmt;
use std::io;
use std::path::PathBuf;

use super::super::worker::RecoveryQueueError;

/// Typed failure returned without modifying a contended or ambiguous stream.
#[derive(Debug)]
#[non_exhaustive]
pub enum RecoveryError {
    /// The operating system reported a storage or lock failure.
    Io(io::Error),
    /// Another live process owns this stream.
    StreamLocked(PathBuf),
    /// A KODEJ02 journal requires explicit user confirmation.
    LegacyV2ConfirmationRequired(PathBuf),
    /// The caller supplied a different identity for an existing manifest.
    IdentityMismatch,
    /// The requested transition would violate the manifest generation contract.
    InvalidState(String),
    /// An explicit discard barrier suppresses this operation.
    Discarded,
    /// Disk identity is ambiguous and requires explicit recovery.
    RecoveryRequired,
    /// The asynchronous recovery queue rejected a publication barrier.
    Queue(RecoveryQueueError),
}

impl fmt::Display for RecoveryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::StreamLocked(path) => {
                write!(formatter, "recovery stream is locked: {}", path.display())
            }
            Self::LegacyV2ConfirmationRequired(path) => write!(
                formatter,
                "legacy KODEJ02 recovery requires confirmation: {}",
                path.display()
            ),
            Self::IdentityMismatch => {
                formatter.write_str("recovery identity does not match the manifest")
            }
            Self::InvalidState(message) => formatter.write_str(message),
            Self::Discarded => formatter.write_str("recovery stream has a durable discard barrier"),
            Self::RecoveryRequired => {
                formatter.write_str("disk and recovery identities are ambiguous")
            }
            Self::Queue(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for RecoveryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Queue(error) => Some(error),
            _ => None,
        }
    }
}

impl From<RecoveryQueueError> for RecoveryError {
    fn from(error: RecoveryQueueError) -> Self {
        Self::Queue(error)
    }
}

impl From<io::Error> for RecoveryError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::WouldBlock {
            Self::StreamLocked(PathBuf::new())
        } else {
            Self::Io(error)
        }
    }
}

/// Result alias for recovery coordination operations.
pub type RecoveryResult<T> = Result<T, RecoveryError>;
