// @author kongweiguang
#![deny(unsafe_code)]

//! Revision- and fingerprint-fenced execution for zero-context single-line patches.

use std::collections::BTreeSet;
use std::fmt;
use std::io::ErrorKind;
use std::path::Path;

use kode_buffer::DocumentRevision;

use super::{BuiltLinePatch, PatchDirection, build_line_patch};
use crate::git::command::{args, checked};
use crate::git::{GitCliRepo, GitError, IndexFingerprint};
use crate::{DiffError, RepositoryRevision};

/// Immutable fence capturing the exact repository, document, index, and worktree state displayed.
///
/// Re-validated immediately before invoking `git apply --cached --unidiff-zero` so a stale UI
/// selection can never silently patch a drifted index or modified working-tree file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinePatchFence {
    repo_rev: RepositoryRevision,
    doc_rev: DocumentRevision,
    index_fingerprint: IndexFingerprint,
    worktree_bytes: Option<Vec<u8>>,
}

impl LinePatchFence {
    /// Captures a live fence for `relative_path` bound to `(repo_rev, doc_rev)`.
    pub fn capture(
        repo: &GitCliRepo,
        relative_path: &str,
        repo_rev: RepositoryRevision,
        doc_rev: DocumentRevision,
    ) -> Result<Self, GitError> {
        let index_fingerprint = repo.index_fingerprint()?;
        let worktree_bytes = read_optional_worktree_bytes(repo.worktree_dir(), relative_path)?;
        Ok(Self {
            repo_rev,
            doc_rev,
            index_fingerprint,
            worktree_bytes,
        })
    }

    /// Returns the captured repository revision token.
    #[must_use]
    pub const fn repo_revision(&self) -> RepositoryRevision {
        self.repo_rev
    }

    /// Returns the captured document revision token.
    #[must_use]
    pub const fn document_revision(&self) -> DocumentRevision {
        self.doc_rev
    }

    /// Returns the captured raw `.git/index` fingerprint.
    #[must_use]
    pub const fn index_fingerprint(&self) -> &IndexFingerprint {
        &self.index_fingerprint
    }

    /// Returns the captured raw worktree file bytes (`None` when absent on disk).
    #[must_use]
    pub fn worktree_bytes(&self) -> Option<&[u8]> {
        self.worktree_bytes.as_deref()
    }
}

/// Typed rejection returned when applying a line patch would act on stale or unsafe state.
#[non_exhaustive]
#[derive(Debug)]
pub enum LinePatchApplyError {
    /// Caller's live repository revision diverged from the displayed fence.
    RepositoryRevisionDrift {
        expected: RepositoryRevision,
        actual: RepositoryRevision,
    },
    /// Caller's live document revision diverged from the displayed fence.
    DocumentRevisionDrift {
        expected: DocumentRevision,
        actual: DocumentRevision,
    },
    /// `.git/index` changed externally after the diff was displayed.
    IndexChanged,
    /// Worktree file bytes changed or disappeared after the diff was displayed.
    WorktreeChanged,
    /// Target path is invalid or escapes the worktree root.
    InvalidPath,
    /// No selectable change lines were requested.
    EmptySelection,
    /// Underlying diff builder refused the input (for example binary content).
    Diff(DiffError),
    /// Git subprocess or filesystem read failed.
    Git(GitError),
}

impl fmt::Display for LinePatchApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RepositoryRevisionDrift { expected, actual } => write!(
                f,
                "repository revision changed (expected {}, current {}); recompute diff before staging",
                expected.raw(),
                actual.raw()
            ),
            Self::DocumentRevisionDrift { expected, actual } => write!(
                f,
                "document revision changed (expected {}, current {}); recompute diff before staging",
                expected.raw(),
                actual.raw()
            ),
            Self::IndexChanged => {
                f.write_str("Git index changed externally; recompute diff before staging lines")
            }
            Self::WorktreeChanged => {
                f.write_str("worktree file changed externally; recompute diff before staging lines")
            }
            Self::InvalidPath => f.write_str("invalid repository-relative line patch path"),
            Self::EmptySelection => f.write_str("no diff lines selected for staging"),
            Self::Diff(error) => write!(f, "line patch build failed: {error}"),
            Self::Git(error) => write!(f, "line patch apply failed: {error}"),
        }
    }
}

impl std::error::Error for LinePatchApplyError {}

impl From<DiffError> for LinePatchApplyError {
    fn from(value: DiffError) -> Self {
        Self::Diff(value)
    }
}

impl From<GitError> for LinePatchApplyError {
    fn from(value: GitError) -> Self {
        Self::Git(value)
    }
}

/// Parameters for one revision- and fingerprint-checked zero-context line patch application.
#[derive(Clone, Copy, Debug)]
pub struct LinePatchRequest<'a> {
    pub relative_path: &'a str,
    pub fence: &'a LinePatchFence,
    pub actual_repo_rev: RepositoryRevision,
    pub actual_doc_rev: DocumentRevision,
    pub old_text: &'a str,
    pub new_text: &'a str,
    pub selected_indices: &'a BTreeSet<usize>,
    pub direction: PatchDirection,
}

/// Validates `(repo_rev, doc_rev)`, index fingerprint, and worktree bytes before applying a line patch.
///
/// Always builds the zero-context patch from the caller's displayed `(old_text, new_text)` only
/// after verifying the live repository and file still match `fence`. Any mismatch returns a typed
/// drift error so the caller recomputes the diff instead of applying a stale patch.
pub fn apply_fenced_line_patch(
    repo: &GitCliRepo,
    req: LinePatchRequest<'_>,
) -> Result<BuiltLinePatch, LinePatchApplyError> {
    let normalized = normalize_relative_path(req.relative_path)?;
    if req.actual_repo_rev != req.fence.repo_rev {
        return Err(LinePatchApplyError::RepositoryRevisionDrift {
            expected: req.fence.repo_rev,
            actual: req.actual_repo_rev,
        });
    }
    if req.actual_doc_rev != req.fence.doc_rev {
        return Err(LinePatchApplyError::DocumentRevisionDrift {
            expected: req.fence.doc_rev,
            actual: req.actual_doc_rev,
        });
    }
    if req.selected_indices.is_empty() {
        return Err(LinePatchApplyError::EmptySelection);
    }
    let live_index = repo.index_fingerprint()?;
    if live_index != req.fence.index_fingerprint {
        return Err(LinePatchApplyError::IndexChanged);
    }
    let live_worktree = read_optional_worktree_bytes(repo.worktree_dir(), &normalized)?;
    if live_worktree != req.fence.worktree_bytes {
        return Err(LinePatchApplyError::WorktreeChanged);
    }
    let patch = build_line_patch(
        &normalized,
        req.old_text,
        req.new_text,
        req.selected_indices,
        req.direction,
    )?;
    if patch.selected_count == 0 || patch.bytes.is_empty() {
        return Err(LinePatchApplyError::EmptySelection);
    }
    // Re-check index fingerprint immediately before spawning `git apply` to narrow the race window.
    if repo.index_fingerprint()? != req.fence.index_fingerprint {
        return Err(LinePatchApplyError::IndexChanged);
    }
    let cmd = args(&patch.git_apply_args);
    checked(
        repo.worktree_dir(),
        &cmd,
        None,
        Some(&patch.bytes),
        "git apply --cached --unidiff-zero",
    )?;
    Ok(patch)
}

/// Validates a repository-relative path and rejects traversal or absolute paths.
fn normalize_relative_path(raw: &str) -> Result<String, LinePatchApplyError> {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./");
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.split('/').any(|seg| seg == "..") {
        return Err(LinePatchApplyError::InvalidPath);
    }
    Ok(trimmed.to_owned())
}

/// Reads exact worktree bytes, returning `Ok(None)` when the file does not exist.
fn read_optional_worktree_bytes(
    worktree_dir: &Path,
    relative_path: &str,
) -> Result<Option<Vec<u8>>, GitError> {
    let full = worktree_dir.join(relative_path);
    match std::fs::read(&full) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(GitError::Io {
            operation: "read worktree file for line patch fence",
            path: full,
            message: error.to_string(),
        }),
    }
}
