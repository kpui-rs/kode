// @author kongweiguang

//! Local branch app tests: checkout sync, dirty prompts, commit-first, create, update, errors.

use std::time::{Duration, Instant};

use kode_buffer::ByteOffset;

use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::{ActiveInput, PopupKind};

use super::{TempApp, dispatch, intern, notice, open_state, pump};
use crate::workbench_app::controller::git_commit::apply_pending_commit;

#[test]
fn checkout_clean_branch_is_background_and_syncs_pill_log_and_recent() {
    let repo = TempApp::seeded("clean-checkout");
    repo.git(&["branch", "feature/功能/x"]);
    let (controller, mut state) = open_state(&repo.root);
    assert_eq!(controller.borrow().git.branch(), "main");

    let id = intern(&state, "refs/heads/feature/功能/x");
    let started = Instant::now();
    dispatch(&mut state, WorkbenchMsg::CheckoutBranch(id));
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "checkout dispatch must not wait on Git, took {:?}",
        started.elapsed()
    );
    assert!(state.shell.branch_flow.active.is_some());
    pump(&controller, &mut state);

    assert_eq!(repo.branch(), "feature/功能/x");
    assert_eq!(controller.borrow().git.branch(), "feature/功能/x");
    let log = controller.borrow().git_log().git_log_projection();
    assert_eq!(log.head_branch.as_deref(), Some("feature/功能/x"));
    assert!(
        state
            .shell
            .w6
            .branch_prefs
            .recent
            .iter()
            .any(|entry| entry == "refs/heads/feature/功能/x")
    );
    assert!(state.shell.branch_flow.active.is_none());
    assert!(state.shell.open_popup.is_none());
    assert!(notice(&state).contains("feature/功能/x"));
}

#[test]
fn checkout_dirty_overwrite_prompts_cancel_and_stash_switch_roundtrip() {
    let repo = TempApp::seeded("dirty-checkout");
    repo.git(&["switch", "-q", "-c", "topic"]);
    repo.write("a.txt", "topic-a\n");
    repo.write("topic.txt", "topic-only\n");
    repo.commit_all("topic work");
    repo.git(&["switch", "-q", "main"]);
    let (controller, mut state) = open_state(&repo.root);
    let id = intern(&state, "refs/heads/topic");

    repo.write("a.txt", "dirty-a\n");
    dispatch(&mut state, WorkbenchMsg::CheckoutBranch(id));
    pump(&controller, &mut state);
    let prompt = state
        .shell
        .branch_flow
        .prompt
        .clone()
        .unwrap_or_else(|| panic!("dirty worktree must prompt"));
    assert!(prompt.would_overwrite.iter().any(|path| path == "a.txt"));
    assert!(!prompt.git_detail.is_empty());
    assert_eq!(repo.branch(), "main");
    assert_eq!(repo.read("a.txt"), "dirty-a\n");

    dispatch(&mut state, WorkbenchMsg::CancelNewBranch);
    assert!(state.shell.branch_flow.prompt.is_none());
    assert_eq!(repo.branch(), "main");
    assert_eq!(repo.read("a.txt"), "dirty-a\n");

    repo.git(&["checkout", "--", "a.txt"]);
    controller
        .borrow_mut()
        .open_file("a.txt")
        .unwrap_or_else(|error| panic!("open a.txt: {error}"));
    controller
        .borrow_mut()
        .edit_active(ByteOffset(0), ByteOffset(0), "buffer-edit\n")
        .unwrap_or_else(|error| panic!("edit buffer: {error}"));
    assert!(controller.borrow().is_open_file_dirty("a.txt"));

    dispatch(&mut state, WorkbenchMsg::CheckoutBranch(id));
    pump(&controller, &mut state);
    let prompt = state
        .shell
        .branch_flow
        .prompt
        .clone()
        .unwrap_or_else(|| panic!("dirty open buffer must prompt"));
    assert!(prompt.dirty_buffers.iter().any(|path| path == "a.txt"));
    assert!(prompt.would_overwrite.is_empty());
    assert!(prompt.can_stash);

    dispatch(&mut state, WorkbenchMsg::PromptStageDiskOnly);
    pump(&controller, &mut state);
    assert_eq!(repo.branch(), "topic");
    assert_eq!(repo.read("a.txt"), "topic-a\n");
    let stash = repo.git(&["stash", "list", "--format=%gs"]);
    assert!(
        stash.contains("topic") || !stash.is_empty(),
        "stash entry must be retained: {stash}"
    );
    let text = controller
        .borrow()
        .active_buffer()
        .and_then(|buffer| buffer.read_text().ok())
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert_eq!(
        text, "topic-a\n",
        "dirty buffer must follow E4 reload rules"
    );
    assert!(state.shell.branch_flow.prompt.is_none());
    assert!(state.shell.branch_flow.error.is_none());
}

#[test]
fn checkout_commit_first_choice_chains_after_background_commit() {
    let repo = TempApp::seeded("commit-first");
    repo.git(&["switch", "-q", "-c", "topic"]);
    repo.write("a.txt", "topic-a\n");
    repo.commit_all("topic work");
    repo.git(&["switch", "-q", "main"]);
    repo.write("a.txt", "dirty-a\n");
    let (controller, mut state) = open_state(&repo.root);
    let id = intern(&state, "refs/heads/topic");

    dispatch(&mut state, WorkbenchMsg::CheckoutBranch(id));
    pump(&controller, &mut state);
    assert!(state.shell.branch_flow.prompt.is_some());

    dispatch(&mut state, WorkbenchMsg::CommitSelected);
    assert!(state.shell.branch_flow.prompt.is_none());
    assert_eq!(
        state.shell.branch_flow.pending_after_commit.as_deref(),
        Some("refs/heads/topic")
    );
    assert_eq!(state.shell.active_input, ActiveInput::Commit);
    assert!(state.shell.open_popup.is_none());

    controller
        .borrow_mut()
        .stage_file_disk("a.txt")
        .unwrap_or_else(|error| panic!("stage a.txt: {error}"));
    state.shell.commit_message = "dirty commit".to_owned();
    dispatch(&mut state, WorkbenchMsg::CommitSelected);
    pump(&controller, &mut state);

    assert_eq!(repo.branch(), "topic");
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s", "main"]),
        "dirty commit"
    );
    assert!(state.shell.branch_flow.pending_after_commit.is_none());
    assert!(state.shell.branch_flow.active.is_none());
}

#[test]
fn update_fast_forwards_diverges_with_counts_and_never_auto_merges() {
    let remote = TempApp::new("update-remote", true);
    let repo = TempApp::seeded("update-repo");
    repo.add_remote(&remote);
    repo.git(&["push", "-q", "-u", "origin", "main"]);
    let other = TempApp::new("update-other", false);
    other.clone_tracking(&remote, "main");
    other.write("remote.txt", "remote\n");
    other.commit_all("remote commit");
    other.git(&["push", "-q", "origin", "main"]);
    let (controller, mut state) = open_state(&repo.root);

    dispatch(&mut state, WorkbenchMsg::UpdateProject);
    pump(&controller, &mut state);
    assert_eq!(repo.head(), other.head());
    assert_eq!(repo.read("remote.txt"), "remote\n");
    assert!(state.shell.update_prompt.is_none());
    assert_eq!(controller.borrow().git.branch(), "main");

    repo.write("local.txt", "local\n");
    repo.commit_all("local commit");
    let local_head = repo.head();
    other.write("remote2.txt", "remote2\n");
    other.commit_all("remote commit 2");
    other.git(&["push", "-q", "origin", "main"]);
    dispatch(&mut state, WorkbenchMsg::UpdateProject);
    pump(&controller, &mut state);
    let prompt = state
        .shell
        .update_prompt
        .as_ref()
        .unwrap_or_else(|| panic!("diverged update must stop with prompt"));
    assert_eq!(prompt.title, "git-update-diverged-title");
    assert!(
        prompt.message.contains("ahead 1, behind 1"),
        "divergence message must carry exact counts: {}",
        prompt.message
    );
    assert_eq!(
        repo.head(),
        local_head,
        "diverged update must not move HEAD"
    );
    assert!(!repo.root.join(".git/MERGE_HEAD").exists());
    assert!(!repo.root.join(".git/rebase-merge").exists());
    assert!(!repo.root.join(".git/rebase-apply").exists());

    repo.git(&["switch", "-q", "-c", "local-only"]);
    dispatch(&mut state, WorkbenchMsg::UpdateProject);
    pump(&controller, &mut state);
    assert_eq!(
        state
            .shell
            .update_prompt
            .as_ref()
            .map(|prompt| prompt.title),
        Some("git-update-no-upstream-title")
    );

    repo.git(&["checkout", "-q", "--detach", "HEAD"]);
    dispatch(&mut state, WorkbenchMsg::UpdateProject);
    pump(&controller, &mut state);
    let prompt = state
        .shell
        .update_prompt
        .as_ref()
        .unwrap_or_else(|| panic!("detached update must report no upstream"));
    assert_eq!(prompt.title, "git-update-no-upstream-title");
    assert!(prompt.message.contains("detached"));
}

#[test]
fn create_branch_validates_live_existing_and_remote_tracking() {
    let remote = TempApp::new("create-remote", true);
    let repo = TempApp::seeded("create-repo");
    repo.add_remote(&remote);
    repo.git(&["push", "-q", "-u", "origin", "main"]);
    repo.git(&["update-ref", "refs/remotes/origin/topic", &repo.head()]);
    let (controller, mut state) = open_state(&repo.root);

    dispatch(&mut state, WorkbenchMsg::ToggleNewBranchInput);
    assert!(state.shell.new_branch_open);
    state.shell.new_branch_name = "bad..name".to_owned();
    dispatch(&mut state, WorkbenchMsg::ConfirmNewBranch);
    assert!(
        state
            .shell
            .new_branch_error
            .as_deref()
            .unwrap_or("")
            .contains("..")
    );
    assert!(
        !repo
            .git(&["branch", "--list", "bad..name"])
            .contains("bad..name")
    );

    state.shell.new_branch_name = "feature/功能".to_owned();
    dispatch(&mut state, WorkbenchMsg::ConfirmNewBranch);
    pump(&controller, &mut state);
    assert_eq!(repo.branch(), "feature/功能");
    assert!(!state.shell.new_branch_open);
    assert!(notice(&state).contains("feature/功能"));

    dispatch(&mut state, WorkbenchMsg::ToggleNewBranchInput);
    state.shell.new_branch_name = "main".to_owned();
    dispatch(&mut state, WorkbenchMsg::ConfirmNewBranch);
    pump(&controller, &mut state);
    assert!(
        state
            .shell
            .new_branch_error
            .as_deref()
            .unwrap_or("")
            .contains("already exists"),
        "existing branch must offer direct checkout: {:?}",
        state.shell.new_branch_error
    );
    assert!(state.shell.new_branch_open);
    dispatch(&mut state, WorkbenchMsg::CancelNewBranch);
    assert!(!state.shell.new_branch_open);

    dispatch(&mut state, WorkbenchMsg::ToggleNewBranchInput);
    state.shell.new_branch_name = "topic".to_owned();
    dispatch(&mut state, WorkbenchMsg::ConfirmNewBranch);
    pump(&controller, &mut state);
    assert_eq!(repo.branch(), "topic");
    assert_eq!(
        repo.git(&["rev-parse", "--abbrev-ref", "topic@{upstream}"]),
        "origin/topic"
    );
    assert!(notice(&state).contains("origin/topic"));
}

#[allow(
    clippy::too_many_lines,
    reason = "One end-to-end error-path test covers occupied, lock, detached, close, and duplicate cases"
)]
#[test]
fn occupied_worktree_index_lock_detached_push_and_close_report_errors() {
    let repo = TempApp::seeded("errors-repo");
    repo.git(&["branch", "other"]);
    repo.add_busy_worktree("busy");
    let (controller, mut state) = open_state(&repo.root);

    let busy_id = intern(&state, "refs/heads/busy");
    dispatch(&mut state, WorkbenchMsg::CheckoutBranch(busy_id));
    pump(&controller, &mut state);
    let error = state
        .shell
        .branch_flow
        .error
        .clone()
        .unwrap_or_else(|| panic!("occupied worktree must error"));
    assert!(
        error.message.contains("already checked out in worktree"),
        "error: {}",
        error.message
    );
    assert_eq!(repo.branch(), "main");
    assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));

    let other_id = intern(&state, "refs/heads/other");
    std::fs::write(repo.root.join(".git/index.lock"), "lock").ok();
    dispatch(&mut state, WorkbenchMsg::CheckoutBranch(other_id));
    pump(&controller, &mut state);
    let error = state
        .shell
        .branch_flow
        .error
        .clone()
        .unwrap_or_else(|| panic!("index.lock must error"));
    assert!(
        error.message.contains("index.lock"),
        "index.lock stderr must be preserved: {}",
        error.message
    );
    assert_eq!(repo.branch(), "main");
    std::fs::remove_file(repo.root.join(".git/index.lock")).ok();

    repo.git(&["checkout", "-q", "--detach", "HEAD"]);
    dispatch(&mut state, WorkbenchMsg::PushCurrentBranch);
    pump(&controller, &mut state);
    let error = state
        .shell
        .branch_flow
        .error
        .clone()
        .unwrap_or_else(|| panic!("detached push must error"));
    assert!(
        error.message.contains("detached"),
        "error: {}",
        error.message
    );
    assert!(!state.shell.push_preview_open);

    repo.git(&["switch", "-q", "other"]);
    repo.git(&["switch", "-q", "main"]);
    dispatch(&mut state, WorkbenchMsg::CheckoutBranch(other_id));
    let report = controller.borrow().evaluate_close();
    assert!(
        report
            .pending_publications()
            .iter()
            .any(|blocker| blocker.detail().contains("Git branch operation")),
        "in-flight branch op must be reported on app close"
    );
    let before = notice(&state);
    dispatch(&mut state, WorkbenchMsg::CheckoutBranch(other_id));
    assert_ne!(
        notice(&state),
        before,
        "duplicate click while in flight must produce a busy notice"
    );
    assert!(state.shell.branch_flow.error.is_none());
    pump(&controller, &mut state);
    assert_eq!(repo.branch(), "other");
    let clean_report = controller.borrow().evaluate_close();
    assert!(clean_report.pending_publications().is_empty());
}

#[test]
fn external_terminal_branch_switch_auto_updates_pill_log_and_active_buffer() {
    let repo = TempApp::seeded("external-switch");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("a.txt", "other-a\n");
    repo.commit_all("other work");
    repo.git(&["switch", "-q", "main"]);
    let (controller, mut state) = open_state(&repo.root);
    controller
        .borrow_mut()
        .set_wake_handle(crate::fixture::host::AsyncWakeHandle::default());
    controller
        .borrow_mut()
        .open_file("a.txt")
        .unwrap_or_else(|error| panic!("open a.txt: {error}"));
    assert_eq!(controller.borrow().git.branch(), "main");

    repo.git(&["switch", "-q", "other"]);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        {
            let mut c = controller
                .try_borrow_mut()
                .unwrap_or_else(|error| panic!("controller borrow failed: {error}"));
            let _ = c.poll_async_services();
        }
        let _ = apply_pending_commit(&mut state);
        let branch = controller.borrow().git.branch().to_owned();
        let log_head = controller
            .borrow()
            .git_log()
            .git_log_projection()
            .head_branch;
        let buffer = controller
            .borrow()
            .active_buffer()
            .and_then(|buffer| buffer.read_text().ok())
            .unwrap_or_default()
            .replace("\r\n", "\n");
        if branch == "other" && log_head.as_deref() == Some("other") && buffer == "other-a\n" {
            break;
        }
        if Instant::now() >= deadline {
            panic!(
                "external branch switch must auto-update pill/log/buffer: branch={branch} log={log_head:?} buffer={buffer:?}"
            );
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let log = controller.borrow().git_log().git_log_projection();
    assert_eq!(log.head_branch.as_deref(), Some("other"));
    assert_eq!(controller.borrow().git.branch(), "other");
}

#[test]
fn fetch_route_is_tracked_and_refreshes_remote_refs() {
    let remote = TempApp::new("fetch-remote", true);
    let repo = TempApp::seeded("fetch-repo");
    repo.add_remote(&remote);
    repo.git(&["push", "-q", "-u", "origin", "main"]);
    let other = TempApp::new("fetch-other", false);
    other.clone_tracking(&remote, "main");
    other.write("fetched.txt", "fetched\n");
    other.commit_all("fetched commit");
    other.git(&["push", "-q", "origin", "main:refs/heads/feature/fetched"]);
    let (controller, mut state) = open_state(&repo.root);

    controller
        .borrow_mut()
        .git_log_mut()
        .fetch()
        .unwrap_or_else(|error| panic!("fetch dispatch failed: {error}"));
    assert!(state.shell.branch_flow.active.is_none());
    pump(&controller, &mut state);
    assert_eq!(
        repo.git(&["rev-parse", "refs/remotes/origin/feature/fetched"]),
        other.head()
    );
    assert!(notice(&state).to_lowercase().contains("fetch"));
}

#[test]
fn idle_branch_drift_poll_only_refreshes_when_head_changes() {
    let repo = TempApp::seeded("idle-drift");
    let (controller, _state) = open_state(&repo.root);
    let poll = || {
        controller
            .borrow_mut()
            .git_log_mut()
            .poll_external_branch_drift(Some("main".to_owned()), true, false)
            .0
    };
    assert!(
        !poll(),
        "first poll must only seed the baseline fingerprint"
    );
    for _ in 0..4 {
        assert!(!poll(), "unchanged idle HEAD must never request a refresh");
    }
    std::thread::sleep(Duration::from_millis(600));
    std::fs::write(repo.root.join(".git/HEAD"), "ref: refs/heads/other\n")
        .unwrap_or_else(|error| panic!("write HEAD: {error}"));
    assert!(poll(), "changed HEAD must request exactly one refresh");
    assert!(!poll(), "the following idle poll must not request again");
}
