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
    let mut tmp = prepare_temp_file(target, expected, bytes, remove_if_empty)?;
    // Step 1: check target matches expected snapshot before moving it to backup.
    let mut target_handle = open_verified_target(target, expected, open_for_owned_delete)?;
    // Step 2: move that exact handle to a private sibling backup path without replacing.
    let backup_path = temp_sibling_path(target, "kode-bak");
    rename_owned_handle(&target_handle, &backup_path, false)
        .map_err(|error| format!("failed to stage existing worktree file into backup: {error}"))?;
    // Step 3: re-read backup bytes; restore with replace_if_exists = false on drift.
    if let Err(error) = verify_handle_matches(&mut target_handle, expected) {
        let _ = rename_owned_handle(&target_handle, target, false);
        return Err(error);
    }
    // Step 4/5: publish temp without replacing, or delete verified backup handle directly.
    if let Some((tmp_path, tmp_file)) = tmp.take() {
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
        let _ = delete_owned_handle(&target_handle);
    } else {
        delete_owned_handle(&target_handle)
            .map_err(|error| format!("failed to remove reverted file: {error}"))?;
    }
    let _ = sync_parent_dir(target);
    Ok(())
}

/// Portable non-Windows fallback using probed no-replace `hard_link` and verified backup swaps.
#[cfg(not(windows))]
fn swap_existing_target(
    target: &Path,
    expected: &ObservedFile,
    bytes: &[u8],
    remove_if_empty: bool,
    before_final_publish: impl FnOnce(),
) -> Result<(), String> {
    swap_existing_target_portable(
        target,
        expected,
        bytes,
        remove_if_empty,
        |src, dst| std::fs::hard_link(src, dst),
        before_final_publish,
    )
}

#[cfg(any(not(windows), test))]
fn swap_existing_target_portable(
    target: &Path,
    expected: &ObservedFile,
    bytes: &[u8],
    remove_if_empty: bool,
    probe_link: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
    before_final_publish: impl FnOnce(),
) -> Result<(), String> {
    let mut tmp = prepare_temp_file(target, expected, bytes, remove_if_empty)?;
    probe_hard_link_support(target, tmp.path(), probe_link)?;
    drop(open_verified_target(
        target,
        expected,
        open_for_verified_read,
    )?);
    let backup_path = temp_sibling_path(target, "kode-bak");
    std::fs::rename(target, &backup_path)
        .map_err(|error| format!("failed to move existing worktree file into backup: {error}"))?;
    let backup_handle = open_verified_target(&backup_path, expected, open_for_verified_read)
        .map_err(|error| restore_backup_path(&backup_path, target, error))?;
    if let Some((tmp_path, tmp_file)) = tmp.take() {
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
            drop(backup_handle);
            let reason = format!("failed to publish reverted worktree file: {error}");
            return Err(restore_backup_path(&backup_path, target, reason));
        }
    }
    finalize_backup_removal(&backup_path, backup_handle, expected)?;
    let _ = sync_parent_dir(target);
    Ok(())
}

/// Probes `hard_link` on a private sibling path before displacing `target`.
#[cfg(any(not(windows), test))]
fn probe_hard_link_support(
    target: &Path,
    existing_tmp: Option<&Path>,
    probe_link: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    let (probe_src, own_src) = match existing_tmp {
        Some(path) => (path.to_path_buf(), false),
        None => {
            let src = temp_sibling_path(target, "kode-probe-src");
            create_exclusive_owned_file(&src)
                .map_err(|error| format!("failed to create hard-link probe file: {error}"))?;
            (src, true)
        }
    };
    let probe_path = temp_sibling_path(target, "kode-probe");
    let link_res = probe_link(&probe_src, &probe_path);
    let remove_res = link_res
        .as_ref()
        .map_or(Ok(()), |_| std::fs::remove_file(&probe_path));
    if own_src {
        let _ = std::fs::remove_file(&probe_src);
    }
    link_res.map_err(|error| {
        format!("filesystem does not support hard links required for safe revert: {error}")
    })?;
    remove_res.map_err(|error| format!("failed to remove hard-link probe file: {error}"))
}

#[cfg(any(not(windows), test))]
fn restore_backup_path(backup_path: &Path, target: &Path, reason: String) -> String {
    match std::fs::hard_link(backup_path, target) {
        Ok(()) => {
            let _ = std::fs::remove_file(backup_path);
            reason
        }
        Err(restore_err) => format!(
            "{reason}; rollback failed: {restore_err} (backup preserved at {})",
            backup_path.display()
        ),
    }
}

/// Re-verifies the open backup handle before unlinking; retains conflict backups on drift.
#[cfg(any(not(windows), test))]
fn finalize_backup_removal(
    backup_path: &Path,
    mut backup_handle: File,
    expected: &ObservedFile,
) -> Result<(), String> {
    if let Err(error) = verify_handle_matches(&mut backup_handle, expected) {
        return Err(format!(
            "worktree backup changed after displacement; conflict backup preserved at {}: {error}",
            backup_path.display()
        ));
    }
    drop(backup_handle);
    std::fs::remove_file(backup_path).map_err(|error| {
        format!(
            "failed to remove verified backup (backup preserved at {}): {error}",
            backup_path.display()
        )
    })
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
    let tmp_path = temp_sibling_path(target, "kode-tmp");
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

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kode-pub-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    fn snapshot_of(path: &Path) -> ObservedFile {
        capture_worktree_snapshot(path)
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .observed
            .unwrap_or_else(|| panic!("missing snapshot"))
    }

    #[test]
    fn portable_swap_aborts_cleanly_when_hard_link_probe_fails() {
        let dir = test_dir("probe-fail");
        let target = dir.join("note.txt");
        let _ = std::fs::write(&target, b"original");
        let expected = snapshot_of(&target);
        let no_link = |_: &Path, _: &Path| Err(std::io::Error::from(ErrorKind::Unsupported));
        let err = swap_existing_target_portable(&target, &expected, b"new", false, no_link, || {})
            .expect_err("probe failure must abort");
        assert!(err.contains("hard links"), "unexpected error: {err}");
        assert_eq!(std::fs::read(&target).unwrap_or_default(), b"original");
        assert_eq!(std::fs::read_dir(&dir).map(Iterator::count).unwrap_or(0), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn portable_backup_and_rollback_keep_exact_backup_path() {
        let dir = test_dir("backup-keep");
        let (backup, target) = (dir.join("note.bak"), dir.join("note.txt"));
        let _ = std::fs::write(&backup, b"original");
        let expected = snapshot_of(&backup);
        let _ = std::fs::write(&backup, b"mutated-via-open-fd");
        let handle = File::open(&backup).unwrap_or_else(|e| panic!("{e}"));
        let err = finalize_backup_removal(&backup, handle, &expected).expect_err("drift must keep");
        assert!(err.contains(&backup.display().to_string()), "got: {err}");
        let _ = std::fs::write(&target, b"concurrent");
        let rb = restore_backup_path(&backup, &target, "publish failed".to_owned());
        assert!(rb.contains(&backup.display().to_string()), "got: {rb}");
        let saved = std::fs::read(&backup).unwrap_or_default();
        assert_eq!(saved, b"mutated-via-open-fd");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
