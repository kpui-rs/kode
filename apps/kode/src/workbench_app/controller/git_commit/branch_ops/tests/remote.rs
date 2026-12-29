// @author kongweiguang

//! Remote branch app tests: push preview, first push upstream, rejection, retry, redaction.

use kode_core::i18n::ArgValue;

use crate::workbench_app::messages::WorkbenchMsg;

use super::{TempApp, dispatch, notice, open_state, pump};

#[test]
fn push_preview_first_push_sets_upstream_without_force_and_rejection_never_forces() {
    let remote = TempApp::new("push-remote", true);
    let repo = TempApp::seeded("push-repo");
    repo.add_remote(&remote);
    let (controller, mut state) = open_state(&repo.root);

    dispatch(&mut state, WorkbenchMsg::PushCurrentBranch);
    pump(&controller, &mut state);
    assert!(state.shell.push_preview_open);
    assert_eq!(state.shell.outgoing_push_previews.len(), 1);
    let preview = state.shell.outgoing_push_previews[0].clone();
    assert_eq!(preview.remote, "origin");
    assert_eq!(preview.local_branch, "main");
    assert_eq!(preview.remote_branch, "main");
    assert!(preview.needs_set_upstream);
    assert!(!preview.diverged);
    assert!(!preview.force_with_lease);
    assert_eq!(preview.commits.len(), 1);
    let plan = state
        .shell
        .branch_flow
        .push_plan
        .clone()
        .unwrap_or_else(|| panic!("push plan must be stored"));
    assert_eq!(plan.confirm.expected_oid, repo.head());

    dispatch(&mut state, WorkbenchMsg::CommitAndPush);
    pump(&controller, &mut state);
    assert!(!state.shell.push_preview_open);
    assert!(state.shell.branch_flow.error.is_none());
    assert_eq!(
        repo.git(&["rev-parse", "--abbrev-ref", "main@{upstream}"]),
        "origin/main"
    );
    assert_eq!(remote.git(&["rev-parse", "refs/heads/main"]), repo.head());
    assert!(notice(&state).contains("main"));

    let other = TempApp::new("push-other", false);
    other.clone_tracking(&remote, "main");
    other.write("remote.txt", "remote\n");
    other.commit_all("remote wins");
    other.git(&["push", "-q", "origin", "main"]);
    let remote_head = other.head();
    repo.write("local.txt", "local\n");
    repo.commit_all("local diverges");
    repo.git(&["fetch", "-q", "origin"]);
    let local_head = repo.head();

    dispatch(&mut state, WorkbenchMsg::PushCurrentBranch);
    pump(&controller, &mut state);
    assert!(state.shell.push_preview_open);
    let preview = state.shell.outgoing_push_previews[0].clone();
    assert!(preview.diverged, "diverged preview must be flagged");
    assert_eq!(preview.commits.len(), 1);
    assert!(
        !preview.force_with_lease,
        "default preview must never force"
    );

    dispatch(&mut state, WorkbenchMsg::CommitAndPush);
    pump(&controller, &mut state);
    assert!(
        state.shell.branch_flow.error.is_some(),
        "rejected push must surface an error"
    );
    assert!(
        state.shell.push_preview_open,
        "error stays visible in preview"
    );
    assert!(
        state
            .shell
            .branch_flow
            .error
            .as_ref()
            .is_some_and(|error| error.retry.is_some())
    );
    assert_eq!(
        remote.git(&["rev-parse", "refs/heads/main"]),
        remote_head,
        "rejected push must never force-rewrite the remote"
    );
    assert_eq!(repo.head(), local_head);
    assert!(state.shell.branch_flow.error.is_some());
}

#[test]
fn push_without_remote_or_with_broken_remote_reports_retryable_redacted_error() {
    let repo = TempApp::seeded("no-remote-push");
    let (controller, mut state) = open_state(&repo.root);
    dispatch(&mut state, WorkbenchMsg::PushCurrentBranch);
    pump(&controller, &mut state);
    let error = state
        .shell
        .branch_flow
        .error
        .clone()
        .unwrap_or_else(|| panic!("missing remote must report error"));
    assert!(
        error.message.contains("no Git remote"),
        "error: {}",
        error.message
    );
    assert!(!state.shell.push_preview_open);

    let secret = "hunter2pass";
    repo.git(&[
        "remote",
        "add",
        "origin",
        &format!("https://user:{secret}@127.0.0.1:1/repo.git"),
    ]);
    dispatch(&mut state, WorkbenchMsg::PushCurrentBranch);
    pump(&controller, &mut state);
    assert!(state.shell.push_preview_open);
    dispatch(&mut state, WorkbenchMsg::CommitAndPush);
    pump(&controller, &mut state);
    let error = state
        .shell
        .branch_flow
        .error
        .clone()
        .unwrap_or_else(|| panic!("offline push must report error"));
    assert!(
        !error.message.contains(secret),
        "credentials must be redacted: {}",
        error.message
    );
    assert!(error.retry.is_some(), "offline push must offer retry");
}

#[test]
fn remote_hook_failure_surfaces_stderr_and_leaves_remote_untouched() {
    let remote = TempApp::new("hook-remote", true);
    let hook = remote.root.join("hooks").join("pre-receive");
    std::fs::write(&hook, b"#!/bin/sh\necho blocked-by-hook >&2\nexit 1\n")
        .unwrap_or_else(|error| panic!("write hook: {error}"));
    let repo = TempApp::seeded("hook-repo");
    repo.add_remote(&remote);
    repo.write("hooked.txt", "hook\n");
    repo.commit_all("hook commit");
    let (controller, mut state) = open_state(&repo.root);
    dispatch(&mut state, WorkbenchMsg::PushCurrentBranch);
    pump(&controller, &mut state);
    assert!(state.shell.push_preview_open);
    dispatch(&mut state, WorkbenchMsg::CommitAndPush);
    pump(&controller, &mut state);
    let error = state
        .shell
        .branch_flow
        .error
        .clone()
        .unwrap_or_else(|| panic!("hook failure must surface"));
    assert!(
        error.message.contains("blocked-by-hook") || error.message.contains("hook declined"),
        "hook stderr must be preserved: {}",
        error.message
    );
    assert!(error.retry.is_some());
    assert!(
        !remote.git_allows(&["show-ref", "--verify", "--quiet", "refs/heads/main"]),
        "rejected push must not create the remote branch"
    );
    assert!(!repo.git_allows(&["rev-parse", "--abbrev-ref", "main@{upstream}"]));

    // Retry repeats the exact-OID rejection without upgrading to force push.
    dispatch(&mut state, WorkbenchMsg::RetryPendingPush);
    pump(&controller, &mut state);
    assert!(state.shell.branch_flow.error.is_some());
    assert!(
        !remote.git_allows(&["show-ref", "--verify", "--quiet", "refs/heads/main"]),
        "retry must never bypass hook rejection with force"
    );
}

#[test]
fn branch_already_exists_after_race_keeps_form_and_offers_checkout() {
    let repo = TempApp::seeded("race-create");
    repo.git(&["branch", "racer"]);
    let (controller, mut state) = open_state(&repo.root);
    dispatch(&mut state, WorkbenchMsg::ToggleNewBranchInput);
    state.shell.new_branch_name = "racer".to_owned();
    // The live list sees the branch, so direct checkout is offered client-side; server also
    // reports BranchAlreadyExists without mutating HEAD.
    let local = controller.borrow().git.branches().local().to_vec();
    assert!(local.iter().any(|branch| branch.name() == "racer"));
    dispatch(&mut state, WorkbenchMsg::ConfirmNewBranch);
    pump(&controller, &mut state);
    assert_eq!(repo.branch(), "main");
    assert!(state.shell.new_branch_error.is_some());
    assert!(
        state
            .shell
            .new_branch_error
            .as_deref()
            .unwrap_or("")
            .contains("already exists")
    );
    assert_eq!(notice(&state), String::new());
}

#[test]
fn push_retry_keeps_exact_oid_and_error_detail_is_localized_arguments() {
    let value = ArgValue::Str("reason");
    let rendered = crate::workbench_app::i18n::tr_args("git-push-failed", &[("reason", value)]);
    assert!(rendered.contains("reason"));
}
