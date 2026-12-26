// @author kongweiguang

//! Recoverable process, snapshot, and index-publication failures.

use std::path::PathBuf;

use crate::{DocumentRevision, HunkId, RepositoryRevision};

use super::isolation::{GitConfigBlockReason, GitOpKind};

/// Structured failures returned by the real Git adapter and its hunk transactions.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitError {
    /// The Git executable could not be started.
    GitUnavailable { message: String },
    /// A Git command rejected the requested operation.
    CommandFailed {
        command: &'static str,
        status: Option<i32>,
        stderr: String,
    },
    /// A repository configuration policy rejected the requested operation.
    RepositoryConfigBlocked {
        /// Operation class that was denied.
        op_kind: GitOpKind,
        /// Policy reason suitable for structured UI handling.
        reason: GitConfigBlockReason,
        /// Restricted repository directives supporting the decision.
        findings: Vec<crate::config_audit::GitConfigFinding>,
    },
    /// A Git command returned output that violated its documented machine format.
    InvalidGitOutput { command: &'static str },
    /// A Git command produced more output than the configured safety bound.
    OutputTooLarge {
        command: &'static str,
        stream: &'static str,
        limit: u64,
        status: Option<i32>,
        stderr: String,
    },
    /// The starting directory is outside a Git worktree.
    NotRepository,
    /// The requested repository path is absolute, empty, or escapes the worktree.
    InvalidPath,
    /// Git reported an object format the adapter does not support.
    UnsupportedObjectFormat { format: String },
    /// A path has a mode that text hunk transactions cannot safely edit.
    UnsupportedFileMode { mode: u32 },
    /// The target blob is binary or cannot be decoded as UTF-8 text.
    BinaryFile,
    /// The staged blob exceeds the adapter's bounded text-diff input size.
    BlobTooLarge { size: u64, limit: u64 },
    /// The selected hunk does not belong to the supplied Git diff snapshot.
    MissingHunk { hunk: HunkId },
    /// The hunk identity does not match the repository snapshot identity.
    HunkIdentityMismatch { expected: HunkId, actual: HunkId },
    /// The hunk came from a worktree diff where an unstage diff is required, or vice versa.
    WrongSnapshotKind,
    /// A live repository or index change invalidated the captured snapshot.
    StaleRepositoryRevision {
        expected: RepositoryRevision,
        actual: RepositoryRevision,
    },
    /// The document changed after the hunk was computed.
    StaleDocumentRevision {
        expected: DocumentRevision,
        actual: DocumentRevision,
    },
    /// The hunk context no longer matches the canonical staged blob.
    Conflict { hunk: HunkId },
    /// The repository index is locked by another Git process.
    ActiveIndexLock { path: PathBuf },
    /// The platform reported an ambiguous publish outcome requiring explicit recovery.
    RecoveryRequired { index: PathBuf, detail: String },
    /// A repository revision counter reached its terminal value.
    RevisionExhausted,
    /// A filesystem operation failed.
    Io {
        operation: &'static str,
        path: PathBuf,
        message: String,
    },
}

impl GitError {
    /// Reports whether refreshing the repository snapshot can make the operation retryable.
    #[must_use]
    pub const fn has_refresh_action(&self) -> bool {
        matches!(
            self,
            Self::StaleRepositoryRevision { .. }
                | Self::StaleDocumentRevision { .. }
                | Self::Conflict { .. }
                | Self::ActiveIndexLock { .. }
        )
    }
}

impl std::fmt::Display for GitError {
    /// Keeps error formatting split by ownership boundary to preserve a readable implementation.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::GitUnavailable { .. }
            | Self::CommandFailed { .. }
            | Self::RepositoryConfigBlocked { .. }
            | Self::InvalidGitOutput { .. }
            | Self::OutputTooLarge { .. }
            | Self::NotRepository
            | Self::InvalidPath
            | Self::UnsupportedObjectFormat { .. }
            | Self::UnsupportedFileMode { .. }
            | Self::BinaryFile
            | Self::BlobTooLarge { .. } => fmt_git_input_error(self, formatter),
            Self::MissingHunk { .. }
            | Self::HunkIdentityMismatch { .. }
            | Self::WrongSnapshotKind
            | Self::StaleRepositoryRevision { .. }
            | Self::StaleDocumentRevision { .. }
            | Self::Conflict { .. } => fmt_snapshot_error(self, formatter),
            Self::ActiveIndexLock { .. }
            | Self::RecoveryRequired { .. }
            | Self::RevisionExhausted
            | Self::Io { .. } => fmt_publish_error(self, formatter),
        }
    }
}

/// Formats process, path, object-format, and input-size errors.
fn fmt_git_input_error(
    error: &GitError,
    formatter: &mut std::fmt::Formatter<'_>,
) -> std::fmt::Result {
    match error {
        GitError::GitUnavailable { message } => {
            write!(formatter, "Git could not be started: {message}")
        }
        GitError::CommandFailed {
            command,
            status,
            stderr,
        } => write!(
            formatter,
            "Git command {command} failed with status {status:?}: {stderr}"
        ),
        GitError::RepositoryConfigBlocked { reason, .. } => {
            write!(formatter, "Git operation blocked: {reason}")
        }
        GitError::InvalidGitOutput { command } => {
            write!(
                formatter,
                "Git command {command} returned invalid machine output"
            )
        }
        GitError::OutputTooLarge {
            command,
            stream,
            limit,
            status,
            stderr,
        } => {
            if stderr.is_empty() {
                write!(
                    formatter,
                    "Git command {command} {stream} exceeded limit of {limit} bytes (status {status:?})"
                )
            } else {
                write!(
                    formatter,
                    "Git command {command} {stream} exceeded limit of {limit} bytes (status {status:?}): {stderr}"
                )
            }
        }
        GitError::NotRepository => formatter.write_str("path is not inside a Git worktree"),
        GitError::InvalidPath => {
            formatter.write_str("path must be a non-empty worktree-relative path")
        }
        GitError::UnsupportedObjectFormat { format } => {
            write!(formatter, "unsupported Git object format {format}")
        }
        GitError::UnsupportedFileMode { mode } => {
            write!(
                formatter,
                "file mode {mode:06o} cannot be edited as a text hunk"
            )
        }
        GitError::BinaryFile => {
            formatter.write_str("binary or non-UTF-8 blob cannot be edited as a text hunk")
        }
        GitError::BlobTooLarge { size, limit } => {
            write!(
                formatter,
                "staged blob size {size} exceeds diff limit {limit}"
            )
        }
        _ => formatter.write_str("invalid Git input error"),
    }
}

/// Formats hunk identity and optimistic concurrency failures.
fn fmt_snapshot_error(
    error: &GitError,
    formatter: &mut std::fmt::Formatter<'_>,
) -> std::fmt::Result {
    match error {
        GitError::MissingHunk { hunk } => {
            write!(formatter, "diff hunk {} is not present", hunk.raw())
        }
        GitError::HunkIdentityMismatch { expected, actual } => write!(
            formatter,
            "transaction hunk {} does not match snapshot hunk {}",
            expected.raw(),
            actual.raw()
        ),
        GitError::WrongSnapshotKind => {
            formatter.write_str("transaction direction does not match the diff snapshot")
        }
        GitError::StaleRepositoryRevision { expected, actual } => write!(
            formatter,
            "stale repository revision {} (current revision is {})",
            expected.raw(),
            actual.raw()
        ),
        GitError::StaleDocumentRevision { expected, actual } => write!(
            formatter,
            "stale document revision {} (current revision is {})",
            expected.raw(),
            actual.raw()
        ),
        GitError::Conflict { hunk } => {
            write!(
                formatter,
                "hunk {} conflicts with the current Git index",
                hunk.raw()
            )
        }
        _ => formatter.write_str("stale Git snapshot"),
    }
}

/// Formats lock ownership, recovery, revision exhaustion, and filesystem errors.
fn fmt_publish_error(
    error: &GitError,
    formatter: &mut std::fmt::Formatter<'_>,
) -> std::fmt::Result {
    match error {
        GitError::ActiveIndexLock { path } => {
            write!(
                formatter,
                "Git index lock is already held at {}",
                path.display()
            )
        }
        GitError::RecoveryRequired { index, detail } => write!(
            formatter,
            "index publish at {} requires recovery: {detail}",
            index.display()
        ),
        GitError::RevisionExhausted => {
            formatter.write_str("repository revision counter is exhausted")
        }
        GitError::Io {
            operation,
            path,
            message,
        } => {
            write!(
                formatter,
                "{operation} {} failed: {message}",
                path.display()
            )
        }
        _ => formatter.write_str("Git index publication failed"),
    }
}

impl std::error::Error for GitError {}
