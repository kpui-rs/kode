// @author kongweiguang

//! Revision-checked stage and unstage transactions for canonical Git blobs.

use std::path::Path;

use crate::diff::{apply_stage_hunk_exact, apply_unstage_hunk_exact};
use crate::{DiffError, DiffHunk, DocumentRevision, HunkId, RepositoryRevision};

use super::command::{args, single_line};
use super::error::GitError;
use super::identity::{
    GitDiffKind, GitDiffSnapshot, GitFileMode, GitObjectId, GitSnapshotIdentity,
};
use super::publish::{IndexUpdate, publish_index_update};
use super::repo::{GitCliRepo, RepoObservation};

/// Result of a completed index transaction, including the identity for a conditional inverse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitCommitOutcome {
    identity: GitSnapshotIdentity,
    previous_staged_blob: Option<GitObjectId>,
    previous_mode: Option<GitFileMode>,
}

impl GitCommitOutcome {
    /// Returns the verified post-publication identity for the affected path.
    #[must_use]
    pub fn identity(&self) -> &GitSnapshotIdentity {
        &self.identity
    }

    /// Returns the post-publication staged blob, or `None` when the path was removed.
    #[must_use]
    pub fn staged_blob(&self) -> Option<&GitObjectId> {
        self.identity.staged_blob.as_ref()
    }

    /// Returns the post-publication staged file mode, or `None` when the path was removed.
    #[must_use]
    pub const fn mode(&self) -> Option<GitFileMode> {
        self.identity.mode
    }

    /// Returns the staged blob that existed before this transaction.
    #[must_use]
    pub fn previous_staged_blob(&self) -> Option<&GitObjectId> {
        self.previous_staged_blob.as_ref()
    }

    /// Returns the file mode that existed before this transaction.
    #[must_use]
    pub const fn previous_mode(&self) -> Option<GitFileMode> {
        self.previous_mode
    }

    /// Returns the repository revision observed after verified publication.
    #[must_use]
    pub const fn repository_revision(&self) -> RepositoryRevision {
        self.identity.repository_revision
    }
}

/// A stage-hunk operation bound to one immutable Git and document snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageHunkTransaction {
    identity: GitSnapshotIdentity,
    hunk: DiffHunk,
}

impl StageHunkTransaction {
    /// Creates a stage transaction only when the hunk ID matches its captured identity.
    pub fn new(identity: GitSnapshotIdentity, hunk: DiffHunk) -> Result<Self, GitError> {
        validate_hunk_identity(&identity, &hunk)?;
        Ok(Self { identity, hunk })
    }

    /// Publishes the selected worktree hunk after live repository and document guards pass.
    pub fn execute(
        &self,
        repo: &GitCliRepo,
        current_document_revision: impl FnOnce() -> DocumentRevision,
    ) -> Result<GitCommitOutcome, GitError> {
        self.execute_with_hook(repo, current_document_revision, || Ok(()))
    }

    /// Exposes the pre-lock boundary to deterministic race tests without changing production flow.
    pub(super) fn execute_with_hook(
        &self,
        repo: &GitCliRepo,
        current_document_revision: impl FnOnce() -> DocumentRevision,
        before_lock_hook: impl FnOnce() -> Result<(), GitError>,
    ) -> Result<GitCommitOutcome, GitError> {
        let current_bytes = match &self.identity.staged_blob {
            Some(object_id) => repo.read_blob(object_id)?,
            None => Vec::new(),
        };
        let current_text = std::str::from_utf8(&current_bytes).map_err(|_| GitError::BinaryFile)?;
        let new_text = apply_stage_hunk_exact(&self.hunk, current_text).map_err(map_diff_error)?;
        let update = stage_update(repo, &self.identity, new_text.into_bytes())?;
        self.publish(repo, &update, current_document_revision, before_lock_hook)
    }

    /// Uses the exact exclusive-index protocol and builds a receipt for later conditional unstage.
    fn publish(
        &self,
        repo: &GitCliRepo,
        update: &IndexUpdate,
        current_document_revision: impl FnOnce() -> DocumentRevision,
        before_lock_hook: impl FnOnce() -> Result<(), GitError>,
    ) -> Result<GitCommitOutcome, GitError> {
        let observation = publish_index_update(
            repo,
            &self.identity,
            update,
            current_document_revision,
            before_lock_hook,
        )?;
        Ok(commit_outcome(&self.identity, update, observation))
    }
}

/// An unstage-hunk operation that conditionally edits the current staged blob.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnstageHunkTransaction {
    identity: GitSnapshotIdentity,
    hunk: DiffHunk,
}

impl UnstageHunkTransaction {
    /// Creates an unstage transaction only when the hunk ID matches its captured identity.
    pub fn new(identity: GitSnapshotIdentity, hunk: DiffHunk) -> Result<Self, GitError> {
        validate_hunk_identity(&identity, &hunk)?;
        Ok(Self { identity, hunk })
    }

    /// Removes only the selected staged hunk if its captured blob, mode, index, and `HEAD` persist.
    pub fn execute(
        &self,
        repo: &GitCliRepo,
        current_document_revision: impl FnOnce() -> DocumentRevision,
    ) -> Result<GitCommitOutcome, GitError> {
        self.execute_with_hook(repo, current_document_revision, || Ok(()))
    }

    /// Exposes the pre-lock boundary to deterministic race tests without changing production flow.
    pub(super) fn execute_with_hook(
        &self,
        repo: &GitCliRepo,
        current_document_revision: impl FnOnce() -> DocumentRevision,
        before_lock_hook: impl FnOnce() -> Result<(), GitError>,
    ) -> Result<GitCommitOutcome, GitError> {
        let current_bytes = match &self.identity.staged_blob {
            Some(object_id) => repo.read_blob(object_id)?,
            None => Vec::new(),
        };
        let current_text = std::str::from_utf8(&current_bytes).map_err(|_| GitError::BinaryFile)?;
        let restored_text =
            apply_unstage_hunk_exact(&self.hunk, current_text).map_err(map_diff_error)?;
        let update = unstage_update(repo, &self.identity, restored_text.into_bytes())?;
        let outcome = publish_index_update(
            repo,
            &self.identity,
            &update,
            current_document_revision,
            before_lock_hook,
        )?;
        Ok(commit_outcome(&self.identity, &update, outcome))
    }
}

impl GitDiffSnapshot {
    /// Creates a stage transaction for a hunk in a worktree-versus-index diff.
    pub fn stage_hunk(&self, hunk_id: HunkId) -> Result<StageHunkTransaction, GitError> {
        if self.kind != GitDiffKind::Worktree {
            return Err(GitError::WrongSnapshotKind);
        }
        let identity = self.identity_for_hunk(hunk_id)?;
        let hunk = self
            .snapshot
            .hunk(hunk_id)
            .cloned()
            .ok_or(GitError::MissingHunk { hunk: hunk_id })?;
        StageHunkTransaction::new(identity, hunk)
    }

    /// Creates a conditional unstage transaction for a hunk in a staged-versus-`HEAD` diff.
    pub fn unstage_hunk(&self, hunk_id: HunkId) -> Result<UnstageHunkTransaction, GitError> {
        if self.kind != GitDiffKind::Staged {
            return Err(GitError::WrongSnapshotKind);
        }
        let identity = self.identity_for_hunk(hunk_id)?;
        let hunk = self
            .snapshot
            .hunk(hunk_id)
            .cloned()
            .ok_or(GitError::MissingHunk { hunk: hunk_id })?;
        UnstageHunkTransaction::new(identity, hunk)
    }
}

/// Hashes the exact spliced blob through Git without applying working-tree filters.
fn stage_update(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    bytes: Vec<u8>,
) -> Result<IndexUpdate, GitError> {
    let target = repo.worktree_dir.join(&identity.path);
    match std::fs::symlink_metadata(&target) {
        Ok(metadata) => {
            let mode = match identity.mode {
                Some(mode) => mode,
                None => working_tree_mode(&metadata, &target)?,
            };
            let object_id = write_blob(repo, &bytes)?;
            Ok(IndexUpdate {
                object_id: Some(object_id),
                mode: Some(mode),
            })
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && bytes.is_empty() => {
            Ok(IndexUpdate {
                object_id: None,
                mode: None,
            })
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(GitError::Conflict {
            hunk: identity.hunk_id,
        }),
        Err(error) => Err(GitError::Io {
            operation: "inspect worktree file mode",
            path: target,
            message: error.to_string(),
        }),
    }
}

/// Restores `HEAD` content when possible and removes an untracked addition only when it becomes empty.
fn unstage_update(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    bytes: Vec<u8>,
) -> Result<IndexUpdate, GitError> {
    if let Some(head_blob) = &identity.head_blob {
        let head_bytes = repo.read_blob(head_blob)?;
        if bytes == head_bytes {
            return Ok(IndexUpdate {
                object_id: Some(head_blob.clone()),
                mode: identity.head_mode,
            });
        }
    } else if bytes.is_empty() {
        return Ok(IndexUpdate {
            object_id: None,
            mode: None,
        });
    }
    let target = repo.worktree_dir.join(&identity.path);
    let mode = identity
        .mode
        .or(identity.head_mode)
        .map_or_else(|| mode_from_path(&target), Ok)?;
    let object_id = write_blob(repo, &bytes)?;
    Ok(IndexUpdate {
        object_id: Some(object_id),
        mode: Some(mode),
    })
}

/// Derives a regular-file mode for a worktree path that has no existing staged mode.
fn mode_from_path(path: &Path) -> Result<GitFileMode, GitError> {
    let metadata = std::fs::symlink_metadata(path).map_err(|error| GitError::Io {
        operation: "inspect worktree file mode",
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;
    working_tree_mode(&metadata, path)
}

/// Selects executable mode on Unix and the normal Git file mode on Windows.
fn working_tree_mode(metadata: &std::fs::Metadata, path: &Path) -> Result<GitFileMode, GitError> {
    if metadata.file_type().is_symlink() {
        return Err(GitError::UnsupportedFileMode { mode: 0o120000 });
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let executable = metadata.permissions().mode() & 0o111 != 0;
        GitFileMode::regular_file(if executable { 0o100755 } else { 0o100644 })
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        GitFileMode::regular_file(0o100644)
    }
}

/// Writes one canonical blob using Git's object database and no clean filters.
fn write_blob(repo: &GitCliRepo, bytes: &[u8]) -> Result<GitObjectId, GitError> {
    let output = repo.git(
        &args(&["hash-object", "-w", "--stdin", "--no-filters"]),
        None,
        Some(bytes),
        "hash-object -w",
    )?;
    if !output.status.success() {
        return Err(super::command::command_error("hash-object -w", &output));
    }
    GitObjectId::parse(
        single_line(&output.stdout, "hash-object -w")?,
        repo.object_format,
    )
}

/// Carries the post-publish index state and original stage state into a transaction receipt.
fn commit_outcome(
    before: &GitSnapshotIdentity,
    update: &IndexUpdate,
    observation: RepoObservation,
) -> GitCommitOutcome {
    let mut identity = before.clone();
    identity.repository_revision = observation.revision;
    identity.index_fingerprint = observation.index_fingerprint;
    identity.state_fingerprint = observation.state_fingerprint;
    identity.staged_blob = update.object_id.clone();
    identity.mode = update.mode;
    GitCommitOutcome {
        identity,
        previous_staged_blob: before.staged_blob.clone(),
        previous_mode: before.mode,
    }
}

/// Rejects a hunk identity captured from another repository snapshot.
fn validate_hunk_identity(identity: &GitSnapshotIdentity, hunk: &DiffHunk) -> Result<(), GitError> {
    let actual = hunk.header().id();
    if identity.hunk_id != actual {
        return Err(GitError::HunkIdentityMismatch {
            expected: identity.hunk_id,
            actual,
        });
    }
    Ok(())
}

/// Converts pure diff conflicts into the recoverable Git transaction error model.
fn map_diff_error(error: DiffError) -> GitError {
    match error {
        DiffError::BinaryFile => GitError::BinaryFile,
        DiffError::Conflict { hunk } => GitError::Conflict { hunk },
        DiffError::StaleRevision { expected, actual } => {
            GitError::StaleRepositoryRevision { expected, actual }
        }
        DiffError::StaleDocumentRevision { expected, actual } => {
            GitError::StaleDocumentRevision { expected, actual }
        }
    }
}
