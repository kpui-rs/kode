// @author kongweiguang

//! Protected deletion, Trash, symlink, identity, and cross-volume recovery tests.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use kpui::TrashOutcome;

use crate::workspace::{
    DeleteMode, FileOpError, FileOpLifecycle, MoveOutcome, PermanentDeleteConfirmation,
    deduplicate_delete_paths,
};

use super::common::{Hooks, TestDir};

/// Rejects root, Git, and recovery paths and removes overlapping selections only once.
#[test]
fn protected_paths_and_parent_child_deduplication() {
    let temp = TestDir::new("protected");
    let recovery = temp.join("recovery");
    std::fs::create_dir_all(temp.join(".git")).unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::create_dir_all(&recovery).unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::create_dir_all(temp.join("dir")).unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::write(temp.join(".git/config"), b"git")
        .unwrap_or_else(|error| panic!("write: {error}"));
    std::fs::write(recovery.join("journal"), b"wal")
        .unwrap_or_else(|error| panic!("write: {error}"));
    std::fs::write(temp.join("dir/child.rs"), b"child")
        .unwrap_or_else(|error| panic!("write: {error}"));
    let lifecycle = FileOpLifecycle::new(temp.path()).with_recovery_dir(&recovery);
    for protected in [
        Path::new(""),
        Path::new(".git/config"),
        Path::new("recovery/journal"),
    ] {
        let target = lifecycle
            .delete_target(protected)
            .unwrap_or_else(|error| panic!("snapshot: {error}"));
        let result = lifecycle.delete(&[target], confirmed());
        assert!(matches!(result, Err(FileOpError::ProtectedPath(_))));
    }
    let parent = temp.join("dir");
    let child = temp.join("dir/child.rs");
    assert_eq!(
        deduplicate_delete_paths(&[child.clone(), parent.clone(), child]),
        vec![parent]
    );
    let targets = vec![
        lifecycle
            .delete_target(Path::new("dir/child.rs"))
            .unwrap_or_else(|error| panic!("target: {error}")),
        lifecycle
            .delete_target(Path::new("dir"))
            .unwrap_or_else(|error| panic!("target: {error}")),
    ];
    let outcomes = lifecycle
        .delete(&targets, confirmed())
        .unwrap_or_else(|error| panic!("delete: {error}"));
    assert_eq!(outcomes.len(), 1);
    assert!(!temp.join("dir").exists());
    assert!(temp.join(".git/config").is_file());
    assert!(recovery.join("journal").is_file());
}

/// Proves every required Trash failure leaves source intact and never calls permanent removal.
#[test]
fn trash_failures_never_fall_back_to_permanent_delete() {
    let temp = TestDir::new("trash");
    let hooks = Arc::new(Hooks::default());
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks.clone());
    for (index, outcome) in [
        TrashOutcome::Unavailable,
        TrashOutcome::PermissionDenied,
        TrashOutcome::Failed,
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("file-{index}.rs");
        std::fs::write(temp.join(&name), b"source")
            .unwrap_or_else(|error| panic!("write: {error}"));
        *hooks
            .trash_outcome
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(outcome);
        let target = lifecycle
            .delete_target(Path::new(&name))
            .unwrap_or_else(|error| panic!("target: {error}"));
        let result = lifecycle.delete(&[target], DeleteMode::Trash);
        assert!(
            matches!(result, Err(FileOpError::TrashFailed { outcome: actual, .. }) if actual == outcome)
        );
        assert!(temp.join(name).is_file());
    }
    assert_eq!(hooks.removal_count(), 0);
}

/// Requires confirmation and re-verifies the exact pre-dialog identity.
#[test]
fn permanent_delete_requires_confirmation_and_current_identity() {
    let temp = TestDir::new("identity");
    let path = temp.join("file.rs");
    std::fs::write(&path, b"one").unwrap_or_else(|error| panic!("write: {error}"));
    let lifecycle = FileOpLifecycle::new(temp.path());
    let target = lifecycle
        .delete_target(Path::new("file.rs"))
        .unwrap_or_else(|error| panic!("target: {error}"));
    let unconfirmed = DeleteMode::Permanent(PermanentDeleteConfirmation::new(false));
    assert!(matches!(
        lifecycle.delete(std::slice::from_ref(&target), unconfirmed),
        Err(FileOpError::ConfirmationRequired)
    ));
    std::fs::write(&path, b"two-longer").unwrap_or_else(|error| panic!("write: {error}"));
    assert!(matches!(
        lifecycle.delete(&[target], confirmed()),
        Err(FileOpError::IdentityChanged(_))
    ));
    assert!(path.is_file());
    let current = lifecycle
        .delete_target(Path::new("file.rs"))
        .unwrap_or_else(|error| panic!("target: {error}"));
    lifecycle
        .delete(&[current], confirmed())
        .unwrap_or_else(|error| panic!("delete: {error}"));
    assert!(!path.exists());
}

/// Deletes a directory symlink itself while preserving the link target and its children.
#[test]
fn symlink_delete_removes_only_the_link() {
    let temp = TestDir::new("symlink");
    std::fs::create_dir(temp.join("actual")).unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::write(temp.join("actual/inside.txt"), b"safe")
        .unwrap_or_else(|error| panic!("write: {error}"));
    create_directory_link(Path::new("actual"), &temp.join("link"))
        .unwrap_or_else(|error| panic!("symlink: {error}"));
    let lifecycle = FileOpLifecycle::new(temp.path());
    let target = lifecycle
        .delete_target(Path::new("link"))
        .unwrap_or_else(|error| panic!("target: {error}"));
    lifecycle
        .delete(&[target], confirmed())
        .unwrap_or_else(|error| panic!("delete: {error}"));
    assert!(std::fs::symlink_metadata(temp.join("link")).is_err());
    assert_eq!(
        std::fs::read(temp.join("actual/inside.txt"))
            .unwrap_or_else(|error| panic!("read: {error}")),
        b"safe"
    );
}

/// Preserves links as links on hosts that support creating them without extra privileges.
#[cfg(unix)]
#[test]
fn copy_preserves_symlinks_without_following_targets() {
    let temp = TestDir::new("copy-link");
    std::fs::create_dir(temp.join("actual")).unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::write(temp.join("actual/inside.txt"), b"safe")
        .unwrap_or_else(|error| panic!("write: {error}"));
    create_directory_link(Path::new("actual"), &temp.join("link"))
        .unwrap_or_else(|error| panic!("symlink: {error}"));
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(Arc::new(Hooks::default()));
    lifecycle
        .copy(Path::new("link"), Path::new("copied"))
        .unwrap_or_else(|error| panic!("copy: {error}"));
    assert_eq!(
        std::fs::read_link(temp.join("copied"))
            .unwrap_or_else(|error| panic!("read link: {error}")),
        Path::new("actual")
    );
    assert!(
        std::fs::symlink_metadata(temp.join("copied"))
            .unwrap_or_else(|error| panic!("metadata: {error}"))
            .file_type()
            .is_symlink()
    );
    assert!(temp.join("actual/inside.txt").is_file());
}

/// Reports unsupported Windows link creation explicitly and never copies target contents.
#[cfg(windows)]
#[test]
fn copy_link_privilege_failure_never_falls_back_to_target_content() {
    let temp = TestDir::new("copy-link-denied");
    std::fs::create_dir(temp.join("actual")).unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::write(temp.join("actual/inside.txt"), b"safe")
        .unwrap_or_else(|error| panic!("write: {error}"));
    create_directory_link(Path::new("actual"), &temp.join("link"))
        .unwrap_or_else(|error| panic!("junction: {error}"));
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(Arc::new(Hooks::default()));
    let result = lifecycle.copy(Path::new("link"), Path::new("copied"));
    match result {
        Err(FileOpError::Unsupported(_)) => {}
        other => panic!("unexpected link-copy result: {other:?}"),
    }
    assert!(!temp.join("copied").exists());
    assert!(temp.join("actual/inside.txt").is_file());
}

/// Forces cross-volume fallback and source-delete failure; both files must survive.
#[test]
fn cross_volume_source_delete_failure_preserves_source_and_destination() {
    let temp = TestDir::new("move-retained");
    let source = temp.join("source.rs");
    let destination = temp.join("destination.rs");
    std::fs::write(&source, b"verified").unwrap_or_else(|error| panic!("write: {error}"));
    let hooks = Arc::new(Hooks::default());
    *hooks
        .cross_volume
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((source.clone(), destination.clone()));
    hooks.fail_source_removal.store(true, Ordering::Release);
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let outcome = lifecycle
        .move_path(Path::new("source.rs"), Path::new("destination.rs"))
        .unwrap_or_else(|error| panic!("move: {error}"));
    match outcome {
        MoveOutcome::PartialSourceRetained(retention) => {
            assert!(retention.is_rollback_completed());
            assert_eq!(retention.retained_source_path(), source);
        }
        other => panic!("unexpected move outcome: {other:?}"),
    }
    assert_eq!(
        std::fs::read(source).unwrap_or_else(|error| panic!("read: {error}")),
        b"verified"
    );
    assert_eq!(
        std::fs::read(destination).unwrap_or_else(|error| panic!("read: {error}")),
        b"verified"
    );
}

/// Restores a directory from the verified destination when deletion fails after child removal.
#[test]
fn partial_directory_delete_restores_full_source_and_preserves_destination() {
    let temp = TestDir::new("move-partial-dir");
    std::fs::create_dir(temp.join("source-dir")).unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::write(temp.join("source-dir/inside.txt"), b"verified")
        .unwrap_or_else(|error| panic!("write: {error}"));
    let source = temp.join("source-dir");
    let destination = temp.join("destination-dir");
    let hooks = Arc::new(Hooks::default());
    *hooks
        .cross_volume
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((source, destination));
    hooks.fail_source_removal.store(true, Ordering::Release);
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let outcome = lifecycle
        .move_path(Path::new("source-dir"), Path::new("destination-dir"))
        .unwrap_or_else(|error| panic!("move: {error}"));
    match outcome {
        MoveOutcome::PartialSourceRetained(retention) => {
            assert!(retention.is_rollback_completed(), "{}", retention.message());
            assert!(retention.message().contains(".kode-source-"));
        }
        other => panic!("unexpected move outcome: {other:?}"),
    }
    assert_eq!(
        std::fs::read(temp.join("source-dir/inside.txt"))
            .unwrap_or_else(|error| panic!("source read: {error}")),
        b"verified"
    );
    assert_eq!(
        std::fs::read(temp.join("destination-dir/inside.txt"))
            .unwrap_or_else(|error| panic!("destination read: {error}")),
        b"verified"
    );
}

/// Verifies same-volume directory moves and cross-volume success after identity publication.
#[test]
fn directory_and_cross_volume_moves_complete_with_verified_identities() {
    let temp = TestDir::new("move-success");
    std::fs::create_dir(temp.join("source-dir")).unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::write(temp.join("source-dir/inside.txt"), b"dir")
        .unwrap_or_else(|error| panic!("write: {error}"));
    let lifecycle = FileOpLifecycle::new(temp.path());
    let directory = lifecycle
        .move_path(Path::new("source-dir"), Path::new("moved-dir"))
        .unwrap_or_else(|error| panic!("directory move: {error}"));
    assert!(matches!(
        directory,
        MoveOutcome::Completed(ref completion) if !completion.is_cross_volume()
    ));
    assert!(temp.join("moved-dir/inside.txt").is_file());

    let source = temp.join("source.rs");
    let destination = temp.join("destination.rs");
    std::fs::write(&source, b"verified").unwrap_or_else(|error| panic!("write: {error}"));
    let hooks = Arc::new(Hooks::default());
    *hooks
        .cross_volume
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((source, destination));
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let moved = lifecycle
        .move_path(Path::new("source.rs"), Path::new("destination.rs"))
        .unwrap_or_else(|error| panic!("cross-volume move: {error}"));
    match moved {
        MoveOutcome::Completed(ref completion) if completion.is_cross_volume() => {}
        other => panic!("unexpected cross-volume outcome: {other:?}"),
    }
    assert!(!temp.join("source.rs").exists());
    assert_eq!(
        std::fs::read(temp.join("destination.rs")).unwrap_or_else(|error| panic!("read: {error}")),
        b"verified"
    );
}

/// Builds explicit permanent-delete confirmation for concise tests.
fn confirmed() -> DeleteMode {
    DeleteMode::Permanent(PermanentDeleteConfirmation::new(true))
}

/// Creates a directory symlink with the host's safe standard-library API.
#[cfg(unix)]
fn create_directory_link(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Creates a Windows directory symlink without recursively touching its target.
#[cfg(windows)]
fn create_directory_link(target: &Path, link: &Path) -> std::io::Result<()> {
    let output = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .current_dir(link.parent().unwrap_or_else(|| Path::new(".")))
        .output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "junction creation failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )))
    }
}
