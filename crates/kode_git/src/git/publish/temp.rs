// @author kongweiguang

//! Same-directory temporary index ownership and Git CLI preflight helpers.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::command::{append_suffix, args, checked, read_optional};
use super::super::error::GitError;
use super::super::identity::{GitSnapshotIdentity, IndexFingerprint};
use super::super::repo::GitCliRepo;
use super::IndexUpdate;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

/// Owns only the temporary index paths reserved by one publication transaction.
pub(super) struct TempArtifacts {
    pub(super) temp_index: PathBuf,
    pub(super) temp_index_lock: PathBuf,
    pub(super) index_lock: PathBuf,
    pub(super) owns_temp_index: bool,
    pub(super) owns_index_lock: bool,
}

impl TempArtifacts {
    /// Reserves a unique same-directory index file so Git can resolve split-index companions.
    pub(super) fn new(index_path: &Path) -> Result<Self, GitError> {
        let parent = index_path.parent().ok_or(GitError::InvalidGitOutput {
            command: "rev-parse --git-path index",
        })?;
        for _ in 0..128 {
            let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let name = format!(".kode-index-{}-{id}.tmp", std::process::id());
            let temp_index = parent.join(name);
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_index)
            {
                Ok(file) => {
                    drop(file);
                    return Ok(Self {
                        temp_index_lock: append_suffix(&temp_index, ".lock"),
                        index_lock: append_suffix(index_path, ".lock"),
                        temp_index,
                        owns_temp_index: true,
                        owns_index_lock: false,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(io_error("create temporary index", &temp_index, error)),
            }
        }
        Err(GitError::Io {
            operation: "reserve temporary index",
            path: parent.to_path_buf(),
            message: "could not find an unused temporary name".to_owned(),
        })
    }

    /// Marks the real lock path as consumed by successful publication or recovery replacement.
    pub(super) fn mark_index_lock_published(&mut self) {
        self.owns_index_lock = false;
    }

    /// Removes temporary paths before publication so cleanup failures leave the real index intact.
    pub(super) fn cleanup_temp_files(&mut self) -> Result<(), GitError> {
        remove_owned_file(&self.temp_index_lock)?;
        remove_owned_file(&self.temp_index)?;
        self.owns_temp_index = false;
        Ok(())
    }
}

impl Drop for TempArtifacts {
    /// Best-effort cleanup never touches a lock or temporary path this transaction did not create.
    fn drop(&mut self) {
        if self.owns_index_lock {
            let _ = std::fs::remove_file(&self.index_lock);
        }
        let _ = std::fs::remove_file(&self.temp_index_lock);
        if self.owns_temp_index {
            let _ = std::fs::remove_file(&self.temp_index);
        }
    }
}

/// Initializes a same-directory temporary index from opaque current bytes or the correct empty tree.
pub(super) fn prepare_temp_index(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    original_index: Option<&[u8]>,
    artifacts: &TempArtifacts,
) -> Result<(), GitError> {
    if let Some(bytes) = original_index {
        let mut file = OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&artifacts.temp_index)
            .map_err(|error| io_error("open temporary index", &artifacts.temp_index, error))?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|error| io_error("copy temporary index", &artifacts.temp_index, error))?;
        return Ok(());
    }
    std::fs::remove_file(&artifacts.temp_index)
        .map_err(|error| io_error("initialize temporary index", &artifacts.temp_index, error))?;
    let mut command = args(&["read-tree"]);
    if let Some(head) = &identity.head_oid {
        command.push(head.as_str().into());
    } else {
        command.push("--empty".into());
    }
    checked(
        &repo.worktree_dir,
        &command,
        Some(&artifacts.temp_index),
        None,
        "read-tree",
    )?;
    Ok(())
}

/// Applies one target entry through Git's update-index command, never by editing index bytes.
pub(super) fn apply_update_to_temp_index(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    update: &IndexUpdate,
    temp_index: &Path,
) -> Result<(), GitError> {
    match (&update.object_id, update.mode) {
        (Some(object_id), Some(mode)) => {
            let cache_info = format!("{:o},{object_id},{}", mode.raw(), identity.path);
            let mut command = args(&[
                "-c",
                "core.splitIndex=false",
                "update-index",
                "--add",
                "--cacheinfo",
            ]);
            command.push(cache_info.into());
            command.push("--".into());
            checked(
                &repo.worktree_dir,
                &command,
                Some(temp_index),
                None,
                "update-index --cacheinfo",
            )?;
        }
        (None, None) => {
            let mut command = args(&["update-index", "--force-remove", "--"]);
            command.push(identity.path.as_str().into());
            checked(
                &repo.worktree_dir,
                &command,
                Some(temp_index),
                None,
                "update-index --force-remove",
            )?;
        }
        _ => {
            return Err(GitError::InvalidGitOutput {
                command: "index update",
            });
        }
    }
    Ok(())
}

/// Hashes opaque index bytes with Git while preserving the missing-index sentinel.
pub(super) fn fingerprint_bytes(
    repo: &GitCliRepo,
    bytes: Option<&[u8]>,
) -> Result<IndexFingerprint, GitError> {
    let object_id = bytes
        .map(|bytes| {
            super::super::command::hash_bytes(&repo.worktree_dir, bytes, repo.object_format)
        })
        .transpose()?;
    Ok(IndexFingerprint(object_id))
}

/// Computes the fingerprint of one Git-produced temporary index file.
pub(super) fn fingerprint_path(
    repo: &GitCliRepo,
    path: &Path,
) -> Result<IndexFingerprint, GitError> {
    fingerprint_bytes(repo, read_optional(path)?.as_deref())
}

/// Builds a filesystem error that retains the affected operation and path.
pub(super) fn io_error(operation: &'static str, path: &Path, error: std::io::Error) -> GitError {
    GitError::Io {
        operation,
        path: path.to_path_buf(),
        message: error.to_string(),
    }
}

/// Removes an owned temporary path while treating an already-absent path as clean.
pub(super) fn remove_owned_file(path: &Path) -> Result<(), GitError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error("remove owned temporary file", path, error)),
    }
}
