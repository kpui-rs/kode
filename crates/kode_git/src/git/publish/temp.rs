// @author kongweiguang

//! Same-directory temporary index ownership, retained lock handles, and Git CLI preflight helpers.

use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::command::{append_suffix, args, checked};
use super::super::error::GitError;
use super::super::identity::{GitSnapshotIdentity, IndexFingerprint};
use super::super::repo::GitCliRepo;
use super::IndexUpdate;
pub(super) use super::ownership::io_error;
use super::ownership::{
    FileFingerprint, capture_file_identity, create_exclusive_owned_file, delete_owned_file,
    is_real_dir_no_follow, same_physical_identity, sync_parent_dir, verify_owned_handle_path,
};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

/// Owns only the transaction-private temp dir, temp index, and lock file created by one run.
pub(in crate::git) struct TempArtifacts {
    pub(in crate::git) temp_dir: PathBuf,
    pub(in crate::git) temp_index: PathBuf,
    #[cfg(test)]
    pub(in crate::git) temp_index_lock: PathBuf,
    pub(in crate::git) index_lock: PathBuf,
    pub(in crate::git) owns_temp_index: bool,
    pub(in crate::git) owns_index_lock: bool,
    owns_temp_dir: bool,
    temp_index_file: Option<File>,
    temp_index_identity: Option<FileFingerprint>,
    index_lock_file: Option<File>,
    index_lock_identity: Option<FileFingerprint>,
}

impl TempArtifacts {
    /// Reserves a transaction-private subdirectory inside `.git` and creates its temp index.
    pub(in crate::git) fn new(index_path: &Path) -> Result<Self, GitError> {
        let parent = index_path.parent().ok_or(GitError::InvalidGitOutput {
            command: "rev-parse --git-path index",
        })?;
        for _ in 0..128 {
            let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let temp_dir = parent.join(format!(".kode-tmp-{}-{id}", std::process::id()));
            match std::fs::create_dir(&temp_dir) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(io_error("create temporary directory", &temp_dir, error)),
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&temp_dir, std::fs::Permissions::from_mode(0o700));
            }
            let temp_index = temp_dir.join("index");
            #[cfg(test)]
            let temp_index_lock = temp_dir.join("index.lock");
            match create_exclusive_owned_file(&temp_index) {
                Ok(file) => {
                    let identity = match capture_file_identity(&file, &temp_index) {
                        Ok(identity) => identity,
                        Err(error) => {
                            #[cfg(windows)]
                            let _ = super::ownership::delete_owned_handle(&file);
                            drop(file);
                            let _ = std::fs::remove_dir(&temp_dir);
                            return Err(error);
                        }
                    };
                    return Ok(Self {
                        #[cfg(test)]
                        temp_index_lock,
                        index_lock: append_suffix(index_path, ".lock"),
                        temp_dir,
                        temp_index,
                        owns_temp_index: true,
                        owns_index_lock: false,
                        owns_temp_dir: true,
                        temp_index_file: Some(file),
                        temp_index_identity: Some(identity),
                        index_lock_file: None,
                        index_lock_identity: None,
                    });
                }
                Err(error) => {
                    let _ = std::fs::remove_dir(&temp_dir);
                    return Err(io_error("create temporary index", &temp_index, error));
                }
            }
        }
        Err(GitError::Io {
            operation: "reserve temporary index",
            path: parent.to_path_buf(),
            message: "could not find an unused temporary directory".to_owned(),
        })
    }

    /// Acquires `<index>.lock` with `create_new` semantics and retains its exclusive handle.
    pub(in crate::git) fn acquire_exclusive_index_lock(&mut self) -> Result<(), GitError> {
        match create_exclusive_owned_file(&self.index_lock) {
            Ok(file) => {
                let identity = capture_file_identity(&file, &self.index_lock)?;
                self.index_lock_file = Some(file);
                self.index_lock_identity = Some(identity);
                self.owns_index_lock = true;
                Ok(())
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(GitError::ActiveIndexLock {
                    path: self.index_lock.clone(),
                })
            }
            Err(error) => Err(io_error("create index lock", &self.index_lock, error)),
        }
    }

    /// Provides mutable access to the retained lock handle for tests simulating partial writes.
    #[cfg(test)]
    pub(in crate::git) fn index_lock_file_mut(&mut self) -> Option<&mut File> {
        self.index_lock_file.as_mut()
    }

    /// Exposes `publish_owned_index_lock` to crate-internal failure-continuity tests.
    #[cfg(test)]
    pub(in crate::git) fn publish_owned_index_lock_for_test(
        &mut self,
        target: &Path,
    ) -> Result<(), GitError> {
        self.publish_owned_index_lock(target)
    }

    /// Writes `bytes` through the retained lock handle and syncs them durably.
    ///
    /// Immutable physical ownership stays intact even when `write_all` or `sync_all` fails,
    /// so `Drop` still deletes our owned lock cleanly.
    pub(super) fn write_index_lock_bytes(&mut self, bytes: &[u8]) -> Result<(), GitError> {
        self.verify_owned_index_lock()?;
        let Some(file) = self.index_lock_file.as_mut() else {
            return Err(GitError::ActiveIndexLock {
                path: self.index_lock.clone(),
            });
        };
        file.set_len(0)
            .and_then(|()| file.seek(SeekFrom::Start(0)))
            .and_then(|_| file.write_all(bytes))
            .and_then(|()| file.sync_all())
            .map_err(|error| io_error("write index lock", &self.index_lock, error))?;
        self.verify_owned_index_lock()
    }

    /// Verifies that the retained lock handle is live and still names the exact owned lock file.
    pub(super) fn verify_owned_index_lock(&self) -> Result<(), GitError> {
        if !self.owns_index_lock {
            return Err(GitError::ActiveIndexLock {
                path: self.index_lock.clone(),
            });
        }
        let (Some(file), Some(expected)) = (&self.index_lock_file, &self.index_lock_identity)
        else {
            return Err(GitError::ActiveIndexLock {
                path: self.index_lock.clone(),
            });
        };
        if !verify_owned_handle_path(file, &self.index_lock, expected) {
            return Err(GitError::ActiveIndexLock {
                path: self.index_lock.clone(),
            });
        }
        Ok(())
    }

    /// Publishes our verified retained lock handle to `target`, preserving it on failed rename.
    ///
    /// On Windows the handle stays live through `SetFileInformationByHandle(FileRenameInfoEx/FileRenameInfo)`,
    /// eliminating any close-before-rename replacement window. On failure, if our lock remains
    /// physically owned and present, ownership stays active so recovery retains lock continuity.
    pub(super) fn publish_owned_index_lock(&mut self, target: &Path) -> Result<(), GitError> {
        if let Err(error) = self.verify_owned_index_lock() {
            self.relinquish_index_lock();
            return Err(error);
        }
        let rename_result = {
            #[cfg(windows)]
            {
                let Some(file) = self.index_lock_file.as_ref() else {
                    self.relinquish_index_lock();
                    return Err(GitError::ActiveIndexLock {
                        path: self.index_lock.clone(),
                    });
                };
                super::ownership::rename_owned_handle(file, target, true)
            }
            #[cfg(not(windows))]
            {
                // POSIX has no handle-bound rename syscall; keep the fd open through rename and
                // rely on post-failure verification to preserve continuity if our lock survived.
                std::fs::rename(&self.index_lock, target)
            }
        };
        match rename_result {
            Ok(()) => {
                self.mark_index_lock_published();
                let _ = sync_parent_dir(target);
                Ok(())
            }
            Err(error) => {
                if self.verify_owned_index_lock().is_err() {
                    self.relinquish_index_lock();
                }
                Err(io_error("rename index lock", target, error))
            }
        }
    }

    /// Releases the owned index lock through its retained handle (or fails closed).
    pub(super) fn release_owned_index_lock(&mut self) -> Result<(), GitError> {
        if !self.owns_index_lock {
            return Ok(());
        }
        let file = self.index_lock_file.take();
        let expected = self.index_lock_identity.take();
        self.owns_index_lock = false;
        let (Some(file), Some(expected)) = (file, expected) else {
            return Err(GitError::ActiveIndexLock {
                path: self.index_lock.clone(),
            });
        };
        delete_owned_file(&file, &self.index_lock, &expected)
    }

    /// Marks the real lock path as consumed by successful publication or recovery replacement.
    pub(super) fn mark_index_lock_published(&mut self) {
        self.relinquish_index_lock();
    }

    /// Clears ownership metadata without deleting a lock file owned by another process.
    pub(super) fn relinquish_index_lock(&mut self) {
        self.owns_index_lock = false;
        self.index_lock_file = None;
        self.index_lock_identity = None;
    }

    /// Retains the verified preflight temp index handle alongside its physical identity.
    ///
    /// Keeping the handle open through cleanup prevents inode reuse on Unix and allows Windows
    /// to delete the exact verified file object via `delete_owned_handle`.
    pub(in crate::git) fn record_verified_temp_index(
        &mut self,
        file: File,
        identity: FileFingerprint,
    ) {
        self.temp_index_file = Some(file);
        self.temp_index_identity = Some(identity);
    }

    /// Removes only our owned temp index and empty private dir; never removes `index.lock`.
    ///
    /// When no retained open handle exists (for example after closing it for a Git subprocess
    /// whose preflight subsequently failed), fail closed and preserve both `temp_index` and the
    /// private directory rather than deleting by pathname and identity alone.
    pub(in crate::git) fn cleanup_temp_files(&mut self) -> Result<(), GitError> {
        let mut preserved_unverified = false;
        if self.owns_temp_index {
            let file = self.temp_index_file.take();
            let expected = self.temp_index_identity.take();
            self.owns_temp_index = false;
            if let (Some(file), Some(expected)) = (file, expected) {
                let _ = delete_owned_file(&file, &self.temp_index, &expected);
            } else {
                preserved_unverified = true;
            }
        }
        if self.owns_temp_dir {
            self.owns_temp_dir = false;
            if !preserved_unverified && is_real_dir_no_follow(&self.temp_dir) {
                // Non-recursive removal preserves any unexpected/unowned companion files.
                let _ = std::fs::remove_dir(&self.temp_dir);
            }
        }
        Ok(())
    }
}

impl Drop for TempArtifacts {
    /// Best-effort cleanup deletes only owned handles/private temp files, never unowned entries.
    fn drop(&mut self) {
        if self.owns_index_lock {
            let file = self.index_lock_file.take();
            let expected = self.index_lock_identity.take();
            self.owns_index_lock = false;
            if let (Some(file), Some(expected)) = (file, expected) {
                let _ = delete_owned_file(&file, &self.index_lock, &expected);
            }
        }
        let _ = self.cleanup_temp_files();
    }
}

/// Initializes the temp index inside our transaction-private directory via its retained handle.
pub(super) fn prepare_temp_index(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    original_index: Option<&[u8]>,
    artifacts: &mut TempArtifacts,
) -> Result<(), GitError> {
    if let Some(bytes) = original_index {
        let Some(mut file) = artifacts.temp_index_file.take() else {
            return Err(GitError::Io {
                operation: "initialize temporary index",
                path: artifacts.temp_index.clone(),
                message: "retained temporary index handle is unavailable".to_owned(),
            });
        };
        let Some(expected) = artifacts.temp_index_identity.take() else {
            return Err(GitError::Io {
                operation: "initialize temporary index",
                path: artifacts.temp_index.clone(),
                message: "missing temporary index physical identity".to_owned(),
            });
        };
        if let Err(error) = file
            .set_len(0)
            .and_then(|()| file.seek(SeekFrom::Start(0)))
            .and_then(|_| file.write_all(bytes))
            .and_then(|()| file.sync_all())
        {
            artifacts.temp_index_file = Some(file);
            artifacts.temp_index_identity = Some(expected);
            return Err(io_error(
                "copy temporary index",
                &artifacts.temp_index,
                error,
            ));
        }
        let actual = capture_file_identity(&file, &artifacts.temp_index)?;
        if !same_physical_identity(&actual, &expected) {
            return Err(GitError::Conflict {
                hunk: identity.hunk_id,
            });
        }
        // Release the handle so Git can atomically replace temp_index inside our private dir.
        // Without a retained handle, cleanup fails closed instead of unlinking by pathname alone.
        drop(file);
        return Ok(());
    }
    if let (Some(file), Some(expected)) = (
        artifacts.temp_index_file.take(),
        artifacts.temp_index_identity.take(),
    ) {
        delete_owned_file(&file, &artifacts.temp_index, &expected)?;
    }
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

/// Applies one target entry via NUL-delimited `update-index -z --index-info` for literal safety.
pub(super) fn apply_update_to_temp_index(
    repo: &GitCliRepo,
    identity: &GitSnapshotIdentity,
    update: &IndexUpdate,
    artifacts: &mut TempArtifacts,
) -> Result<(), GitError> {
    let input = match (&update.object_id, update.mode) {
        (Some(object_id), Some(mode)) => {
            format!("{:o} {}\t{}\0", mode.raw(), object_id, identity.path).into_bytes()
        }
        (None, None) => {
            let zero_oid = "0".repeat(repo.object_format.hex_len());
            format!("0 {zero_oid}\t{}\0", identity.path).into_bytes()
        }
        _ => {
            return Err(GitError::InvalidGitOutput {
                command: "index update",
            });
        }
    };
    checked(
        &repo.worktree_dir,
        &args(&[
            "-c",
            "core.splitIndex=false",
            "update-index",
            "-z",
            "--index-info",
        ]),
        Some(&artifacts.temp_index),
        Some(&input),
        "update-index --index-info",
    )?;
    Ok(())
}

/// Hashes opaque index bytes with Git while preserving the missing-index sentinel.
pub(in crate::git) fn fingerprint_bytes(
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
