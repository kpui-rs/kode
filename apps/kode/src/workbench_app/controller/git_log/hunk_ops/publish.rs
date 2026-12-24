// @author kongweiguang

//! Race-free, handle-bound conditional publication and backup-swap revert helpers.

#[cfg(any(not(windows), test))]
mod portable;

use std::fs::{File, Permissions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::buffer::file_ownership::{
    FileFingerprint, create_exclusive_owned_file, open_for_verified_read,
    physical_identity_of_file, same_physical_identity, sync_parent_dir,
};
#[cfg(windows)]
use kode_buffer::buffer::file_ownership::{
    delete_owned_handle, open_for_owned_delete, rename_owned_handle,
};

static NEXT_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Outcome of a conditional worktree publication or deletion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::workbench_app::controller::git_log) enum WorktreePublishOutcome {
    /// Target was cleanly replaced or removed with no retained backup file.
    Published,
    /// Worktree was updated or removed while retaining the displaced original at `backup_path`.
    #[cfg(any(not(windows), test))]
    PublishedWithRetainedBackup {
        backup_path: PathBuf,
        conflict_detected: bool,
        detail: String,
    },
}

impl WorktreePublishOutcome {
    /// Returns a non-fatal notice message when a displaced backup file was retained.
    pub(in crate::workbench_app::controller::git_log) fn retained_backup_notice(
        &self,
    ) -> Option<String> {
        match self {
            Self::Published => None,
            #[cfg(any(not(windows), test))]
            Self::PublishedWithRetainedBackup {
                backup_path,
                conflict_detected,
                detail,
            } => {
                let label = if *conflict_detected {
                    "conflict backup preserved at"
                } else {
                    "original backup retained at"
                };
                Some(format!("{detail}; {label} {}", backup_path.display()))
            }
        }
    }
}

/// Observed physical identity, exact raw bytes, and permissions captured prior to hunk revert.
#[derive(Debug)]
pub(super) struct WorktreeSnapshot {
    pub(super) observed: Option<ObservedFile>,
}

/// Exact observed state of an existing regular file.
#[derive(Debug)]
pub(super) struct ObservedFile {
    pub(super) identity: FileFingerprint,
    pub(super) bytes: Vec<u8>,
    pub(super) permissions: Permissions,
}

/// Returns `true` when the filesystem supplied a non-zero physical identity.
pub(super) const fn is_valid_identity(identity: &FileFingerprint) -> bool {
    identity.volume_serial != 0 || identity.file_index != 0
}

/// Reads an open handle from byte 0 while verifying stable physical identity across the read.
pub(super) fn read_handle_exact_with_identity(
    file: &mut File,
) -> Result<(FileFingerprint, Vec<u8>, Permissions), String> {
    let before = physical_identity_of_file(file)
        .map_err(|error| format!("failed to capture worktree file identity: {error}"))?;
    if !is_valid_identity(&before) {
        return Err("filesystem did not report a stable physical file identity".to_owned());
    }
    let permissions = file
        .metadata()
        .map_err(|error| format!("failed to read worktree file metadata: {error}"))?
        .permissions();
    file.seek(SeekFrom::Start(0))
        .map_err(|error| format!("failed to seek worktree file: {error}"))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| format!("failed to read worktree file: {error}"))?;
    let after = physical_identity_of_file(file)
        .map_err(|error| format!("failed to re-verify worktree file identity: {error}"))?;
    if !same_physical_identity(&after, &before) {
        return Err("worktree file identity changed while reading; refresh and retry".to_owned());
    }
    Ok((before, bytes, permissions))
}

/// Captures the exact worktree snapshot without following a final symlink.
pub(super) fn capture_worktree_snapshot(
    target: &Path,
) -> Result<(WorktreeSnapshot, Vec<u8>), String> {
    match open_for_verified_read(target) {
        Ok(mut file) => {
            let (identity, bytes, permissions) = read_handle_exact_with_identity(&mut file)?;
            let observed = Some(ObservedFile {
                identity,
                bytes: bytes.clone(),
                permissions,
            });
            Ok((WorktreeSnapshot { observed }, bytes))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            Ok((WorktreeSnapshot { observed: None }, Vec::new()))
        }
        Err(error) => Err(format!("failed to read worktree file: {error}")),
    }
}

/// Publishes reverted bytes without overwriting concurrently created or modified files.
pub(super) fn publish_worktree_atomic(
    target: &Path,
    git_dir: &Path,
    snapshot: &WorktreeSnapshot,
    bytes: &[u8],
    remove_if_empty: bool,
    before_final_publish: impl FnOnce(),
) -> Result<WorktreePublishOutcome, String> {
    let Some(expected) = snapshot.observed.as_ref() else {
        if remove_if_empty {
            verify_target_still_absent(target)?;
        } else {
            publish_absent_target(target, bytes, before_final_publish)?;
        }
        return Ok(WorktreePublishOutcome::Published);
    };
    swap_existing_target(
        target,
        git_dir,
        expected,
        bytes,
        remove_if_empty,
        before_final_publish,
    )
}

fn verify_target_still_absent(target: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(target) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Ok(_) => Err("worktree file was created concurrently; refresh and retry".to_owned()),
        Err(error) => Err(format!("failed to inspect worktree file: {error}")),
    }
}

/// Publishes a new file strictly with `replace_if_exists = false` so recreated files survive.
fn publish_absent_target(
    target: &Path,
    bytes: &[u8],
    before_final_publish: impl FnOnce(),
) -> Result<(), String> {
    verify_target_still_absent(target)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("failed to create parent directory: {error}"))?;
    }
    let tmp_path = temp_path_in(None, target, "kode-tmp");
    let tmp_file = write_synced_temp_file(&tmp_path, bytes, None)?;
    before_final_publish();
    let publish_res = publish_no_replace(&tmp_file, &tmp_path, target);
    drop(tmp_file);
    if let Err(error) = publish_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(if error.kind() == ErrorKind::AlreadyExists {
            "worktree file was created concurrently; refresh and retry".to_owned()
        } else {
            format!("failed to create worktree file: {error}")
        });
    }
    let _ = sync_parent_dir(target);
    Ok(())
}

fn concurrent_create_err(backup_path: &Path) -> String {
    format!(
        "worktree file was created concurrently; refresh and retry (backup preserved at {})",
        backup_path.display()
    )
}

/// Executes the handle-bound backup-swap protocol for an existing target file.
#[cfg(windows)]
fn swap_existing_target(
    target: &Path,
    git_dir: &Path,
    expected: &ObservedFile,
    bytes: &[u8],
    remove_if_empty: bool,
    before_final_publish: impl FnOnce(),
) -> Result<WorktreePublishOutcome, String> {
    let _ = git_dir;
    let mut tmp = prepare_temp_file(target, expected, bytes, remove_if_empty)?;
    let mut target_handle = open_verified_target(target, expected, open_for_owned_delete)?;
    let backup_path = temp_path_in(None, target, "kode-bak");
    rename_owned_handle(&target_handle, &backup_path, false)
        .map_err(|error| format!("failed to stage existing worktree file into backup: {error}"))?;
    if let Err(error) = verify_handle_matches(&mut target_handle, expected) {
        let _ = rename_owned_handle(&target_handle, target, false);
        return Err(error);
    }
    if let Some((tmp_path, tmp_file)) = tmp.take() {
        before_final_publish();
        let publish_res = rename_owned_handle(&tmp_file, target, false);
        drop(tmp_file);
        if let Err(error) = publish_res {
            let _ = std::fs::remove_file(&tmp_path);
            if error.kind() == ErrorKind::AlreadyExists {
                return Err(concurrent_create_err(&backup_path));
            }
            let note = match rename_owned_handle(&target_handle, target, false) {
                Ok(()) => String::new(),
                Err(_) => format!(" (backup preserved at {})", backup_path.display()),
            };
            return Err(format!(
                "failed to publish reverted worktree file: {error}{note}"
            ));
        }
        let _ = delete_owned_handle(&target_handle);
    } else {
        delete_owned_handle(&target_handle)
            .map_err(|error| format!("failed to remove reverted file: {error}"))?;
    }
    let _ = sync_parent_dir(target);
    Ok(WorktreePublishOutcome::Published)
}

/// Portable non-Windows path using probed `hard_link` and retained repo-local backups.
#[cfg(not(windows))]
fn swap_existing_target(
    target: &Path,
    git_dir: &Path,
    expected: &ObservedFile,
    bytes: &[u8],
    remove_if_empty: bool,
    before_final_publish: impl FnOnce(),
) -> Result<WorktreePublishOutcome, String> {
    let backup_dir = git_dir.join(portable::REVERT_BACKUP_DIR_NAME);
    portable::swap_existing_target_portable(
        target,
        Some(&backup_dir),
        expected,
        bytes,
        remove_if_empty,
        |src, dst| std::fs::hard_link(src, dst),
        before_final_publish,
    )
}

struct TempGuard(Option<(PathBuf, File)>);
impl TempGuard {
    #[cfg(any(not(windows), test))]
    fn path(&self) -> Option<&Path> {
        self.0.as_ref().map(|(path, _)| path.as_path())
    }
    fn take(&mut self) -> Option<(PathBuf, File)> {
        self.0.take()
    }
}
impl Drop for TempGuard {
    fn drop(&mut self) {
        if let Some((path, file)) = self.0.take() {
            drop(file);
            let _ = std::fs::remove_file(path);
        }
    }
}

fn prepare_temp_file(
    target: &Path,
    expected: &ObservedFile,
    bytes: &[u8],
    remove_if_empty: bool,
) -> Result<TempGuard, String> {
    if remove_if_empty {
        return Ok(TempGuard(None));
    }
    let tmp_path = temp_path_in(None, target, "kode-tmp");
    let tmp_file = write_synced_temp_file(&tmp_path, bytes, Some(&expected.permissions))?;
    Ok(TempGuard(Some((tmp_path, tmp_file))))
}

fn open_verified_target(
    target: &Path,
    expected: &ObservedFile,
    open: impl FnOnce(&Path) -> std::io::Result<File>,
) -> Result<File, String> {
    let mut handle = match open(target) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err("worktree file was deleted concurrently; refresh and retry".to_owned());
        }
        Err(error) => return Err(format!("failed to open worktree file for revert: {error}")),
    };
    verify_handle_matches(&mut handle, expected)?;
    Ok(handle)
}

fn verify_handle_matches(file: &mut File, expected: &ObservedFile) -> Result<(), String> {
    let (actual_id, actual_bytes, _perms) = read_handle_exact_with_identity(file)?;
    if !same_physical_identity(&actual_id, &expected.identity) {
        return Err("worktree file identity changed concurrently; refresh and retry".to_owned());
    }
    if actual_bytes != expected.bytes {
        return Err("worktree file was modified concurrently; refresh and retry".to_owned());
    }
    Ok(())
}

fn write_synced_temp_file(
    tmp_path: &Path,
    bytes: &[u8],
    permissions: Option<&Permissions>,
) -> Result<File, String> {
    let mut tmp_file = create_exclusive_owned_file(tmp_path)
        .map_err(|error| format!("failed to create temporary revert file: {error}"))?;
    let mut write_res = tmp_file
        .write_all(bytes)
        .map_err(|error| format!("failed to write temporary revert file: {error}"));
    if write_res.is_ok()
        && let Some(perms) = permissions
    {
        write_res = tmp_file
            .set_permissions(perms.clone())
            .map_err(|error| format!("failed to preserve file permissions: {error}"));
    }
    if write_res.is_ok() {
        write_res = tmp_file
            .sync_all()
            .map_err(|error| format!("failed to sync temporary revert file: {error}"));
    }
    if let Err(error) = write_res {
        drop(tmp_file);
        let _ = std::fs::remove_file(tmp_path);
        return Err(error);
    }
    Ok(tmp_file)
}

fn publish_no_replace(tmp_file: &File, tmp_path: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let _ = tmp_path;
        rename_owned_handle(tmp_file, target, false)
    }
    #[cfg(not(windows))]
    {
        let _ = tmp_file;
        std::fs::hard_link(tmp_path, target)?;
        let _ = std::fs::remove_file(tmp_path);
        Ok(())
    }
}

fn temp_path_in(dir: Option<&Path>, target: &Path, tag: &str) -> PathBuf {
    let name = target
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("diff_revert");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = NEXT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file = format!(".{name}.{tag}-{}-{nanos}-{seq}", std::process::id());
    dir.map_or_else(|| target.with_file_name(&file), |d| d.join(&file))
}
