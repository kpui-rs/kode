// @author kongweiguang

//! Public operation contracts and the narrow fault-injection boundary.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kpui::TrashOutcome;

use super::super::identity::{FileKind, TargetIdentitySnapshot};
use super::path::PathValidationError;

/// Kind of leaf produced by a nested create operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CreateKind {
    /// Create an empty regular file with create-new semantics.
    File,
    /// Create one real directory.
    Directory,
}

/// Dirty-document choice presented before Explorer deletion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DirtyDocumentDelete {
    /// Save the buffer to a different location before deleting the original.
    SaveAsElsewhereThenDelete,
    /// Save the buffer, then move the original to Trash.
    SaveThenTrash,
    /// Discard unsaved changes and delete the original.
    DiscardAndDelete,
    /// Keep the document and abort the deletion.
    Cancel,
}

/// Explicit authorization for irreversible deletion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PermanentDeleteConfirmation {
    confirmed: bool,
}

impl PermanentDeleteConfirmation {
    /// Creates an explicit confirmation value; `false` never authorizes deletion.
    #[must_use]
    pub const fn new(confirmed: bool) -> Self {
        Self { confirmed }
    }

    /// Returns whether irreversible deletion was explicitly confirmed.
    #[must_use]
    pub const fn is_confirmed(self) -> bool {
        self.confirmed
    }
}

/// Destructive deletion strategy selected by the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DeleteMode {
    /// Use the native Trash primitive and never fall back to permanent deletion.
    Trash,
    /// Permanently delete only with explicit confirmation and identity re-verification.
    Permanent(PermanentDeleteConfirmation),
}

/// One path and the identity captured before its confirmation dialog.
#[derive(Clone, Debug)]
pub struct DeleteTarget {
    relative_path: PathBuf,
    expected: TargetIdentitySnapshot,
}

impl DeleteTarget {
    /// Binds a workspace-relative path to its pre-confirmation identity snapshot.
    #[must_use]
    pub fn new(relative_path: PathBuf, expected: TargetIdentitySnapshot) -> Self {
        Self {
            relative_path,
            expected,
        }
    }

    /// Returns the workspace-relative native path.
    #[must_use]
    pub fn relative_path(&self) -> &Path {
        &self.relative_path
    }

    /// Returns the identity that must still match immediately before deletion.
    #[must_use]
    pub const fn expected(&self) -> &TargetIdentitySnapshot {
        &self.expected
    }
}

/// Result of one successful deletion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteOutcome {
    path: PathBuf,
    permanently_deleted: bool,
}

impl DeleteOutcome {
    /// Creates a deletion result with an explicit durability disposition.
    #[must_use]
    pub(crate) fn new(path: PathBuf, permanently_deleted: bool) -> Self {
        Self {
            path,
            permanently_deleted,
        }
    }

    /// Returns the absolute native path that was deleted.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns `true` only for confirmed permanent deletion, never for Trash.
    #[must_use]
    pub const fn is_permanently_deleted(&self) -> bool {
        self.permanently_deleted
    }
}

/// Successful rename result; Git badges must be recomputed rather than inherited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameOutcome {
    old_path: PathBuf,
    new_path: PathBuf,
    git_status_invalidated: bool,
}

impl RenameOutcome {
    /// Creates a successful rename result with mandatory Git invalidation.
    #[must_use]
    pub(crate) fn new(old_path: PathBuf, new_path: PathBuf) -> Self {
        Self {
            old_path,
            new_path,
            git_status_invalidated: true,
        }
    }

    /// Returns the previous absolute native path.
    #[must_use]
    pub fn old_path(&self) -> &Path {
        &self.old_path
    }

    /// Returns the new absolute native path.
    #[must_use]
    pub fn new_path(&self) -> &Path {
        &self.new_path
    }

    /// Always returns `true`, preventing stale Git badge inheritance.
    #[must_use]
    pub const fn git_status_invalidated(&self) -> bool {
        self.git_status_invalidated
    }
}

/// Operation associated with an underlying I/O failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileOperation {
    /// Nested create or parent creation.
    Create,
    /// Native or staged rename.
    Rename,
    /// Trash or permanent deletion.
    Delete,
    /// Recursive copy or content verification.
    Copy,
    /// Cross-volume publication or source retention.
    Move,
    /// Identity capture or verification.
    Identity,
}

/// Explicit recovery state for an operation that cannot safely roll back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryState {
    operation: FileOperation,
    paths: Vec<PathBuf>,
    message: String,
}

impl RecoveryState {
    /// Creates a recovery record containing every artifact that must be preserved.
    #[must_use]
    pub(crate) fn new(
        operation: FileOperation,
        paths: Vec<PathBuf>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            operation,
            paths,
            message: message.into(),
        }
    }

    /// Returns the operation that needs explicit reconciliation.
    #[must_use]
    pub const fn operation(&self) -> FileOperation {
        self.operation
    }

    /// Returns all artifact paths involved in the uncertain state.
    #[must_use]
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    /// Returns a display-ready recovery explanation.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Typed failure returned before or during a workspace file operation.
#[derive(Debug)]
#[non_exhaustive]
pub enum FileOpError {
    /// Native path validation rejected the requested operation.
    InvalidPath(PathValidationError),
    /// Workspace root, Git metadata, or active recovery data is protected.
    ProtectedPath(PathBuf),
    /// A create-new or no-overwrite destination already exists.
    AlreadyExists(PathBuf),
    /// Permanent deletion lacked explicit confirmation.
    ConfirmationRequired,
    /// The dirty-document policy cancelled the operation.
    OperationCancelled,
    /// Final identity re-verification failed.
    IdentityChanged(PathBuf),
    /// Native Trash returned a non-success outcome; no permanent fallback is allowed.
    TrashFailed {
        /// Target submitted to Trash.
        path: PathBuf,
        /// Exact native Trash outcome.
        outcome: TrashOutcome,
    },
    /// Secure temporary-name entropy was unavailable.
    EntropyUnavailable(String),
    /// A recursive copy detected a physical or canonical directory cycle.
    CopyCycle(PathBuf),
    /// Recursive work exceeded its explicit depth bound.
    DepthLimitExceeded(PathBuf),
    /// The host cannot preserve a requested native entry kind safely.
    Unsupported(String),
    /// An operation failed at a typed filesystem boundary.
    Io {
        /// Operation being attempted.
        operation: FileOperation,
        /// Native path associated with the failure.
        path: PathBuf,
        /// Underlying OS error.
        source: io::Error,
    },
    /// Step two of a case-only rename failed and step one was rolled back.
    RenameRolledBack {
        /// Requested original path, restored by rollback.
        old_path: PathBuf,
        /// Requested destination that was not published.
        new_path: PathBuf,
        /// Step-two failure that triggered rollback.
        source: io::Error,
    },
    /// Artifacts were preserved but explicit recovery is required.
    RecoveryRequired(RecoveryState),
}

impl FileOpError {
    /// Wraps an OS error with its operation and native path.
    #[must_use]
    pub(crate) fn io(operation: FileOperation, path: &Path, source: io::Error) -> Self {
        Self::Io {
            operation,
            path: path.to_path_buf(),
            source,
        }
    }
}

impl fmt::Display for FileOpError {
    /// Formats failures without using lossy paths for any operational decision.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPath(error) => error.fmt(formatter),
            Self::ProtectedPath(path) => write!(formatter, "protected path: {}", path.display()),
            Self::AlreadyExists(path) => {
                write!(formatter, "path already exists: {}", path.display())
            }
            Self::ConfirmationRequired => {
                formatter.write_str("permanent deletion requires confirmation")
            }
            Self::OperationCancelled => formatter.write_str("file operation was cancelled"),
            Self::IdentityChanged(path) => {
                write!(formatter, "identity changed: {}", path.display())
            }
            Self::TrashFailed { path, outcome } => {
                write!(formatter, "trash failed for {}: {outcome}", path.display())
            }
            Self::EntropyUnavailable(message) => {
                write!(formatter, "entropy unavailable: {message}")
            }
            Self::CopyCycle(path) => write!(formatter, "copy cycle detected: {}", path.display()),
            Self::DepthLimitExceeded(path) => {
                write!(formatter, "copy depth limit exceeded: {}", path.display())
            }
            Self::Unsupported(message) => formatter.write_str(message),
            Self::Io {
                operation,
                path,
                source,
            } => write!(
                formatter,
                "{operation:?} failed for {}: {source}",
                path.display()
            ),
            Self::RenameRolledBack {
                old_path,
                new_path,
                source,
            } => write!(
                formatter,
                "rename to {} failed and {} was restored: {source}",
                new_path.display(),
                old_path.display()
            ),
            Self::RecoveryRequired(state) => formatter.write_str(&state.message),
        }
    }
}

impl std::error::Error for FileOpError {
    /// Exposes wrapped OS, validation, and Trash errors.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidPath(error) => Some(error),
            Self::TrashFailed { outcome, .. } => Some(outcome),
            Self::Io { source, .. } | Self::RenameRolledBack { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<PathValidationError> for FileOpError {
    /// Preserves structured path rejection reasons.
    fn from(error: PathValidationError) -> Self {
        Self::InvalidPath(error)
    }
}

/// Narrow interception point for deterministic failure tests and host auditing.
pub trait FileOpInterceptor: fmt::Debug + Send + Sync + 'static {
    /// Runs immediately before a create-new leaf operation.
    fn before_create(&self, _path: &Path, _kind: CreateKind) -> io::Result<()> {
        Ok(())
    }

    /// Runs immediately before every native rename, including rollback attempts.
    fn before_rename(&self, _from: &Path, _to: &Path) -> io::Result<()> {
        Ok(())
    }

    /// Runs immediately before a file, link, or empty-directory removal.
    fn before_remove(&self, _path: &Path, _kind: FileKind) -> io::Result<()> {
        Ok(())
    }

    /// Overrides native Trash only when a host or test supplies an explicit outcome.
    fn trash(&self, _path: &Path) -> Option<TrashOutcome> {
        None
    }

    /// Supplies recovery entropy; the default uses the WP-C1 OS random primitive.
    fn recovery_entropy(&self) -> Result<[u8; 16], FileOpError> {
        crate::services::os::generate_recovery_entropy()
            .map_err(|error| FileOpError::EntropyUnavailable(error.to_string()))
    }
}

/// Shared default interceptor that performs no fault injection.
#[derive(Debug, Default)]
pub struct NoopFileOpInterceptor;

impl FileOpInterceptor for NoopFileOpInterceptor {}

/// Type alias keeping lifecycle construction signatures readable.
pub type SharedFileOpInterceptor = Arc<dyn FileOpInterceptor>;
