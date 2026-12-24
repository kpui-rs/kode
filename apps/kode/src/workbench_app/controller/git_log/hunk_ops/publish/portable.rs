// @author kongweiguang

//! Portable non-Windows backup-swap protocol retaining displaced originals without unlinking.

use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use kode_buffer::buffer::file_ownership::{
    create_exclusive_owned_file, open_for_verified_read, sync_parent_dir,
};

use super::{
    ObservedFile, WorktreePublishOutcome, concurrent_create_err, open_verified_target,
    prepare_temp_file, publish_no_replace, temp_path_in, verify_handle_matches,
};

pub(super) const REVERT_BACKUP_DIR_NAME: &str = "kode-revert-backups";

/// Replaces or removes `target` using probed `hard_link` and retains the displaced backup file.
pub(super) fn swap_existing_target_portable(
    target: &Path,
    backup_dir: Option<&Path>,
    expected: &ObservedFile,
    bytes: &[u8],
    remove_if_empty: bool,
    probe_link: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
    before_final_publish: impl FnOnce(),
) -> Result<WorktreePublishOutcome, String> {
    let mut tmp = prepare_temp_file(target, expected, bytes, remove_if_empty)?;
    probe_hard_link_support(target, tmp.path(), probe_link)?;
    drop(open_verified_target(
        target,
        expected,
        open_for_verified_read,
    )?);
    let backup_path = move_target_to_backup(target, backup_dir)?;
    let backup_handle = open_verified_target(&backup_path, expected, open_for_verified_read)
        .map_err(|error| restore_backup_path(&backup_path, target, error))?;
    if let Some((tmp_path, tmp_file)) = tmp.take() {
        before_final_publish();
        let publish_res = publish_no_replace(&tmp_file, &tmp_path, target);
        drop(tmp_file);
        if let Err(error) = publish_res {
            let _ = std::fs::remove_file(&tmp_path);
            if error.kind() == ErrorKind::AlreadyExists {
                return Err(concurrent_create_err(&backup_path));
            }
            drop(backup_handle);
            let reason = format!("failed to publish reverted worktree file: {error}");
            return Err(restore_backup_path(&backup_path, target, reason));
        }
    }
    let outcome = finalize_retained_backup(backup_path, backup_handle, expected, remove_if_empty);
    let _ = sync_parent_dir(target);
    Ok(outcome)
}

/// Moves `target` into `backup_dir` when writable on the same device, else a sibling backup path.
fn move_target_to_backup(target: &Path, backup_dir: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(dir) = backup_dir
        && std::fs::create_dir_all(dir).is_ok()
    {
        let repo_backup = temp_path_in(Some(dir), target, "kode-bak");
        match std::fs::rename(target, &repo_backup) {
            Ok(()) => return Ok(repo_backup),
            Err(error) if is_backup_dir_unavailable(&error) => {}
            Err(error) => {
                return Err(format!(
                    "failed to move existing worktree file into backup: {error}"
                ));
            }
        }
    }
    let sibling = temp_path_in(None, target, "kode-bak");
    std::fs::rename(target, &sibling)
        .map_err(|error| format!("failed to move existing worktree file into backup: {error}"))?;
    Ok(sibling)
}

fn is_backup_dir_unavailable(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::CrossesDevices
            | ErrorKind::PermissionDenied
            | ErrorKind::ReadOnlyFilesystem
            | ErrorKind::Unsupported
    )
}

/// Probes `hard_link` on a private sibling path before displacing `target`.
fn probe_hard_link_support(
    target: &Path,
    existing_tmp: Option<&Path>,
    probe_link: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    let (probe_src, own_src) = match existing_tmp {
        Some(path) => (path.to_path_buf(), false),
        None => {
            let src = temp_path_in(None, target, "kode-probe-src");
            create_exclusive_owned_file(&src)
                .map_err(|error| format!("failed to create hard-link probe file: {error}"))?;
            (src, true)
        }
    };
    let probe_path = temp_path_in(None, target, "kode-probe");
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

/// Re-verifies the backup handle without unlinking, eliminating the verify-to-unlink race.
fn finalize_retained_backup(
    backup_path: PathBuf,
    mut backup_handle: File,
    expected: &ObservedFile,
    remove_if_empty: bool,
) -> WorktreePublishOutcome {
    let action = if remove_if_empty {
        "worktree file removed"
    } else {
        "worktree updated"
    };
    let (conflict_detected, detail) = match verify_handle_matches(&mut backup_handle, expected) {
        Ok(()) => (false, action.to_owned()),
        Err(error) => (
            true,
            format!("{action}; concurrent write detected: {error}"),
        ),
    };
    drop(backup_handle);
    let _ = sync_parent_dir(&backup_path);
    WorktreePublishOutcome::PublishedWithRetainedBackup {
        backup_path,
        conflict_detected,
        detail,
    }
}

#[cfg(test)]
mod tests {
    use super::super::capture_worktree_snapshot;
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
        let err =
            swap_existing_target_portable(&target, None, &expected, b"new", false, no_link, || {})
                .expect_err("probe failure must abort");
        assert!(err.contains("hard links"), "unexpected error: {err}");
        assert_eq!(std::fs::read(&target).unwrap_or_default(), b"original");
        assert_eq!(std::fs::read_dir(&dir).map(Iterator::count).unwrap_or(0), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn portable_swap_retains_backup_in_backup_dir_and_falls_back() {
        let dir = test_dir("retain-dir");
        let backup_dir = dir.join(".git").join(REVERT_BACKUP_DIR_NAME);
        let target = dir.join("note.txt");
        let _ = std::fs::write(&target, b"original");
        let expected = snapshot_of(&target);
        let ok_link = |src: &Path, dst: &Path| std::fs::hard_link(src, dst);
        let outcome = swap_existing_target_portable(
            &target,
            Some(&backup_dir),
            &expected,
            b"reverted",
            false,
            ok_link,
            || {},
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let notice = outcome
            .retained_backup_notice()
            .unwrap_or_else(|| panic!("expected notice"));
        let WorktreePublishOutcome::PublishedWithRetainedBackup {
            backup_path,
            conflict_detected,
            ..
        } = outcome
        else {
            panic!("expected retained backup outcome");
        };
        assert!(!conflict_detected);
        assert!(backup_path.starts_with(&backup_dir));
        assert!(notice.contains(&backup_path.display().to_string()));
        assert_eq!(std::fs::read(&backup_path).unwrap_or_default(), b"original");
        assert_eq!(std::fs::read(&target).unwrap_or_default(), b"reverted");

        // `remove_if_empty` moves target into `backup_dir` and retains it instead of unlinking.
        let rm_expected = snapshot_of(&target);
        let rm_out = swap_existing_target_portable(
            &target,
            Some(&backup_dir),
            &rm_expected,
            b"",
            true,
            ok_link,
            || {},
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let WorktreePublishOutcome::PublishedWithRetainedBackup {
            backup_path: rm_bak,
            conflict_detected: rm_conflict,
            ..
        } = rm_out
        else {
            panic!("expected retained backup outcome for delete");
        };
        assert!(!rm_conflict && !target.exists() && rm_bak.starts_with(&backup_dir));
        assert_eq!(std::fs::read(&rm_bak).unwrap_or_default(), b"reverted");

        // Unavailable backup directory (blocked by a regular file) falls back to sibling backup.
        let blocker = dir.join("not-a-dir");
        let _ =
            std::fs::write(&target, b"fallback-orig").and_then(|()| std::fs::write(&blocker, b"x"));
        let fb_expected = snapshot_of(&target);
        let fb_out = swap_existing_target_portable(
            &target,
            Some(&blocker),
            &fb_expected,
            b"fallback-new",
            false,
            ok_link,
            || {},
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let WorktreePublishOutcome::PublishedWithRetainedBackup {
            backup_path: fb_bak,
            conflict_detected: fb_conflict,
            ..
        } = fb_out
        else {
            panic!("expected retained sibling backup outcome");
        };
        assert!(!fb_conflict && fb_bak.parent() == target.parent());
        assert_eq!(std::fs::read(&fb_bak).unwrap_or_default(), b"fallback-orig");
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
        let outcome = finalize_retained_backup(backup.clone(), handle, &expected, false);
        let notice = outcome
            .retained_backup_notice()
            .unwrap_or_else(|| panic!("expected conflict notice"));
        let WorktreePublishOutcome::PublishedWithRetainedBackup {
            backup_path,
            conflict_detected,
            ..
        } = outcome
        else {
            panic!("expected retained backup outcome");
        };
        assert!(conflict_detected && backup_path == backup);
        assert!(notice.contains(&backup.display().to_string()));
        assert!(notice.contains("conflict backup preserved at"));
        let _ = std::fs::write(&target, b"concurrent");
        let rb = restore_backup_path(&backup, &target, "publish failed".to_owned());
        assert!(rb.contains(&backup.display().to_string()), "got: {rb}");
        let saved = std::fs::read(&backup).unwrap_or_default();
        assert_eq!(saved, b"mutated-via-open-fd");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
