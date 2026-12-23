// @author kongweiguang

//! Worktree discovery, object-format detection, and repository revision tracking.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::{HunkId, RepositoryRevision};

use super::command::{append_suffix, args, checked, hash_bytes, output_path, run, single_line};
use super::error::GitError;
use super::identity::{GitObjectId, IndexFingerprint, ObjectFormat};

/// Real Git command adapter bound to one worktree and its resolved index path.
#[derive(Debug)]
pub struct GitCliRepo {
    pub(super) worktree_dir: PathBuf,
    pub(super) index_path: PathBuf,
    pub(super) object_format: ObjectFormat,
    revisions: Mutex<RevisionTracker>,
}

#[derive(Debug, Default)]
struct RevisionTracker {
    state_fingerprint: Option<GitObjectId>,
    revision: RepositoryRevision,
}

/// One coherent observation of the current commit, index, worktree status, and revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RepoObservation {
    pub(super) revision: RepositoryRevision,
    pub(super) index_fingerprint: IndexFingerprint,
    pub(super) head_oid: Option<GitObjectId>,
    pub(super) state_fingerprint: GitObjectId,
}

impl GitCliRepo {
    /// Opens the Git worktree containing `start_path`, including linked worktree layouts.
    pub fn open(start_path: impl AsRef<Path>) -> Result<Self, GitError> {
        let start_path = start_path.as_ref();
        let root_output = run(
            start_path,
            &args(&["rev-parse", "--show-toplevel"]),
            None,
            None,
            "rev-parse --show-toplevel",
        )?;
        if !root_output.status.success() {
            return Err(GitError::NotRepository);
        }
        let root = output_path(&root_output.stdout, "rev-parse --show-toplevel", start_path)?;
        let worktree_dir = root;
        let index_output = checked(
            &worktree_dir,
            &args(&["rev-parse", "--path-format=absolute", "--git-path", "index"]),
            None,
            None,
            "rev-parse --git-path index",
        )?;
        let index_candidate =
            output_path(&index_output, "rev-parse --git-path index", &worktree_dir)?;
        let index_path = if index_candidate.is_absolute() {
            index_candidate
        } else {
            worktree_dir.join(index_candidate)
        };
        let format_output = checked(
            &worktree_dir,
            &args(&["rev-parse", "--show-object-format"]),
            None,
            None,
            "rev-parse --show-object-format",
        )?;
        let format_name = single_line(&format_output, "rev-parse --show-object-format")?;
        let object_format = match format_name.as_str() {
            "sha1" => ObjectFormat::Sha1,
            "sha256" => ObjectFormat::Sha256,
            _ => {
                return Err(GitError::UnsupportedObjectFormat {
                    format: format_name,
                });
            }
        };
        Ok(Self {
            worktree_dir,
            index_path,
            object_format,
            revisions: Mutex::new(RevisionTracker::default()),
        })
    }

    /// Returns the resolved worktree root, distinct from the common Git directory.
    #[must_use]
    pub fn worktree_dir(&self) -> &Path {
        &self.worktree_dir
    }

    /// Returns the absolute index path resolved by Git for this worktree.
    #[must_use]
    pub fn index_path(&self) -> &Path {
        &self.index_path
    }

    /// Returns the detected repository object format.
    #[must_use]
    pub const fn object_format(&self) -> ObjectFormat {
        self.object_format
    }

    /// Runs Git in this worktree while optionally selecting a temporary index file.
    pub(super) fn git(
        &self,
        arguments: &[OsString],
        index_file: Option<&Path>,
        input: Option<&[u8]>,
        command_name: &'static str,
    ) -> Result<std::process::Output, GitError> {
        run(
            &self.worktree_dir,
            arguments,
            index_file,
            input,
            command_name,
        )
    }

    /// Rejects an existing index lock without opening, truncating, or deleting it.
    pub(super) fn ensure_index_unlocked(&self) -> Result<(), GitError> {
        let lock_path = append_suffix(&self.index_path, ".lock");
        match std::fs::symlink_metadata(&lock_path) {
            Ok(_) => Err(GitError::ActiveIndexLock { path: lock_path }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(GitError::Io {
                operation: "inspect index lock",
                path: lock_path,
                message: error.to_string(),
            }),
        }
    }

    /// Resolves `HEAD`, treating a symbolic branch with no commit as a valid unborn state.
    pub(super) fn head_oid(&self) -> Result<Option<GitObjectId>, GitError> {
        let output = self.git(
            &args(&["rev-parse", "--verify", "HEAD^{commit}"]),
            None,
            None,
            "rev-parse HEAD",
        )?;
        if output.status.success() {
            let value = single_line(&output.stdout, "rev-parse HEAD")?;
            return GitObjectId::parse(value, self.object_format).map(Some);
        }
        let symbolic = self.git(
            &args(&["symbolic-ref", "--quiet", "HEAD"]),
            None,
            None,
            "symbolic-ref HEAD",
        )?;
        if symbolic.status.success() {
            return Ok(None);
        }
        Err(super::command::command_error("rev-parse HEAD", &output))
    }

    /// Hashes raw index bytes with Git while retaining missing-index state explicitly.
    pub(super) fn index_fingerprint(&self) -> Result<IndexFingerprint, GitError> {
        let bytes = super::command::read_optional(&self.index_path)?;
        let object_id = bytes
            .as_deref()
            .map(|bytes| hash_bytes(&self.worktree_dir, bytes, self.object_format))
            .transpose()?;
        Ok(IndexFingerprint(object_id))
    }

    /// Captures a stable repository state and advances its monotonic in-process revision.
    pub(super) fn observe(&self, allow_existing_lock: bool) -> Result<RepoObservation, GitError> {
        if !allow_existing_lock {
            self.ensure_index_unlocked()?;
        }
        let index_before = self.index_fingerprint()?;
        let head_before = self.head_oid()?;
        let status = checked(
            &self.worktree_dir,
            &args(&[
                "status",
                "--porcelain=v2",
                "-z",
                "--untracked-files=all",
                "--",
            ]),
            None,
            None,
            "status --porcelain=v2",
        )?;
        let index_after = self.index_fingerprint()?;
        let head_after = self.head_oid()?;
        if index_before != index_after || head_before != head_after {
            return Err(GitError::Conflict {
                hunk: HunkId::default(),
            });
        }
        if !allow_existing_lock {
            self.ensure_index_unlocked()?;
        }
        let mut state_bytes = Vec::with_capacity(status.len().saturating_add(160));
        if let Some(head) = &head_before {
            state_bytes.extend_from_slice(head.as_str().as_bytes());
        }
        state_bytes.push(0);
        if let Some(index) = index_before.object_id() {
            state_bytes.extend_from_slice(index.as_str().as_bytes());
        }
        state_bytes.push(0);
        state_bytes.extend_from_slice(&status);
        let state_fingerprint = hash_bytes(&self.worktree_dir, &state_bytes, self.object_format)?;
        let mut tracker = self.revisions.lock().map_err(|_| GitError::Io {
            operation: "lock repository revision tracker",
            path: self.worktree_dir.clone(),
            message: "revision tracker was poisoned".to_owned(),
        })?;
        match &tracker.state_fingerprint {
            None => tracker.state_fingerprint = Some(state_fingerprint.clone()),
            Some(previous) if previous != &state_fingerprint => {
                tracker.revision = tracker.revision.next().ok_or(GitError::RevisionExhausted)?;
                tracker.state_fingerprint = Some(state_fingerprint.clone());
            }
            Some(_) => {}
        }
        Ok(RepoObservation {
            revision: tracker.revision,
            index_fingerprint: index_before,
            head_oid: head_before,
            state_fingerprint,
        })
    }
}
