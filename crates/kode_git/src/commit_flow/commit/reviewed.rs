// @author kongweiguang

//! Atomic reviewed commit view capture with bounded mid-capture index drift retries.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::SystemTime;

use crate::git::{GitCliRepo, GitError, GitObjectId, IndexFingerprint};

use super::super::{
    ChangeTreeEntry, FolderStateSummary, aggregate_folder_states, build_change_entries,
};
use super::verify::{read_reflog_count, read_reflog_enabled};
use super::{CommitPreflightSnapshot, detect_repo_op_state, read_symbolic_head, write_index_tree};

/// Maximum retries after detecting an index or HEAD change mid-capture.
pub(crate) const MAX_CAPTURE_RETRIES: usize = 3;

/// One atomically validated observation pairing commit-panel UI entries with its exact preflight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReviewedCommitView {
    entries: Vec<ChangeTreeEntry>,
    folder_summaries: BTreeMap<String, FolderStateSummary>,
    preflight: CommitPreflightSnapshot,
}

impl ReviewedCommitView {
    /// Consumes the view into its display entries, folder summaries, and bound preflight.
    #[must_use]
    pub(super) fn into_parts(
        self,
    ) -> (
        Vec<ChangeTreeEntry>,
        BTreeMap<String, FolderStateSummary>,
        CommitPreflightSnapshot,
    ) {
        (self.entries, self.folder_summaries, self.preflight)
    }

    /// Consumes the view and returns only its bound `CommitPreflightSnapshot`.
    #[must_use]
    pub(super) fn into_preflight(self) -> CommitPreflightSnapshot {
        self.preflight
    }

    #[cfg(test)]
    pub(crate) fn entries(&self) -> &[ChangeTreeEntry] {
        &self.entries
    }

    #[cfg(test)]
    pub(crate) const fn folder_summaries(&self) -> &BTreeMap<String, FolderStateSummary> {
        &self.folder_summaries
    }

    #[cfg(test)]
    pub(crate) const fn preflight(&self) -> &CommitPreflightSnapshot {
        &self.preflight
    }
}

/// Filesystem metadata fingerprint for `.git/index` used alongside `write-tree` and byte hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct IndexFileMeta {
    len: u64,
    modified: Option<SystemTime>,
}

/// Complete before/after stability guard covering HEAD, symbolic ref, index tree, and index bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CaptureGuard {
    head_oid: Option<GitObjectId>,
    symbolic_ref: Option<String>,
    tree_oid: GitObjectId,
    index_meta: Option<IndexFileMeta>,
    index_fingerprint: IndexFingerprint,
}

/// Captures `repo.status()` and `CommitPreflightSnapshot` from a single stable index window.
///
/// Retries up to `MAX_CAPTURE_RETRIES` times if HEAD, symbolic ref, `.git/index`, or `write-tree`
/// changes mid-capture; returns an error if the repository remains unstable.
pub(super) fn capture_reviewed_commit_view(
    repo: &GitCliRepo,
) -> Result<ReviewedCommitView, GitError> {
    capture_reviewed_commit_view_with_hook(repo, MAX_CAPTURE_RETRIES, |_| {})
}

/// Captures a reviewed view while invoking `on_after_status(attempt)` for deterministic drift tests.
pub(crate) fn capture_reviewed_commit_view_with_hook<F>(
    repo: &GitCliRepo,
    max_retries: usize,
    mut on_after_status: F,
) -> Result<ReviewedCommitView, GitError>
where
    F: FnMut(usize),
{
    for attempt in 0..=max_retries {
        let before = capture_guard(repo)?;
        let repo_op_state = detect_repo_op_state(repo);
        let reflog_enabled = read_reflog_enabled(repo);
        let reflog_count = read_reflog_count(repo, reflog_enabled, before.head_oid.as_ref());
        let status = repo.status()?;
        on_after_status(attempt);
        if verify_guard_after(repo, &before)? {
            let entries = build_change_entries(status.entries());
            let folder_summaries = aggregate_folder_states(&entries);
            let staged_file_count = entries
                .iter()
                .filter(|entry| entry.has_staged_changes())
                .count();
            let preflight = CommitPreflightSnapshot {
                worktree_dir: repo.worktree_dir().to_path_buf(),
                head_oid: before.head_oid,
                symbolic_ref: before.symbolic_ref,
                index_fingerprint: before.index_fingerprint,
                reviewed_tree_oid: before.tree_oid,
                repo_op_state,
                staged_file_count,
                reflog_count,
                reflog_enabled,
            };
            return Ok(ReviewedCommitView {
                entries,
                folder_summaries,
                preflight,
            });
        }
    }
    Err(GitError::CommandFailed {
        command: "capture_reviewed_commit_view",
        status: None,
        stderr: format!(
            "repository index changed mid-capture after {max_retries} retries; refresh and try again"
        ),
    })
}

/// Captures HEAD, symbolic ref, index tree OID, index file metadata, and raw index fingerprint.
fn capture_guard(repo: &GitCliRepo) -> Result<CaptureGuard, GitError> {
    let head_oid = repo.head_oid()?;
    let symbolic_ref = read_symbolic_head(repo)?;
    // Run `git write-tree` before inspecting index metadata/bytes because it may populate cache-tree.
    let tree_oid = write_index_tree(repo)?;
    let index_meta = read_index_file_meta(repo.index_path())?;
    let index_fingerprint = repo.index_fingerprint()?;
    Ok(CaptureGuard {
        head_oid,
        symbolic_ref,
        tree_oid,
        index_meta,
        index_fingerprint,
    })
}

/// Verifies index metadata/bytes, HEAD, symbolic ref, and tree OID remain unchanged after status.
///
/// Metadata (length and mtime) and raw byte hash are checked *before* re-running `git write-tree`
/// because Git for Windows rewrites `.git/index` mtime on every `write-tree` even when bytes match.
fn verify_guard_after(repo: &GitCliRepo, before: &CaptureGuard) -> Result<bool, GitError> {
    if read_index_file_meta(repo.index_path())? != before.index_meta {
        return Ok(false);
    }
    if repo.index_fingerprint()? != before.index_fingerprint {
        return Ok(false);
    }
    if repo.head_oid()? != before.head_oid {
        return Ok(false);
    }
    if read_symbolic_head(repo)? != before.symbolic_ref {
        return Ok(false);
    }
    if write_index_tree(repo)? != before.tree_oid {
        return Ok(false);
    }
    Ok(repo.index_fingerprint()? == before.index_fingerprint)
}

/// Reads length and mtime for `.git/index`, returning `Ok(None)` when the index does not exist yet.
fn read_index_file_meta(index_path: &Path) -> Result<Option<IndexFileMeta>, GitError> {
    match std::fs::metadata(index_path) {
        Ok(meta) => Ok(Some(IndexFileMeta {
            len: meta.len(),
            modified: meta.modified().ok(),
        })),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(GitError::Io {
            operation: "read index metadata",
            path: index_path.to_path_buf(),
            message: error.to_string(),
        }),
    }
}
