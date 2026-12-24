// @author kongweiguang

//! Nested-create validation, cleanup, F2 selection, and case-only rename tests.

use std::path::Path;
use std::sync::Arc;

use crate::workspace::{
    CreateKind, FileOpError, FileOpLifecycle, PathValidationReason, rename_stem_selection,
    validate_relative_path,
};

use super::common::{CreateFailure, Hooks, TestDir, child_names};

/// Verifies nested creation and cleanup of only operation-owned empty parents.
#[test]
fn nested_create_and_partial_failure_cleanup() {
    let temp = TestDir::new("create");
    let lifecycle = FileOpLifecycle::new(temp.path());
    let created = lifecycle
        .create(Path::new("a/b/c.rs"), CreateKind::File)
        .unwrap_or_else(|error| panic!("nested create failed: {error}"));
    assert!(created.is_file());

    let existing = temp.join("existing");
    std::fs::create_dir(&existing).unwrap_or_else(|error| panic!("mkdir failed: {error}"));
    let hooks = Arc::new(Hooks::default());
    let target = temp.join("existing/new/deeper/c.rs");
    *hooks
        .create_failure
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(CreateFailure {
        target,
        scribble: Some(temp.join("existing/new/keep.txt")),
    });
    let failing = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let result = failing.create(Path::new("existing/new/deeper/c.rs"), CreateKind::File);
    assert!(result.is_err());
    assert!(!temp.join("existing/new/deeper").exists());
    assert!(temp.join("existing/new/keep.txt").is_file());
    assert!(existing.is_dir());
}

/// Removes every new empty parent after failure while retaining a pre-existing parent.
#[test]
fn partial_failure_removes_all_new_empty_parents() {
    let temp = TestDir::new("create-empty-cleanup");
    let existing = temp.join("existing");
    std::fs::create_dir(&existing).unwrap_or_else(|error| panic!("mkdir: {error}"));
    let hooks = Arc::new(Hooks::default());
    *hooks
        .create_failure
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(CreateFailure {
        target: temp.join("existing/new/deeper/c.rs"),
        scribble: None,
    });
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let result = lifecycle.create(Path::new("existing/new/deeper/c.rs"), CreateKind::File);
    assert!(!matches!(result, Err(FileOpError::RecoveryRequired(_))));
    assert!(!temp.join("existing/new").exists());
    assert!(existing.is_dir());
}

/// Rejects every portable-dangerous path form before creating a leaf.
#[test]
fn rejects_traversal_prefixes_devices_streams_and_trailing_characters() {
    let cases = [
        ("../outside", PathValidationReason::ParentTraversal),
        ("a/../../outside", PathValidationReason::ParentTraversal),
        ("\\\\server\\share\\file", PathValidationReason::Unc),
        ("C:foo", PathValidationReason::DriveRelative),
        ("CON.txt", PathValidationReason::ReservedDeviceName),
        ("COM1.log", PathValidationReason::ReservedDeviceName),
        ("COM¹", PathValidationReason::ReservedDeviceName),
        ("COM²", PathValidationReason::ReservedDeviceName),
        ("COM³", PathValidationReason::ReservedDeviceName),
        ("LPT1", PathValidationReason::ReservedDeviceName),
        ("LPT¹", PathValidationReason::ReservedDeviceName),
        ("LPT²", PathValidationReason::ReservedDeviceName),
        ("LPT³", PathValidationReason::ReservedDeviceName),
        ("PRN", PathValidationReason::ReservedDeviceName),
        ("AUX", PathValidationReason::ReservedDeviceName),
        ("NUL", PathValidationReason::ReservedDeviceName),
        ("file:stream", PathValidationReason::AlternateDataStream),
        ("trail.", PathValidationReason::TrailingDotOrSpace),
        ("trail ", PathValidationReason::TrailingDotOrSpace),
        ("/absolute", PathValidationReason::Absolute),
    ];
    for (input, reason) in cases {
        let error = validate_relative_path(Path::new(input))
            .err()
            .unwrap_or_else(|| panic!("path was accepted: {input}"));
        assert_eq!(error.reason(), reason, "input: {input}");
    }
}

/// Covers all five first-F2 stems and second-F2 whole-name selection.
#[test]
fn stem_selection_covers_first_and_second_f2() {
    let cases = [
        ("main.rs", "main"),
        ("archive.tar.gz", "archive.tar"),
        (".gitignore", "gitignore"),
        (".env.local", ".env"),
        ("README", "README"),
    ];
    for (name, stem) in cases {
        let (start, end) = rename_stem_selection(name, false);
        assert_eq!(&name[start..end], stem);
        assert_eq!(rename_stem_selection(name, true), (0, name.len()));
    }
}

/// Forces native case-only rename to fail and verifies two-step staging succeeds.
#[test]
fn case_only_rename_uses_two_step_success() {
    let temp = TestDir::new("case-success");
    let old = temp.join("foo.rs");
    let new = temp.join("Foo.rs");
    std::fs::write(&old, b"fn main() {}").unwrap_or_else(|error| panic!("write failed: {error}"));
    let hooks = Arc::new(Hooks::default());
    *hooks
        .fail_first_rename
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((old, new));
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let outcome = lifecycle
        .rename(Path::new("foo.rs"), Path::new("Foo.rs"))
        .unwrap_or_else(|error| panic!("staged rename failed: {error}"));
    assert!(outcome.git_status_invalidated());
    assert_eq!(child_names(temp.path()), vec!["Foo.rs"]);
    assert_eq!(
        std::fs::read(outcome.new_path()).unwrap_or_else(|error| panic!("read failed: {error}")),
        b"fn main() {}"
    );
}

/// Forces step two to conflict and verifies step one rolls back to the original name.
#[test]
fn case_only_rename_rolls_back_when_step_two_conflicts() {
    let temp = TestDir::new("case-rollback");
    let old = temp.join("foo.rs");
    let new = temp.join("Foo.rs");
    std::fs::write(&old, b"original").unwrap_or_else(|error| panic!("write failed: {error}"));
    let hooks = Arc::new(Hooks::default());
    *hooks
        .fail_rename_to
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(new);
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let result = lifecycle.rename(Path::new("foo.rs"), Path::new("Foo.rs"));
    assert!(matches!(result, Err(FileOpError::RenameRolledBack { .. })));
    assert_eq!(child_names(temp.path()), vec!["foo.rs"]);
    assert_eq!(
        std::fs::read(old).unwrap_or_else(|error| panic!("read failed: {error}")),
        b"original"
    );
}

/// Never overwrites an original recreated by another process during rollback.
#[test]
fn case_only_rollback_preserves_recreated_original_and_staging() {
    let temp = TestDir::new("case-recreated");
    let old = temp.join("foo.rs");
    let new = temp.join("Foo.rs");
    std::fs::write(&old, b"original").unwrap_or_else(|error| panic!("write failed: {error}"));
    let hooks = Arc::new(Hooks::default());
    *hooks
        .fail_first_rename
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((old.clone(), new.clone()));
    *hooks
        .fail_rename_to
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(new.clone());
    *hooks
        .recreate_on_failure
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((new, old.clone()));
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let result = lifecycle.rename(Path::new("foo.rs"), Path::new("Foo.rs"));
    match result {
        Err(FileOpError::RecoveryRequired(state)) => {
            assert!(state.paths().contains(&old));
            assert!(state.paths().iter().any(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with(".kode-case-"))
            }));
            assert!(state.message().contains("rollback aborted"));
        }
        other => panic!("unexpected rename result: {other:?}"),
    }
    assert_eq!(
        std::fs::read(&old).unwrap_or_else(|error| panic!("read failed: {error}")),
        b"recreated"
    );
    let staged = child_names(temp.path())
        .into_iter()
        .filter(|name| name.to_string_lossy().starts_with(".kode-case-"))
        .collect::<Vec<_>>();
    assert_eq!(staged.len(), 1);
    assert_eq!(
        std::fs::read(temp.join(&staged[0]))
            .unwrap_or_else(|error| panic!("staged read failed: {error}")),
        b"original"
    );
}

/// Recreates the original inside the rollback hook without failing the hook itself.
#[test]
fn case_only_rollback_hook_recreation_preserves_original_and_staging() {
    let temp = TestDir::new("case-rollback-hook-recreated");
    let old = temp.join("foo.rs");
    let new = temp.join("Foo.rs");
    std::fs::write(&old, b"original").unwrap_or_else(|error| panic!("write failed: {error}"));
    let hooks = Arc::new(Hooks::default());
    *hooks
        .fail_first_rename
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((old.clone(), new.clone()));
    *hooks
        .fail_rename_to
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(new);
    *hooks
        .recreate_on_rollback
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((old.clone(), b"recreated".to_vec()));
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let result = lifecycle.rename(Path::new("foo.rs"), Path::new("Foo.rs"));
    assert!(matches!(result, Err(FileOpError::RecoveryRequired(_))));
    assert_eq!(
        std::fs::read(&old).unwrap_or_else(|error| panic!("original read failed: {error}")),
        b"recreated"
    );
    let staged = child_names(temp.path())
        .into_iter()
        .filter(|name| name.to_string_lossy().starts_with(".kode-case-"))
        .collect::<Vec<_>>();
    assert_eq!(staged.len(), 1);
    assert_eq!(
        std::fs::read(temp.join(&staged[0]))
            .unwrap_or_else(|error| panic!("staged read failed: {error}")),
        b"original"
    );
}

/// Detects an empty directory substituted inside the rollback interception boundary.
#[test]
fn case_only_directory_rollback_hook_recreation_preserves_staging() {
    let temp = TestDir::new("case-directory-rollback-hook-recreated");
    let old = temp.join("foo");
    let new = temp.join("Foo");
    std::fs::create_dir(&old).unwrap_or_else(|error| panic!("mkdir failed: {error}"));
    std::fs::write(old.join("original.txt"), b"original")
        .unwrap_or_else(|error| panic!("write failed: {error}"));
    let hooks = Arc::new(Hooks::default());
    *hooks
        .fail_first_rename
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((old.clone(), new.clone()));
    *hooks
        .fail_rename_to
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(new);
    *hooks
        .recreate_empty_dir_on_rollback
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(old.clone());
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let result = lifecycle.rename(Path::new("foo"), Path::new("Foo"));
    assert!(matches!(result, Err(FileOpError::RecoveryRequired(_))));
    assert_eq!(child_names(&old), Vec::<std::ffi::OsString>::new());
    let staged = child_names(temp.path())
        .into_iter()
        .filter(|name| name.to_string_lossy().starts_with(".kode-case-"))
        .collect::<Vec<_>>();
    assert_eq!(staged.len(), 1);
    assert_eq!(
        std::fs::read(temp.join(&staged[0]).join("original.txt"))
            .unwrap_or_else(|error| panic!("staged read failed: {error}")),
        b"original"
    );
}

/// Reports explicit recovery artifacts when both step two and rollback fail.
#[test]
fn case_only_rename_reports_failed_rollback() {
    let temp = TestDir::new("case-recovery");
    let old = temp.join("foo.rs");
    let new = temp.join("Foo.rs");
    std::fs::write(&old, b"original").unwrap_or_else(|error| panic!("write failed: {error}"));
    let hooks = Arc::new(Hooks::default());
    *hooks
        .fail_rename_to
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(new);
    *hooks
        .fail_rollback_to
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(old);
    let lifecycle = FileOpLifecycle::new(temp.path()).with_interceptor(hooks);
    let result = lifecycle.rename(Path::new("foo.rs"), Path::new("Foo.rs"));
    match result {
        Err(FileOpError::RecoveryRequired(state)) => assert_eq!(state.paths().len(), 3),
        other => panic!("unexpected rename result: {other:?}"),
    }
    assert!(
        child_names(temp.path())
            .iter()
            .any(|name| name.to_string_lossy().starts_with(".kode-case-"))
    );
}
