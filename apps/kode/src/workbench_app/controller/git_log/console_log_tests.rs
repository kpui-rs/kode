// @author kongweiguang
#![deny(unsafe_code)]

//! Real-temp-git-repo integration tests for `Git -> Console` command logging,
//! bounded ring buffer, `Clear Console`, and `Git -> Reflog` reveal + `Copy OID`.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use kode_core::WorkbenchSettings;
use kpui::platform::PlatformCommand;
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use super::CONSOLE_RING_CAP;
use crate::fixture::create_workbench_runtime;
use crate::workbench_app::controller::git_commit::apply::apply_commit_completion;
use crate::workbench_app::controller::git_commit::branch_ops::w23_safety::{
    ACTION_W23_REFLOG_COPY_OID, ACTION_W23_REFLOG_REVEAL, dispatch_w23_action,
};
use crate::workbench_app::git::{CommitJobOutcome, CommitJobResult};
use crate::workbench_app::messages::{G3Command, WorkbenchMsg};
use crate::workbench_app::services::notifications::ToastSeverity;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

struct LocalTempRepo {
    root: PathBuf,
}

impl LocalTempRepo {
    fn new(tag: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("kode-{tag}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let repo = Self { root };
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.email", "tester@example.com"]);
        repo.git(&["config", "user.name", "Tester"]);
        repo
    }

    fn git(&self, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn write(&self, rel: &str, body: &str) {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
        }
        fs::write(path, body).unwrap_or_else(|e| panic!("write {rel}: {e}"));
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "."]);
        self.git(&["commit", "--quiet", "-m", message]);
    }
}

impl Drop for LocalTempRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn real_repo_checkout_and_stash_record_ok_and_err_console_entries() {
    let repo = LocalTempRepo::new("w44-console-real");
    repo.write("main.txt", "v1\n");
    repo.commit("feat: initial");
    repo.git(&["checkout", "-b", "feature/demo"]);

    let mut log = crate::workbench_app::controller::GitLogController::new(repo.root.clone());
    log.clear_console();

    // Valid checkout records OK with exact command summary.
    log.spawn_menu_op(
        vec!["switch".to_owned(), "main".to_owned()],
        "git-checkout-label",
        "ok".to_owned(),
        false,
        None,
    )
    .unwrap_or_else(|e| panic!("spawn switch ok: {e}"));
    let _ = log.drain_async_git_until_idle(Duration::from_secs(5));
    let entries: Vec<_> = log.console.entries().iter().cloned().collect();
    let ok_switch = entries
        .iter()
        .find(|e| e.command_label == "git switch main")
        .unwrap_or_else(|| panic!("expected git switch main entry, got {entries:?}"));
    assert_eq!(ok_switch.exit_code, Some(0));

    // Invalid checkout records ERR with non-empty redacted stderr snippet.
    log.spawn_menu_op(
        vec!["switch".to_owned(), "does-not-exist-branch".to_owned()],
        "git-checkout-label",
        "err".to_owned(),
        false,
        None,
    )
    .unwrap_or_else(|e| panic!("spawn switch err: {e}"));
    let _ = log.drain_async_git_until_idle(Duration::from_secs(5));
    let entries: Vec<_> = log.console.entries().iter().cloned().collect();
    let err_switch = entries
        .iter()
        .find(|e| e.command_label == "git switch does-not-exist-branch")
        .unwrap_or_else(|| panic!("expected failed switch entry, got {entries:?}"));
    assert_ne!(err_switch.exit_code, Some(0));
    assert!(!err_switch.stderr_redacted.is_empty());

    // Real stash push via modal API records OK with message summary and output snippet.
    repo.write("main.txt", "dirty v2\n");
    log.open_stash_push_modal(repo.root.clone());
    log.stash_modal_push_text("wip demo");
    let _ = log
        .confirm_stash_push_async()
        .unwrap_or_else(|e| panic!("confirm stash push: {e}"));
    let _ = log.drain_async_git_until_idle(Duration::from_secs(5));
    let entries: Vec<_> = log.console.entries().iter().cloned().collect();
    let stash_entry = entries
        .iter()
        .find(|e| e.command_label == "git stash push -u -m \"wip demo\"")
        .unwrap_or_else(|| panic!("expected stash push entry, got {entries:?}"));
    assert_eq!(stash_entry.exit_code, Some(0));
    assert!(!stash_entry.stderr_redacted.is_empty());
}

#[test]
fn commit_completion_and_clear_console_button_update_console_entries() {
    let repo = LocalTempRepo::new("w44-console-commit-clear");
    repo.write("a.txt", "v1\n");
    repo.commit("feat: seed");

    let mut session = create_workbench_runtime(
        &WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(800.0))),
        &repo.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));

    {
        let mut state = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"))
            .0
            .clone();
        apply_commit_completion(
            &mut state,
            CommitJobOutcome {
                message: "feat: record commit".to_owned(),
                result: Ok(CommitJobResult::Committed {
                    oid: "abcdef1234567890abcdef1234567890abcdef12".to_owned(),
                    pushed: false,
                }),
            },
        );
        apply_commit_completion(
            &mut state,
            CommitJobOutcome {
                message: "fix: failed commit".to_owned(),
                result: Err("pre-commit hook failed".to_owned()),
            },
        );
    }

    let entries = session
        .controller
        .borrow()
        .git_log()
        .git_log_projection()
        .console_entries;
    assert!(
        entries
            .iter()
            .any(|e| e.command_label == "git commit -m \"feat: record commit\""
                && e.exit_code == Some(0)),
        "expected OK commit entry, got {entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|e| e.command_label == "git commit -m \"fix: failed commit\""
                && e.exit_code == Some(1)
                && e.stderr_redacted.contains("pre-commit hook failed")),
        "expected ERR commit entry, got {entries:?}"
    );

    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::GitLogClearConsole))
        .unwrap_or_else(|e| panic!("clear console: {e}"));
    let after = session
        .controller
        .borrow()
        .git_log()
        .git_log_projection()
        .console_entries;
    assert!(after.is_empty(), "Clear Console must empty all entries");
    const { assert!(CONSOLE_RING_CAP <= 200) };
}

#[test]
fn reflog_copy_oid_toasts_success_and_reveal_switches_to_git_log() {
    let repo = LocalTempRepo::new("w44-reflog-actions");
    repo.write("main.txt", "v1\n");
    repo.commit("feat: first commit");
    let head_oid = {
        let out = Command::new("git")
            .arg("-C")
            .arg(&repo.root)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap_or_else(|e| panic!("rev-parse: {e}"));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };

    let session = create_workbench_runtime(
        &WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(800.0))),
        &repo.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    session
        .controller
        .borrow_mut()
        .git_log_mut()
        .refresh()
        .unwrap_or_else(|e| panic!("refresh: {e}"));

    let mut state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .clone();
    let oid_id = state.paths.borrow_mut().intern(&head_oid);
    state.shell.branch_flow.w23.reflog_active = true;
    state.shell.git_console = false;

    let handled_copy = dispatch_w23_action(&mut state, ACTION_W23_REFLOG_COPY_OID, oid_id)
        .unwrap_or_else(|e| panic!("copy oid: {e}"));
    assert!(handled_copy);
    assert!(state.pending_commands.iter().any(|cmd| {
        matches!(cmd, PlatformCommand::SetClipboardText { text } if text == &head_oid)
    }));
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert!(
        toasts.iter().any(|t| t.severity == ToastSeverity::Success),
        "Copy OID must push a Success toast notification"
    );

    let handled_reveal = dispatch_w23_action(&mut state, ACTION_W23_REFLOG_REVEAL, oid_id)
        .unwrap_or_else(|e| panic!("reveal: {e}"));
    assert!(handled_reveal);
    assert!(
        !state.shell.branch_flow.w23.reflog_active,
        "Reveal must switch away from Reflog tab"
    );
    assert!(
        !state.shell.git_console,
        "Reveal must switch to Git Log tab, not Console"
    );
    assert_eq!(
        state.shell.bottom.active,
        crate::workbench_app::shell_state::PanelId::Git
    );
    assert!(
        session
            .controller
            .borrow()
            .git_log()
            .selected_handle_for_ui()
            .is_some(),
        "Reveal must select the matching commit in Git Log"
    );
}

#[test]
fn console_record_and_clear_bump_version_stamp_without_bumping_repo_or_diff_gen() {
    let mut log = crate::workbench_app::controller::GitLogController::new_lazy(
        PathBuf::from("."),
        None,
    );
    let initial = log.version_stamp();
    log.record_git_console_now("git commit -m \"fail\"", Some(1), "hook failed");
    let after_record = log.version_stamp();
    assert_ne!(
        initial, after_record,
        "recording a console entry must bump version_stamp for REGION_BOTTOM repaint"
    );
    assert_eq!(initial.0, after_record.0, "repo_gen must stay unchanged");
    assert_eq!(initial.2, after_record.2, "diff_seq must stay unchanged");

    log.clear_console();
    let after_clear = log.version_stamp();
    assert_ne!(
        after_record, after_clear,
        "clearing console must bump version_stamp for REGION_BOTTOM repaint"
    );
    assert_eq!(initial.0, after_clear.0, "repo_gen must stay unchanged");
    assert_eq!(initial.2, after_clear.2, "diff_seq must stay unchanged");
}
