// @author kongweiguang
#![deny(unsafe_code)]

//! Structured recovery failures and conversions at the stream boundary.

use std::fmt;
use std::io;
use std::path::PathBuf;

pub(crate) use super::super::journal::CheckpointPhase;
use super::super::manifest::{ManifestWriteError, ManifestWritePhase};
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
    /// Interior corruption requires manual recovery and preserves the artifact.
    ManualRecoveryRequired {
        /// Preserved journal artifact.
        artifact: PathBuf,
        /// Last fully committed prefix boundary.
        valid_prefix_end: u64,
        /// First corrupt byte offset.
        corrupt_offset: u64,
    },
    /// The disk no longer matches the fingerprint captured at document open.
    BaselineMismatch,
    /// A checkpoint publication phase requires exact retry before dependent appends.
    CheckpointDegraded(CheckpointPhase),
    /// Manifest replacement was not confirmed; the old manifest remains authoritative.
    ManifestPrePublish(io::Error),
    /// Manifest replacement occurred but directory durability is unconfirmed.
    ManifestDurabilityUncertain,
    /// Manifest replacement is durable but backup retirement failed.
    ManifestBackupCleanup(io::Error),
    /// A complete operation may have reached storage and requires exact retry.
    DurabilityUncertain,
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
            Self::ManualRecoveryRequired {
                artifact,
                valid_prefix_end,
                corrupt_offset,
            } => write!(
                formatter,
                "manual recovery is required for {} at {corrupt_offset} after {valid_prefix_end}",
                artifact.display()
            ),
            Self::CheckpointDegraded(phase) => {
                write!(
                    formatter,
                    "checkpoint publication requires retry during {phase:?}"
                )
            }
            Self::ManifestPrePublish(error) => error.fmt(formatter),
            Self::ManifestDurabilityUncertain => {
                formatter.write_str("manifest replacement durability is uncertain")
            }
            Self::ManifestBackupCleanup(error) => error.fmt(formatter),
            Self::DurabilityUncertain => {
                formatter.write_str("operation durability is uncertain; exact retry is required")
            }
            Self::BaselineMismatch => {
                formatter.write_str("disk changed after the document open baseline was captured")
            }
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
            Self::Io(error)
            | Self::ManifestPrePublish(error)
            | Self::ManifestBackupCleanup(error) => Some(error),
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

impl From<ManifestWriteError> for RecoveryError {
    fn from(error: ManifestWriteError) -> Self {
        let ManifestWriteError { phase, source } = error;
        match phase {
            ManifestWritePhase::BeforeReplace => Self::ManifestPrePublish(source),
            ManifestWritePhase::AfterReplaceBeforeDirSync => Self::ManifestDurabilityUncertain,
            ManifestWritePhase::BackupCleanup => Self::ManifestBackupCleanup(source),
        }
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
