// @author kongweiguang

//! Race-free, handle-bound conditional publication and backup-swap revert helpers.

use std::fs::{File, Permissions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use kode_buffer::buffer::file_ownership::{
    FileFingerprint, create_exclusive_owned_file, open_for_verified_read,
    physical_identity_of_file, same_physical_identity, sync_parent_dir,
};
#[cfg(windows)]
use kode_buffer::buffer::file_ownership::{
    delete_owned_handle, open_for_owned_delete, rename_owned_handle,
};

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
            Ok((
                WorktreeSnapshot {
                    observed: Some(ObservedFile {
                        identity,
                        bytes: bytes.clone(),
                        permissions,
                    }),
                },
                bytes,
            ))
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
    snapshot: &WorktreeSnapshot,
    bytes: &[u8],
    remove_if_empty: bool,
    before_final_publish: impl FnOnce(),
) -> Result<(), String> {
    let Some(expected) = snapshot.observed.as_ref() else {
        if remove_if_empty {
            return verify_target_still_absent(target);
        }
        return publish_absent_target(target, bytes, before_final_publish);
    };
    swap_existing_target(
        target,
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
    let tmp_path = temp_sibling_path(target, "kode-tmp");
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

/// Executes the handle-bound backup-swap protocol for an existing target file.
#[cfg(windows)]
fn swap_existing_target(
    target: &Path,
    expected: &ObservedFile,
    bytes: &[u8],
    remove_if_empty: bool,
    before_final_publish: impl FnOnce(),
) -> Result<(), String> {
    let tmp = if remove_if_empty {
        None
    } else {
        let tmp_path = temp_sibling_path(target, "kode-tmp");
        let tmp_file = write_synced_temp_file(&tmp_path, bytes, Some(&expected.permissions))?;
        Some((tmp_path, tmp_file))
    };

    // Step 1: open target with DELETE ownership and verify identity + observed bytes.
    let mut target_handle = match open_for_owned_delete(target) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            cleanup_temp(tmp);
            return Err("worktree file was deleted concurrently; refresh and retry".to_owned());
        }
        Err(error) => {
            cleanup_temp(tmp);
            return Err(format!("failed to open worktree file for revert: {error}"));
        }
    };
    if let Err(error) = verify_handle_matches(&mut target_handle, expected) {
        cleanup_temp(tmp);
        return Err(error);
    }

    // Step 2: move that exact handle to a private sibling backup path without replacing.
    let backup_path = temp_sibling_path(target, "kode-bak");
    if let Err(error) = rename_owned_handle(&target_handle, &backup_path, false) {
        cleanup_temp(tmp);
        return Err(format!(
            "failed to stage existing worktree file into backup: {error}"
        ));
    }

    // Step 3: re-read backup bytes; restore with replace_if_exists = false on drift.
    if let Err(error) = verify_handle_matches(&mut target_handle, expected) {
        let _ = rename_owned_handle(&target_handle, target, false);
        cleanup_temp(tmp);
        return Err(error);
    }

    // Step 5: deletion removes the verified backup handle directly, never blind target path.
    let Some((tmp_path, tmp_file)) = tmp else {
        delete_owned_handle(&target_handle)
            .map_err(|error| format!("failed to remove reverted file: {error}"))?;
        let _ = sync_parent_dir(target);
        return Ok(());
    };

    // Step 4: publish temp file with replace_if_exists = false; leave any concurrent file intact.
    before_final_publish();
    let publish_res = rename_owned_handle(&tmp_file, target, false);
    drop(tmp_file);
    if let Err(error) = publish_res {
        let _ = std::fs::remove_file(&tmp_path);
        if error.kind() == ErrorKind::AlreadyExists {
            return Err(format!(
                "worktree file was created concurrently; refresh and retry (backup preserved at {})",
                backup_path.display()
            ));
        }
        let restore_note = match rename_owned_handle(&target_handle, target, false) {
            Ok(()) => String::new(),
            Err(_) => format!(" (backup preserved at {})", backup_path.display()),
        };
        return Err(format!(
            "failed to publish reverted worktree file: {error}{restore_note}"
        ));
    }

    // Only delete backup after the replacement landed cleanly at target.
    let _ = delete_owned_handle(&target_handle);
    let _ = sync_parent_dir(target);
    Ok(())
}

/// Portable non-Windows fallback using no-replace `hard_link` and verified backup swaps.
#[cfg(not(windows))]
fn swap_existing_target(
    target: &Path,
    expected: &ObservedFile,
    bytes: &[u8],
    remove_if_empty: bool,
    before_final_publish: impl FnOnce(),
) -> Result<(), String> {
    let tmp = if remove_if_empty {
        None
    } else {
        let tmp_path = temp_sibling_path(target, "kode-tmp");
        let tmp_file = write_synced_temp_file(&tmp_path, bytes, Some(&expected.permissions))?;
        Some((tmp_path, tmp_file))
    };

    let mut target_handle = match open_for_verified_read(target) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            cleanup_temp(tmp);
            return Err("worktree file was deleted concurrently; refresh and retry".to_owned());
        }
        Err(error) => {
            cleanup_temp(tmp);
            return Err(format!("failed to open worktree file for revert: {error}"));
        }
    };
    if let Err(error) = verify_handle_matches(&mut target_handle, expected) {
        cleanup_temp(tmp);
        return Err(error);
    }
    drop(target_handle);

    let backup_path = temp_sibling_path(target, "kode-bak");
    if let Err(error) = std::fs::rename(target, &backup_path) {
        cleanup_temp(tmp);
        return Err(format!(
            "failed to move existing worktree file into backup: {error}"
        ));
    }
    let mut backup_handle = match open_for_verified_read(&backup_path) {
        Ok(file) => file,
        Err(error) => {
            let _ = std::fs::hard_link(&backup_path, target);
            cleanup_temp(tmp);
            return Err(format!("failed to verify backup file: {error}"));
        }
    };
    if let Err(error) = verify_handle_matches(&mut backup_handle, expected) {
        drop(backup_handle);
        if std::fs::hard_link(&backup_path, target).is_ok() {
            let _ = std::fs::remove_file(&backup_path);
        }
        cleanup_temp(tmp);
        return Err(error);
    }
    drop(backup_handle);

    let Some((tmp_path, tmp_file)) = tmp else {
        std::fs::remove_file(&backup_path)
            .map_err(|error| format!("failed to remove reverted file: {error}"))?;
        let _ = sync_parent_dir(target);
        return Ok(());
    };

    before_final_publish();
    let publish_res = publish_no_replace(&tmp_file, &tmp_path, target);
    drop(tmp_file);
    if let Err(error) = publish_res {
        let _ = std::fs::remove_file(&tmp_path);
        if error.kind() == ErrorKind::AlreadyExists {
            return Err(format!(
                "worktree file was created concurrently; refresh and retry (backup preserved at {})",
                backup_path.display()
            ));
        }
        if std::fs::hard_link(&backup_path, target).is_ok() {
            let _ = std::fs::remove_file(&backup_path);
        }
        return Err(format!("failed to publish reverted worktree file: {error}"));
    }
    let _ = std::fs::remove_file(&backup_path);
    let _ = sync_parent_dir(target);
    Ok(())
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
    let write_res = (|| -> Result<(), String> {
        tmp_file
            .write_all(bytes)
            .map_err(|error| format!("failed to write temporary revert file: {error}"))?;
        if let Some(perms) = permissions {
            tmp_file
                .set_permissions(perms.clone())
                .map_err(|error| format!("failed to preserve file permissions: {error}"))?;
        }
        tmp_file
            .sync_all()
            .map_err(|error| format!("failed to sync temporary revert file: {error}"))?;
        Ok(())
    })();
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

fn cleanup_temp(tmp: Option<(PathBuf, File)>) {
    if let Some((path, file)) = tmp {
        drop(file);
        let _ = std::fs::remove_file(path);
    }
}

fn temp_sibling_path(target: &Path, tag: &str) -> PathBuf {
    let name = target
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("diff_revert");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    target.with_file_name(format!(".{name}.{tag}-{}-{nanos}", std::process::id()))
}
