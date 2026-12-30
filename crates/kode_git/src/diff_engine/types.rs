// @author kongweiguang

//! Core diff engine types: comparison modes, layouts, row IDs, folds, and errors.

use std::fmt;

use crate::DiffError;
use crate::HunkId;
use crate::diff::DiffRow;
use crate::git::{GitError, GitObjectId};

/// Number of unchanged context lines preserved around each change before collapsing into a fold.
pub const DEFAULT_FOLD_CONTEXT_LINES: usize = 3;
/// Minimum contiguous equal-line run eligible to collapse into an `UnchangedFold` row.
pub const MIN_FOLD_RUN_LINES: usize = 7;

/// Comparison mode determining both source sides and allowed hunk mutation actions.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DiffCompareMode {
    /// Staged index compared against live working-tree contents (allows Stage and Revert Hunk).
    IndexVsWorktree,
    /// `HEAD` commit compared against staged index contents (allows Unstage only, not Stage).
    HeadVsIndex,
    /// `HEAD` commit compared directly against working tree (strictly forbids `Stage Hunk`).
    HeadVsWorktree,
    /// Unmerged 3-way merge conflict (stages `:2:` vs `:3:`); edits go through `Apply & Mark Resolved`.
    Conflict,
    /// Immutable historical commit compared against a chosen parent (read-only).
    CommitVsParent {
        /// Target commit object identifier.
        commit: GitObjectId,
        /// Selected parent commit identifier (`None` for root commits).
        parent: Option<GitObjectId>,
    },
    /// Read-only comparison of a branch/tag ref blob against the live working-tree file.
    RefVsWorktree {
        /// Full Git ref name (for example `refs/heads/main` or `refs/remotes/origin/main`).
        git_ref: String,
    },
}

impl DiffCompareMode {
    /// Returns whether `Stage Hunk` is permitted under this comparison mode.
    #[must_use]
    pub const fn allows_stage_hunk(&self) -> bool {
        matches!(self, Self::IndexVsWorktree)
    }

    /// Returns whether `Revert Hunk` is permitted under this comparison mode.
    #[must_use]
    pub const fn allows_revert_hunk(&self) -> bool {
        matches!(self, Self::IndexVsWorktree | Self::HeadVsIndex)
    }

    /// Rejects `Stage Hunk` outside `IndexVsWorktree`, preventing mixed `HEAD <-> Worktree` staging.
    pub fn validate_stage_allowed(&self) -> Result<(), DiffEngineError> {
        if self.allows_stage_hunk() {
            Ok(())
        } else {
            Err(DiffEngineError::StageForbiddenForMode {
                mode: self.label().to_owned(),
            })
        }
    }

    /// Rejects `Revert Hunk` outside `IndexVsWorktree` and `HeadVsIndex`.
    pub fn validate_revert_allowed(&self) -> Result<(), DiffEngineError> {
        if self.allows_revert_hunk() {
            Ok(())
        } else {
            Err(DiffEngineError::RevertForbiddenForMode {
                mode: self.label().to_owned(),
            })
        }
    }

    /// Returns a concise human-readable badge describing the active comparison sides.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::IndexVsWorktree => "Index ↔ Worktree",
            Self::HeadVsIndex => "HEAD ↔ Index",
            Self::HeadVsWorktree => "HEAD ↔ Worktree",
            Self::Conflict => "CONFLICT",
            Self::CommitVsParent { .. } => "Commit ↔ Parent",
            Self::RefVsWorktree { .. } => "Branch ↔ Worktree",
        }
    }

    /// Returns left and right badge captions for the 34px Diff toolbar.
    #[must_use]
    pub const fn side_badges(&self) -> (&'static str, &'static str) {
        match self {
            Self::IndexVsWorktree => ("Index", "Worktree"),
            Self::HeadVsIndex => ("HEAD", "Index"),
            Self::HeadVsWorktree => ("HEAD", "Worktree"),
            Self::Conflict => ("CONFLICT", "CONFLICT"),
            Self::CommitVsParent { .. } => ("Parent", "Commit"),
            Self::RefVsWorktree { .. } => ("Branch", "Worktree"),
        }
    }
}

/// Visual layout mode for the 1:1 diff viewer toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiffViewLayout {
    /// Two synchronized columns aligned side by side.
    #[default]
    SideBySide,
    /// Stacked old-pane above new-pane view.
    TopBottom,
    /// Single-pane unified inline diff stream.
    Unified,
}

/// View-only whitespace comparison policy; mutations always execute against exact source bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiffWhitespacePolicy {
    /// Compare every byte including leading, trailing, and interior whitespace.
    #[default]
    Exact,
    /// Hide whitespace-only differences in the rendered view without altering exact patch ranges.
    IgnoreWhitespace,
}

/// Snapshot-stable diff row identifier (never a raw array index).
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DiffRowId(u64);

impl DiffRowId {
    /// Constructs a stable row identifier from a non-zero snapshot-scoped value.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying 64-bit stable identifier.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Metadata for one collapsible unchanged-line block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffFoldMeta {
    /// Stable fold identifier within the snapshot.
    pub fold_id: u64,
    /// Number of unchanged source lines contained in this block.
    pub line_count: u64,
    /// Whether this block is currently expanded to show its lines.
    pub expanded: bool,
    /// First left-pane 1-based line number inside this block.
    pub start_left_line: u64,
    /// First right-pane 1-based line number inside this block.
    pub start_right_line: u64,
}

/// One display row emitted by the diff engine with a snapshot-stable `DiffRowId`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffViewRow {
    /// Standard aligned diff content row (equal, added, removed, modified, or gap).
    Content {
        /// Snapshot-stable identifier that survives fold expansion/collapse.
        id: DiffRowId,
        /// Underlying aligned row payload.
        row: DiffRow,
        /// Owning hunk identifier when this row belongs to a changed hunk.
        hunk_id: Option<HunkId>,
        /// Optional owning fold identifier when revealed by expanding a fold block.
        from_fold: Option<u64>,
        /// True when a whitespace-only difference is visually neutralized under `IgnoreWhitespace`.
        whitespace_ignored: bool,
    },
    /// Collapsed or expanded unchanged-line header for an unchanged line run.
    UnchangedFold {
        /// Snapshot-stable identifier dedicated to this fold bar.
        id: DiffRowId,
        /// Stable fold identifier passed to `toggle_fold`.
        fold_id: u64,
        /// Number of unchanged lines covered by this fold block.
        line_count: u64,
        /// Whether the fold lines are currently expanded inline.
        expanded: bool,
        /// First 1-based line number inside the unchanged run.
        preview_start_line: u64,
    },
}

impl DiffViewRow {
    /// Returns the snapshot-stable row identifier.
    #[must_use]
    pub const fn id(&self) -> DiffRowId {
        match self {
            Self::Content { id, .. } | Self::UnchangedFold { id, .. } => *id,
        }
    }
}

/// Structured errors produced by the diff engine and its mode safety guards.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffEngineError {
    /// Staging hunks is forbidden in this comparison mode (for example `HEAD ↔ Worktree`).
    StageForbiddenForMode {
        /// Human-readable comparison mode label.
        mode: String,
    },
    /// Reverting hunks is forbidden in this comparison mode.
    RevertForbiddenForMode {
        /// Human-readable comparison mode label.
        mode: String,
    },
    /// Underlying Git operation failed.
    Git(GitError),
    /// Underlying hunk patch or concurrency validation failed.
    Diff(DiffError),
    /// Caller supplied a non-finite or inverted viewport range.
    InvalidViewport,
}

impl fmt::Display for DiffEngineError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StageForbiddenForMode { mode } => {
                write!(formatter, "Stage Hunk is forbidden in {mode} mode")
            }
            Self::RevertForbiddenForMode { mode } => {
                write!(formatter, "Revert Hunk is forbidden in {mode} mode")
            }
            Self::Git(error) => write!(formatter, "{error}"),
            Self::Diff(error) => write!(formatter, "{error}"),
            Self::InvalidViewport => formatter.write_str("diff viewport bounds are invalid"),
        }
    }
}

impl std::error::Error for DiffEngineError {}

impl From<GitError> for DiffEngineError {
    fn from(value: GitError) -> Self {
        Self::Git(value)
    }
}

impl From<DiffError> for DiffEngineError {
    fn from(value: DiffError) -> Self {
        Self::Diff(value)
    }
}
