// @author kongweiguang

//! Regressions for tree protection and per-entry cross-volume recovery.

use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;

use kpui::TrashOutcome;

use crate::workspace::{
    DeleteMode, FileOpError, FileOpLifecycle, MoveOutcome, PermanentDeleteConfirmation,
};

use super::common::{Hooks, TestDir, child_names};

/// Rejects an entire permanent batch before deleting a safe earlier target.
#[test]
fn permanent_delete_rejects_recovery_and_nested_git_descendants() {
    let temp = TestDir::new("rework-protected-permanent");
    let recovery = temp.join("data/recovery");
    std::fs::create_dir_all(&recovery).unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::create_dir_all(temp.join("other/nested/.git"))
        .unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::create_dir_all(temp.join("file-parent"))
        .unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::write(recovery.join("journal"), b"wal")
        .unwrap_or_else(|error| panic!("write: {error}"));
    std::fs::write(temp.join("data/keep"), b"keep")
        .unwrap_or_else(|error| panic!("write: {error}"));
    std::fs::write(temp.join("a-safe"), b"safe").unwrap_or_else(|error| panic!("write: {error}"));
    std::fs::write(temp.join("other/nested/.git/config"), b"git")
        .unwrap_or_else(|error| panic!("write: {error}"));
    std::fs::write(temp.join("file-parent/.git"), b"gitdir: elsewhere")
        .unwrap_or_else(|error| panic!("write: {error}"));
    let lifecycle = FileOpLifecycle::new(temp.path()).with_recovery_dir(&recovery);
    let batch = vec![
        lifecycle
            .delete_target(Path::new("a-safe"))
            .unwrap_or_else(|error| panic!("target: {error}")),
        lifecycle
            .delete_target(Path::new("data"))
            .unwrap_or_else(|error| panic!("target: {error}")),
    ];
    assert!(matches!(
        lifecycle.delete(&batch, confirmed()),
        Err(FileOpError::ProtectedPath(_))
    ));
    assert!(temp.join("a-safe").is_file());
    assert!(recovery.join("journal").is_file());
    assert!(temp.join("data/keep").is_file());

    for parent in ["other", "file-parent"] {
        let target = lifecycle
            .delete_target(Path::new(parent))
            .unwrap_or_else(|error| panic!("target: {error}"));
        assert!(matches!(
            lifecycle.delete(&[target], confirmed()),
            Err(FileOpError::ProtectedPath(_))
        ));
        assert!(temp.join(parent).is_dir());
    }
    assert!(temp.join("other/nested/.git/config").is_file());
    assert!(temp.join("file-parent/.git").is_file());
}

/// Applies the same descendant protection before native Trash submission.
#[test]
fn trash_delete_rejects_parent_of_active_recovery() {
    let temp = TestDir::new("rework-protected-trash");
    let recovery = temp.join("data/recovery");
    std::fs::create_dir_all(&recovery).unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::write(recovery.join("journal"), b"wal")
        .unwrap_or_else(|error| panic!("write: {error}"));
    let hooks = Arc::new(Hooks::default());
    *hooks
        .trash_outcome
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(TrashOutcome::Trashed);
    let lifecycle = FileOpLifecycle::new(temp.path())
        .with_recovery_dir(&recovery)
        .with_interceptor(hooks);
    let target = lifecycle
        .delete_target(Path::new("data"))
        .unwrap_or_else(|error| panic!("target: {error}"));
    assert!(matches!(
        lifecycle.delete(&[target], DeleteMode::Trash),
        Err(FileOpError::ProtectedPath(_))
    ));
    assert!(recovery.join("journal").is_file());
}

/// Retains a nested source leaf modified after staging but before its removal.
#[test]
fn cross_volume_move_retains_newer_nested_source_content() {
    let temp = TestDir::new("rework-source-change");
    std::fs::create_dir_all(temp.join("source/sub"))
        .unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::write(temp.join("source/sub/file.txt"), b"old")
        .unwrap_or_else(|error| panic!("write: {error}"));
    let source = temp.join("source");
    let destination = temp.join("destination");
    let hooks = Arc::new(Hooks::default());
    *hooks
        .cross_volume
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((source.clone(), destination));
    *hooks
        .modify_on_remove
        .lock()
        .unwrap_or_else(|error| error.into_inner()) =
        Some((OsString::from("file.txt"), b"new".to_vec()));
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let outcome = lifecycle
        .move_path(Path::new("source"), Path::new("destination"))
        .unwrap_or_else(|error| panic!("move: {error}"));
    match outcome {
        MoveOutcome::PartialSourceRetained(retention) => {
            assert!(!retention.is_rollback_completed());
            assert_eq!(retention.retained_source_path(), source);
            assert!(retention.message().contains("file.txt"));
            assert!(retention.message().contains("divergent"));
        }
        other => panic!("unexpected move outcome: {other:?}"),
    }
    assert_eq!(
        std::fs::read(temp.join("source/sub/file.txt"))
            .unwrap_or_else(|error| panic!("source read: {error}")),
        b"new"
    );
    assert_eq!(
        std::fs::read(temp.join("destination/sub/file.txt"))
            .unwrap_or_else(|error| panic!("destination read: {error}")),
        b"old"
    );
}

/// Prevents root-only partial-delete checks from falsely reporting rollback success.
#[test]
fn partial_nested_rollback_reports_digest_divergence() {
    let temp = TestDir::new("rework-rollback-diff");
    std::fs::create_dir_all(temp.join("source-dir/sub"))
        .unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::write(temp.join("source-dir/sub/a-delete.txt"), b"delete")
        .unwrap_or_else(|error| panic!("write: {error}"));
    std::fs::write(temp.join("source-dir/sub/z-keep.txt"), b"old")
        .unwrap_or_else(|error| panic!("write: {error}"));
    let source = temp.join("source-dir");
    let destination = temp.join("destination-dir");
    let hooks = Arc::new(Hooks::default());
    *hooks
        .cross_volume
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((source.clone(), destination));
    *hooks
        .modify_on_remove
        .lock()
        .unwrap_or_else(|error| error.into_inner()) =
        Some((OsString::from("z-keep.txt"), b"new".to_vec()));
    *hooks
        .fail_remove_named
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(OsString::from("z-keep.txt"));
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let outcome = lifecycle
        .move_path(Path::new("source-dir"), Path::new("destination-dir"))
        .unwrap_or_else(|error| panic!("move: {error}"));
    match outcome {
        MoveOutcome::PartialSourceRetained(retention) => {
            assert!(!retention.is_rollback_completed());
            assert_eq!(retention.retained_source_path(), source);
            assert!(retention.message().contains("a-delete.txt"));
            assert!(retention.message().contains("z-keep.txt"));
            assert!(retention.message().contains("missing"));
            assert!(retention.message().contains("divergent"));
        }
        other => panic!("unexpected move outcome: {other:?}"),
    }
    assert!(!temp.join("source-dir/sub/a-delete.txt").exists());
    assert_eq!(
        std::fs::read(temp.join("source-dir/sub/z-keep.txt"))
            .unwrap_or_else(|error| panic!("source read: {error}")),
        b"new"
    );
    assert_eq!(
        std::fs::read(temp.join("destination-dir/sub/z-keep.txt"))
            .unwrap_or_else(|error| panic!("destination read: {error}")),
        b"old"
    );
}

/// Reports a partial move when another process recreates the original source name.
#[test]
fn cross_volume_move_preserves_source_recreated_during_cleanup() {
    let temp = TestDir::new("rework-source-recreated");
    let source = temp.join("source.rs");
    let destination = temp.join("destination.rs");
    std::fs::write(&source, b"old").unwrap_or_else(|error| panic!("write: {error}"));
    let hooks = Arc::new(Hooks::default());
    *hooks
        .cross_volume
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((source.clone(), destination));
    *hooks
        .recreate_source_on_remove
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((source.clone(), b"new".to_vec()));
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let outcome = lifecycle
        .move_path(Path::new("source.rs"), Path::new("destination.rs"))
        .unwrap_or_else(|error| panic!("move: {error}"));
    match outcome {
        MoveOutcome::PartialSourceRetained(retention) => {
            assert!(!retention.is_rollback_completed());
            assert_eq!(retention.retained_source_path(), source);
            assert!(retention.message().contains("recreated"));
        }
        other => panic!("unexpected move outcome: {other:?}"),
    }
    assert_eq!(
        std::fs::read(&source).unwrap_or_else(|error| panic!("source read: {error}")),
        b"new"
    );
    assert_eq!(
        std::fs::read(temp.join("destination.rs"))
            .unwrap_or_else(|error| panic!("destination read: {error}")),
        b"old"
    );
}

/// Preserves both source generations when restoration loses a no-replace publication race.
#[test]
fn cross_volume_restore_hook_recreation_preserves_source_and_retention() {
    let temp = TestDir::new("rework-restore-hook-recreated");
    let source = temp.join("source.rs");
    let destination = temp.join("destination.rs");
    std::fs::write(&source, b"original").unwrap_or_else(|error| panic!("write: {error}"));
    let hooks = Arc::new(Hooks::default());
    *hooks
        .cross_volume
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((source.clone(), destination.clone()));
    *hooks
        .recreate_on_restore
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((source.clone(), b"recreated".to_vec()));
    hooks
        .fail_source_removal
        .store(true, std::sync::atomic::Ordering::Release);
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let outcome = lifecycle
        .move_path(Path::new("source.rs"), Path::new("destination.rs"))
        .unwrap_or_else(|error| panic!("move: {error}"));
    match outcome {
        MoveOutcome::PartialSourceRetained(retention) => {
            assert!(!retention.is_rollback_completed());
            assert!(
                retention
                    .retained_source_path()
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with(".kode-source-"))
            );
        }
        other => panic!("unexpected move outcome: {other:?}"),
    }
    assert_eq!(
        std::fs::read(&source).unwrap_or_else(|error| panic!("source read: {error}")),
        b"recreated"
    );
    assert_eq!(
        std::fs::read(&destination).unwrap_or_else(|error| panic!("destination read: {error}")),
        b"original"
    );
    let retained = child_names(temp.path())
        .into_iter()
        .filter(|name| name.to_string_lossy().starts_with(".kode-source-"))
        .collect::<Vec<_>>();
    assert_eq!(retained.len(), 1);
    assert_eq!(
        std::fs::read(temp.join(&retained[0]))
            .unwrap_or_else(|error| panic!("retention read: {error}")),
        b"original"
    );
}

/// Builds explicit permanent-delete confirmation for concise tests.
fn confirmed() -> DeleteMode {
    DeleteMode::Permanent(PermanentDeleteConfirmation::new(true))
}
