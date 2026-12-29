// @author kongweiguang

//! Coherent staged/worktree snapshots built from canonical Git blob bytes.

use std::ffi::OsString;
use std::path::Path;

use crate::{DiffSnapshot, DocumentRevision, HunkId};

use super::command::{OutputLimits, args, checked_bounded, normalize_repo_path};
use super::error::GitError;
use super::identity::{
    GitDiffKind, GitDiffSnapshot, GitFileMode, GitObjectId, GitSnapshotIdentity,
};
use super::index::{IndexEntry, index_entry, read_head_entry, read_index_entries};
use super::repo::{GitCliRepo, RepoObservation};

const MAX_CANONICAL_DIFF_BLOB: u64 = 16 * 1024 * 1024;

impl GitCliRepo {
    /// Computes a hunk snapshot from the current staged blob to exact caller-owned worktree text.
    pub fn diff_worktree(
        &self,
        path: impl AsRef<Path>,
        worktree_text: &str,
        document_revision: DocumentRevision,
    ) -> Result<GitDiffSnapshot, GitError> {
        self.diff_snapshot(
            path.as_ref(),
            worktree_text,
            document_revision,
            GitDiffKind::Worktree,
        )
    }

    /// Computes a hunk snapshot from the current `HEAD` blob to the current staged blob.
    pub fn diff_staged(
        &self,
        path: impl AsRef<Path>,
        document_revision: DocumentRevision,
    ) -> Result<GitDiffSnapshot, GitError> {
        let path = normalize_repo_path(path.as_ref())?;
        self.capture_diff(path, None, document_revision, GitDiffKind::Staged)
    }

    /// Captures a target identity for a caller-provided hunk, including unborn-HEAD state.
    pub fn capture_identity(
        &self,
        path: impl AsRef<Path>,
        document_revision: DocumentRevision,
        hunk_id: HunkId,
    ) -> Result<GitSnapshotIdentity, GitError> {
        let path = normalize_repo_path(path.as_ref())?;
        let observation = self.observe(false)?;
        let identity = self.target_identity(path, document_revision, hunk_id, &observation, true)?;
        let current = self.observe(false)?;
        ensure_same_observation(&observation, &current, hunk_id)?;
        Ok(identity)
    }

    /// Builds a complete Git diff and rejects snapshots that straddled an external index update.
    fn diff_snapshot(
        &self,
        path: &Path,
        worktree_text: &str,
        document_revision: DocumentRevision,
        kind: GitDiffKind,
    ) -> Result<GitDiffSnapshot, GitError> {
        let path = normalize_repo_path(path)?;
        self.capture_diff(path, Some(worktree_text), document_revision, kind)
    }

    /// Captures source blobs and checks that the repository state stayed stable during the read.
    fn capture_diff(
        &self,
        path: String,
        worktree_text: Option<&str>,
        document_revision: DocumentRevision,
        kind: GitDiffKind,
    ) -> Result<GitDiffSnapshot, GitError> {
        let observation = self.observe(false)?;
        let raw_head_before = self.head_raw_snapshot();
        let raw_index_before = super::command::read_optional(&self.index_path)?;
        let identity = self.target_identity(
            path,
            document_revision,
            HunkId::default(),
            &observation,
            kind == GitDiffKind::Staged,
        )?;
        let old_id = match kind {
            GitDiffKind::Worktree => identity.staged_blob.as_ref(),
            GitDiffKind::Staged => identity.head_blob.as_ref(),
        };
        let new_id = match kind {
            GitDiffKind::Worktree => None,
            GitDiffKind::Staged => identity.staged_blob.as_ref(),
        };
        let old_bytes = match old_id {
            Some(object_id) => self.read_blob(object_id)?,
            None => Vec::new(),
        };
        let old_text = std::str::from_utf8(&old_bytes).map_err(|_| GitError::BinaryFile)?;
        let new_owned;
        let new_text = match kind {
            GitDiffKind::Worktree => worktree_text.ok_or(GitError::WrongSnapshotKind)?,
            GitDiffKind::Staged => {
                let bytes = match new_id {
                    Some(object_id) => self.read_blob(object_id)?,
                    None => Vec::new(),
                };
                new_owned = String::from_utf8(bytes).map_err(|_| GitError::BinaryFile)?;
                &new_owned
            }
        };
        let snapshot =
            DiffSnapshot::compute(old_text, new_text, observation.revision, document_revision)
                .map_err(|_| GitError::BinaryFile)?;
        let raw_unchanged = raw_head_before.is_some()
            && raw_head_before == self.head_raw_snapshot()
            && raw_index_before == super::command::read_optional(&self.index_path)?;
        if !raw_unchanged {
            let current = self.observe(false)?;
            ensure_same_observation(&observation, &current, HunkId::default())?;
        }
        Ok(GitDiffSnapshot {
            snapshot,
            identity,
            kind,
        })
    }

    /// Captures target index and optional `HEAD` entries using Git's NUL-delimited interfaces.
    fn target_identity(
        &self,
        path: String,
        document_revision: DocumentRevision,
        hunk_id: HunkId,
        observation: &RepoObservation,
        include_head_entry: bool,
    ) -> Result<GitSnapshotIdentity, GitError> {
        let entries = read_index_entries(&self.worktree_dir, None, self.object_format)?;
        let staged = target_index_entry(&entries, &path, hunk_id)?;
        let head = if include_head_entry {
            read_head_entry(
                &self.worktree_dir,
                observation.head_oid.as_ref(),
                &path,
                self.object_format,
            )?
        } else {
            None
        };
        Ok(GitSnapshotIdentity {
            path,
            repository_revision: observation.revision,
            staged_blob: staged.map(|entry| entry.object_id.clone()),
            mode: staged
                .map(|entry| GitFileMode::regular_file(entry.mode))
                .transpose()?,
            document_revision,
            head_oid: observation.head_oid.clone(),
            head_blob: head.as_ref().map(|entry| entry.object_id.clone()),
            head_mode: head.map(|entry| entry.mode),
            index_fingerprint: observation.index_fingerprint.clone(),
            state_fingerprint: observation.state_fingerprint.clone(),
            hunk_id,
            object_format: self.object_format,
        })
    }

    /// Reads canonical blob bytes through `cat-file blob`, reusing verified in-process cache entries.
    pub(super) fn read_blob(&self, object_id: &GitObjectId) -> Result<Vec<u8>, GitError> {
        if let Some(cached) = self.cached_blob(object_id) {
            return Ok(cached);
        }
        let mut blob_args = args(&["cat-file", "blob"]);
        blob_args.push(OsString::from(object_id.as_str()));
        let blob_limit = MAX_CANONICAL_DIFF_BLOB as usize;
        let bytes = checked_bounded(
            &self.worktree_dir,
            &blob_args,
            None,
            None,
            OutputLimits {
                stdout: blob_limit,
                stderr: super::command::DEFAULT_MAX_STDERR_BYTES,
            },
            "cat-file blob",
        )
        .map_err(|err| match err {
            GitError::OutputTooLarge { limit, .. } => GitError::BlobTooLarge {
                size: limit.saturating_add(1),
                limit,
            },
            other => other,
        })?;
        self.cache_blob(object_id, &bytes);
        Ok(bytes)
    }

    /// Reads the complete Git index entry stream for transaction preflight and post-publish checks.
    pub(super) fn index_entries(
        &self,
        index_file: Option<&Path>,
    ) -> Result<Vec<IndexEntry>, GitError> {
        read_index_entries(&self.worktree_dir, index_file, self.object_format)
    }
}

/// Rejects unmerged stage records rather than selecting one conflict side implicitly.
fn target_index_entry<'a>(
    entries: &'a [IndexEntry],
    path: &str,
    hunk_id: HunkId,
) -> Result<Option<&'a IndexEntry>, GitError> {
    if entries
        .iter()
        .any(|entry| entry.path.as_slice() == path.as_bytes() && entry.stage != 0)
    {
        return Err(GitError::Conflict { hunk: hunk_id });
    }
    Ok(index_entry(entries, path))
}

/// Requires both observations to identify the same state and reports its refreshed revision.
fn ensure_same_observation(
    expected: &RepoObservation,
    actual: &RepoObservation,
    hunk_id: HunkId,
) -> Result<(), GitError> {
    if expected.revision != actual.revision {
        return Err(GitError::StaleRepositoryRevision {
            expected: expected.revision,
            actual: actual.revision,
        });
    }
    if expected != actual {
        return Err(GitError::Conflict { hunk: hunk_id });
    }
    Ok(())
}
