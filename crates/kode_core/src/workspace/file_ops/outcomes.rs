// @author kongweiguang

//! Immutable copy and move outcomes, including explicit source retention.

use std::path::{Path, PathBuf};

/// Successful copy result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyOutcome {
    source_path: PathBuf,
    destination_path: PathBuf,
}

impl CopyOutcome {
    /// Creates a copy result after content verification completes.
    #[must_use]
    pub(crate) fn new(source_path: PathBuf, destination_path: PathBuf) -> Self {
        Self {
            source_path,
            destination_path,
        }
    }

    /// Returns the absolute source path.
    #[must_use]
    pub fn source_path(&self) -> &Path {
        &self.source_path
    }

    /// Returns the absolute destination path.
    #[must_use]
    pub fn destination_path(&self) -> &Path {
        &self.destination_path
    }
}

/// Description of a completed same-volume or cross-volume move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveCompletion {
    old_path: PathBuf,
    new_path: PathBuf,
    cross_volume: bool,
}

impl MoveCompletion {
    /// Creates a completed move record.
    #[must_use]
    pub(crate) fn new(old_path: PathBuf, new_path: PathBuf, cross_volume: bool) -> Self {
        Self {
            old_path,
            new_path,
            cross_volume,
        }
    }

    /// Returns the previous absolute source path.
    #[must_use]
    pub fn old_path(&self) -> &Path {
        &self.old_path
    }

    /// Returns the published absolute destination path.
    #[must_use]
    pub fn new_path(&self) -> &Path {
        &self.new_path
    }

    /// Returns whether copy/verify/publish was required.
    #[must_use]
    pub const fn is_cross_volume(&self) -> bool {
        self.cross_volume
    }

    /// Successful moves always invalidate old Git badges.
    #[must_use]
    pub const fn git_status_invalidated(&self) -> bool {
        true
    }
}

/// Source-retention evidence returned when a published cross-volume move cannot delete source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveRetention {
    source_path: PathBuf,
    destination_path: PathBuf,
    retained_source_path: PathBuf,
    rollback_completed: bool,
    message: String,
}

impl MoveRetention {
    /// Creates an explicit both-artifacts-preserved result.
    #[must_use]
    pub(crate) fn new(
        source_path: PathBuf,
        destination_path: PathBuf,
        retained_source_path: PathBuf,
        rollback_completed: bool,
        message: impl Into<String>,
    ) -> Self {
        Self {
            source_path,
            destination_path,
            retained_source_path,
            rollback_completed,
            message: message.into(),
        }
    }

    /// Returns the requested original source path.
    #[must_use]
    pub fn source_path(&self) -> &Path {
        &self.source_path
    }

    /// Returns the published destination, which is deliberately retained.
    #[must_use]
    pub fn destination_path(&self) -> &Path {
        &self.destination_path
    }

    /// Returns the actual source artifact path after any rollback attempt.
    #[must_use]
    pub fn retained_source_path(&self) -> &Path {
        &self.retained_source_path
    }

    /// Returns whether the original source path was restored after a delete failure.
    #[must_use]
    pub const fn is_rollback_completed(&self) -> bool {
        self.rollback_completed
    }

    /// Returns a display-ready explanation of the retention and recovery state.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Typed move result, including the non-atomic source-delete outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MoveOutcome {
    /// The move completed and only the destination remains.
    Completed(MoveCompletion),
    /// Destination published but source deletion failed; both artifacts are preserved.
    PartialSourceRetained(MoveRetention),
}
