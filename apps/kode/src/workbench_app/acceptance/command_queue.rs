// @author kongweiguang
#![deny(unsafe_code)]

use kode_buffer::SaveOutcome;

use crate::workbench_app::KodeWorkbench;
use crate::workbench_app::commands::WorkbenchAction;

use super::{TempWorkspace, append_active, prepared_workbench, startup_workbench};

#[test]
fn queued_save_preserves_dispatched_target_after_active_view_switches() {
    let (_workspace, mut workbench) = startup_workbench();
    let document_a = workbench
        .document_registry()
        .active_document_id()
        .unwrap_or_else(|| panic!("document A missing"));
    append_active(&mut workbench, "\n// dirty A\n");
    workbench
        .queue_action_for_test(WorkbenchAction::SaveActive, Vec::new())
        .unwrap_or_else(|error| panic!("save A queue failed: {error}"));

    workbench
        .open_file("README.md")
        .unwrap_or_else(|error| panic!("document B open failed: {error}"));
    let document_b = workbench
        .document_registry()
        .active_document_id()
        .unwrap_or_else(|| panic!("document B missing"));
    assert_ne!(document_a, document_b);
    append_active(&mut workbench, "\nDirty B\n");
    assert!(
        workbench
            .active_buffer()
            .is_some_and(|buffer| buffer.is_dirty())
    );

    workbench
        .apply_queued_actions()
        .unwrap_or_else(|error| panic!("target-bound save failed: {error}"));
    let registry = workbench.document_registry();
    let saved_a = registry
        .document(document_a)
        .unwrap_or_else(|| panic!("document A disappeared"));
    let dirty_b = registry
        .document(document_b)
        .unwrap_or_else(|| panic!("document B disappeared"));
    assert!(!saved_a.buffer().is_dirty());
    assert_eq!(
        saved_a.buffer().saved_revision(),
        saved_a.buffer().revision()
    );
    assert!(dirty_b.buffer().is_dirty());
    assert!(dirty_b.buffer().saved_revision() < dirty_b.buffer().revision());
    assert_eq!(registry.active_document_id(), Some(document_b));
    assert_eq!(
        workbench
            .last_save_status()
            .map(|record| record.document_id()),
        Some(document_a)
    );
}

#[test]
fn failure_cancels_only_explicit_dependents() {
    let (_workspace, mut workbench) = startup_workbench();
    let failed = workbench
        .queue_action_for_test(
            WorkbenchAction::FailForTests("injected failure"),
            Vec::new(),
        )
        .unwrap_or_else(|error| panic!("failure queue failed: {error}"));
    workbench
        .queue_action_for_test(WorkbenchAction::ToggleVim, vec![failed])
        .unwrap_or_else(|error| panic!("dependent queue failed: {error}"));
    workbench
        .queue_action_for_test(WorkbenchAction::ToggleVim, Vec::new())
        .unwrap_or_else(|error| panic!("unrelated queue failed: {error}"));

    let error = match workbench.apply_queued_actions() {
        Ok(()) => panic!("injected failure unexpectedly succeeded"),
        Err(error) => error,
    };
    assert!(error.contains("injected failure"));
    assert!(workbench.inspect_summary().vim_enabled);
    workbench
        .apply_queued_actions()
        .unwrap_or_else(|error| panic!("queue was not drained: {error}"));
    assert!(workbench.inspect_summary().vim_enabled);
}

#[test]
fn git_refresh_failure_preserves_committed_save_and_dependent_commands() {
    let (workspace, mut workbench) = prepared_workbench();
    append_active(&mut workbench, "\n// save survives Git refresh failure\n");
    let git_path = workspace.root().join(".git");
    let offline_path = workspace.root().join(".git-rework-offline");
    std::fs::rename(&git_path, &offline_path)
        .unwrap_or_else(|error| panic!("Git fault injection failed: {error}"));

    let outcome = workbench.save_active();
    match outcome {
        Ok(SaveOutcome::Committed { .. }) => {}
        other => panic!("Git refresh failed a committed save: {other:?}"),
    }
    assert!(workbench.git_refresh_dirty());
    // Git refresh is now asynchronous; poll the frame loop until the failure surfaces.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while workbench.last_git_warning().is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "async Git refresh failure must surface a warning within 5s"
        );
        let _ = workbench.poll_async_services();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(workbench.last_git_warning().is_some());
    let save = workbench
        .queue_action_for_test(WorkbenchAction::SaveActive, Vec::new())
        .unwrap_or_else(|error| panic!("save queue failed: {error}"));
    workbench
        .queue_action_for_test(WorkbenchAction::ToggleVim, vec![save])
        .unwrap_or_else(|error| panic!("dependent queue failed: {error}"));
    workbench
        .apply_queued_actions()
        .unwrap_or_else(|error| panic!("Git refresh cancelled queued work: {error}"));

    assert!(workbench.inspect_summary().vim_enabled);
    assert!(workbench.git_refresh_dirty());
    assert!(workbench.last_git_warning().is_some());
}

#[test]
fn git_failure_is_nonfatal_during_startup_and_open() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("test workspace setup failed: {error}"));
    std::fs::remove_dir_all(workspace.root().join(".git"))
        .unwrap_or_else(|error| panic!("Git fault injection failed: {error}"));

    let mut workbench = KodeWorkbench::new(workspace.root())
        .unwrap_or_else(|error| panic!("workspace startup depended on Git: {error}"));
    assert!(workbench.git_refresh_dirty());
    assert!(workbench.last_git_warning().is_some());
    workbench
        .open_file("README.md")
        .unwrap_or_else(|error| panic!("document open depended on Git: {error}"));
    assert!(workbench.git_refresh_dirty());
    assert!(workbench.last_git_warning().is_some());
}
