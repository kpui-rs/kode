// @author kongweiguang

//! Canonical recovery-path protection regressions for destructive operations.

use std::path::{Component, Path};
use std::sync::Arc;

use kpui::TrashOutcome;

use crate::workspace::{DeleteMode, FileOpError, FileOpLifecycle, PermanentDeleteConfirmation};

use super::common::{Hooks, TestDir};

/// Rejects an aliased recovery parent when the configured path did not exist yet.
fn assert_aliased_recovery_rejected(mode: DeleteMode, label: &str) {
    let temp = TestDir::new(label);
    std::fs::create_dir(temp.join("other")).unwrap_or_else(|error| panic!("mkdir: {error}"));
    let recovery = temp.join("other/../data/recovery");
    let hooks = Arc::new(Hooks::default());
    *hooks
        .trash_outcome
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(TrashOutcome::Trashed);
    let lifecycle = FileOpLifecycle::new(temp.path())
        .with_recovery_dir(&recovery)
        .with_interceptor(hooks.clone());
    assert!(lifecycle.recovery_dir().is_some_and(|path| {
        !path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    }));
    std::fs::create_dir_all(&recovery).unwrap_or_else(|error| panic!("recovery mkdir: {error}"));
    std::fs::write(recovery.join("journal"), b"wal")
        .unwrap_or_else(|error| panic!("journal write: {error}"));
    std::fs::write(temp.join("data/keep"), b"keep")
        .unwrap_or_else(|error| panic!("data write: {error}"));
    let target = lifecycle
        .delete_target(Path::new("data"))
        .unwrap_or_else(|error| panic!("target: {error}"));
    assert!(matches!(
        lifecycle.delete(&[target], mode),
        Err(FileOpError::ProtectedPath(_))
    ));
    assert_eq!(
        std::fs::read(temp.join("data/recovery/journal"))
            .unwrap_or_else(|error| panic!("journal read: {error}")),
        b"wal"
    );
    assert!(temp.join("data/keep").is_file());
    assert_eq!(hooks.removal_count(), 0);
}

/// Applies canonical recovery protection before native Trash submission.
#[test]
fn trash_rejects_dot_dot_recovery_alias() {
    assert_aliased_recovery_rejected(DeleteMode::Trash, "protection-alias-trash");
}

/// Applies canonical recovery protection before permanent recursive removal.
#[test]
fn permanent_rejects_dot_dot_recovery_alias() {
    let mode = DeleteMode::Permanent(PermanentDeleteConfirmation::new(true));
    assert_aliased_recovery_rejected(mode, "protection-alias-permanent");
}
