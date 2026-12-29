// @author kongweiguang

//! Regression tests for WP-G2 Commit panel, Branch checkout, Save-and-Stage, and Diff hunk flows.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::{BufferError, ByteOffset, DocumentRevision, SaveOutcome, SavePhase};
use kpui::prelude::WindowId;

use super::{
    CommitExecution, CommitPushMode, ensure_save_outcome_stageable, reduce_git_commit_message,
};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::CommitActionPrompt;

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(1);

/// Disposable directory holding a real Git worktree or bare remote for controller tests.
struct TempGitDir {
    root: PathBuf,
}

impl TempGitDir {
    fn new_repo() -> Self {
        let dir = Self::empty("repo");
        dir.git(&["init", "--quiet"]);
        dir.git(&["config", "user.name", "Kode Test"]);
        dir.git(&["config", "user.email", "kode-test@example.invalid"]);
        dir.write("app.txt", b"line1\nline2\nline3\n");
        dir.write("extra.txt", b"extra-base\n");
        dir.git(&["add", "--", "."]);
        dir.git(&["commit", "--quiet", "-m", "baseline"]);
        dir
    }

    fn empty(prefix: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("kode-app-g2-{prefix}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&root)
            .unwrap_or_else(|error| panic!("create temp dir {}: {error}", root.display()));
        Self { root }
    }

    fn init_bare_remote(&self) {
        self.git(&["init", "--bare", "--quiet"]);
    }

    fn write(&self, rel: &str, bytes: &[u8]) {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .unwrap_or_else(|error| panic!("create parent dir: {error}"));
        }
        std::fs::write(&path, bytes)
            .unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
    }

    fn git(&self, args: &[&str]) -> String {
        git_checked(&self.root, args)
    }

    fn write_hook(&self, name: &str, body: &[u8]) {
        let path = self.root.join(".git").join("hooks").join(name);
        std::fs::write(&path, body).unwrap_or_else(|error| panic!("write hook {name}: {error}"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .unwrap_or_else(|error| panic!("chmod hook {name}: {error}"));
        }
    }
}

impl Drop for TempGitDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn git_checked(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn open_workbench(root: &Path) -> KodeWorkbench {
    KodeWorkbench::new(root).unwrap_or_else(|error| panic!("open workbench failed: {error}"))
}

#[test]
fn ensure_save_outcome_stageable_allows_only_committed() {
    let rev = DocumentRevision::new(7);
    assert!(ensure_save_outcome_stageable(&SaveOutcome::Committed { revision: rev }).is_ok());
    assert!(
        ensure_save_outcome_stageable(&SaveOutcome::Aborted {
            phase: SavePhase::Validating,
            error: BufferError::ExternalConflict
        })
        .is_err()
    );
    assert!(
        ensure_save_outcome_stageable(&SaveOutcome::CommittedRemapPending {
            revision: rev,
            path: PathBuf::from("a.txt")
        })
        .is_err()
    );
    assert!(
        ensure_save_outcome_stageable(&SaveOutcome::CommittedDurabilityUncertain {
            saved_revision: rev,
            current_revision: rev,
            dirty: true
        })
        .is_err()
    );
    assert!(
        ensure_save_outcome_stageable(&SaveOutcome::RecoveryRequired {
            revision: rev,
            path: PathBuf::from("a.txt")
        })
        .is_err()
    );
}

#[test]
fn save_and_stage_rejects_conflicting_aborted_save_without_staging() {
    let repo = TempGitDir::new_repo();
    let mut wb = open_workbench(&repo.root);
    wb.open_file("app.txt")
        .unwrap_or_else(|error| panic!("open app.txt: {error}"));
    wb.edit_active(ByteOffset(0), ByteOffset(0), "buffer-edit\n")
        .unwrap_or_else(|error| panic!("edit app.txt: {error}"));

    // Overwrite on disk so saving hits an external conflict and aborts.
    repo.write("app.txt", b"external-disk-edit\n");

    let result = wb.save_and_stage_file("app.txt");
    assert!(result.is_err(), "aborted save must reject staging");

    let staged = repo.git(&["diff", "--cached", "--name-only"]);
    assert!(
        staged.is_empty(),
        "stale/conflicting disk content must never be staged, got: {staged}"
    );
    let disk = std::fs::read_to_string(repo.root.join("app.txt"))
        .unwrap_or_else(|error| panic!("read app.txt: {error}"));
    assert_eq!(disk, "external-disk-edit\n");
}

#[test]
fn commit_rejects_external_git_add_after_refresh_and_refreshes_model() {
    let repo = TempGitDir::new_repo();
    let mut wb = open_workbench(&repo.root);
    repo.write("app.txt", b"reviewed-change\n");
    repo.git(&["add", "app.txt"]);
    wb.refresh_git_state();

    let head_before = repo.git(&["rev-parse", "HEAD"]);

    // External writer stages another file after the user reviewed the Commit panel.
    repo.write("extra.txt", b"unreviewed-extra\n");
    repo.git(&["add", "extra.txt"]);

    let err =
        wb.commit_and_optionally_push("feat: reviewed only", false, CommitPushMode::CommitOnly);
    assert!(
        err.is_err(),
        "commit must reject drift from reviewed snapshot"
    );

    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head_before);
    assert_eq!(repo.git(&["show", "HEAD:extra.txt"]), "extra-base");
    assert!(
        wb.git
            .commit_entries()
            .iter()
            .any(|entry| entry.path() == "extra.txt"),
        "rejected commit must refresh the displayed commit model"
    );
}

#[test]
fn commit_and_push_does_not_run_symbolic_head_hook_by_default() {
    let remote = TempGitDir::empty("remote");
    remote.init_bare_remote();
    let repo = TempGitDir::new_repo();
    let branch = repo.git(&["branch", "--show-current"]);
    let url = remote.root.to_string_lossy().into_owned();
    repo.git(&["remote", "add", "origin", &url]);
    repo.git(&["push", "-u", "origin", &branch]);
    repo.git(&["branch", "other"]);
    let remote_before = git_checked(
        &remote.root,
        &["rev-parse", &format!("refs/heads/{branch}")],
    );

    repo.write_hook(
        "post-commit",
        b"#!/bin/sh\ngit symbolic-ref HEAD refs/heads/other\n",
    );

    let mut wb = open_workbench(&repo.root);
    repo.write("app.txt", b"commit-and-push-change\n");
    wb.stage_file_disk("app.txt")
        .unwrap_or_else(|error| panic!("stage app.txt: {error}"));

    let outcome = wb
        .commit_and_optionally_push("feat: push check", false, CommitPushMode::CommitAndPush)
        .unwrap_or_else(|error| panic!("commit returned unexpected error: {error}"));
    assert!(matches!(
        outcome,
        CommitExecution::Committed { pushed: true, .. }
    ));
    assert_eq!(
        repo.git(&["symbolic-ref", "HEAD"]),
        format!("refs/heads/{branch}")
    );

    let remote_after = git_checked(
        &remote.root,
        &["rev-parse", &format!("refs/heads/{branch}")],
    );
    assert_ne!(remote_after, remote_before);
    assert_eq!(remote_after, repo.git(&["rev-parse", "HEAD"]));
}

#[test]
fn checkout_branch_named_preserves_modified_file_when_branch_deleted() {
    let repo = TempGitDir::new_repo();
    repo.write("notes", b"committed\n");
    repo.git(&["add", "notes"]);
    repo.git(&["commit", "--quiet", "-m", "add notes"]);
    repo.git(&["branch", "notes"]);

    let mut wb = open_workbench(&repo.root);
    wb.refresh_git_state();

    let modified = b"keep-these-edits\n";
    repo.write("notes", modified);
    repo.git(&["branch", "-D", "notes"]);

    for target in ["refs/heads/notes", "notes"] {
        assert!(
            wb.checkout_branch_named(target).is_err(),
            "stale checkout for '{target}' must fail"
        );
        let disk = std::fs::read(repo.root.join("notes"))
            .unwrap_or_else(|error| panic!("read notes: {error}"));
        assert_eq!(disk, modified);
    }
}

#[test]
fn prompt_view_hunk_opens_index_vs_worktree_diff_viewer() {
    let repo = TempGitDir::new_repo();
    repo.write("app.txt", b"staged-v1\nline2\nline3\n");
    repo.git(&["add", "app.txt"]);
    repo.write("app.txt", b"staged-v1\nline2\nworktree-v2\n");

    let wb = Rc::new(RefCell::new(open_workbench(&repo.root)));
    let mut state = WorkbenchState::new(Rc::clone(&wb), WindowId::new(1, NonZeroU32::MIN));
    state.shell.commit_prompt = Some(CommitActionPrompt::PartiallyStaged {
        path: "app.txt".to_owned(),
    });

    reduce_git_commit_message(&mut state, WorkbenchMsg::PromptViewHunk)
        .unwrap_or_else(|error| panic!("PromptViewHunk failed: {error}"));

    let controller = wb.borrow();
    assert!(controller.git_log().is_diff_active());
    assert!(controller.is_diff_toolbar_active());
    let proj = controller
        .git_log()
        .diff_projection()
        .unwrap_or_else(|| panic!("expected active diff projection"));
    assert_eq!(proj.path, "app.txt");
    assert!(
        proj.allows_stage,
        "IndexVsWorktree diff should allow hunk staging"
    );
}

#[test]
fn commit_and_push_does_not_run_amend_hook_by_default() {
    let remote = TempGitDir::empty("remote-amend");
    remote.init_bare_remote();
    let repo = TempGitDir::new_repo();
    let branch = repo.git(&["branch", "--show-current"]);
    let url = remote.root.to_string_lossy().into_owned();
    repo.git(&["remote", "add", "origin", &url]);
    repo.git(&["push", "-u", "origin", &branch]);
    let remote_before = git_checked(
        &remote.root,
        &["rev-parse", &format!("refs/heads/{branch}")],
    );

    repo.write_hook("post-commit", b"#!/bin/sh\nif [ ! -f .git/hook_ran ]; then\n  touch .git/hook_ran\n  git commit --amend -m \"rewritten\" --no-verify -q\nfi\n");

    let mut wb = open_workbench(&repo.root);
    repo.write("app.txt", b"same-tree-amend-test\n");
    wb.stage_file_disk("app.txt")
        .unwrap_or_else(|error| panic!("stage app.txt: {error}"));

    let outcome = wb
        .commit_and_optionally_push("feat: original", false, CommitPushMode::CommitAndPush)
        .unwrap_or_else(|error| panic!("commit returned unexpected error: {error}"));
    assert!(matches!(
        outcome,
        CommitExecution::Committed { pushed: true, .. }
    ));
    assert!(!repo.root.join(".git/hook_ran").exists());

    let remote_after = git_checked(
        &remote.root,
        &["rev-parse", &format!("refs/heads/{branch}")],
    );
    assert_ne!(remote_after, remote_before);
    assert_eq!(remote_after, repo.git(&["rev-parse", "HEAD"]));
}

#[test]
fn refresh_commit_metadata_clears_preflight_on_unmerged_conflict() {
    let repo = TempGitDir::new_repo();
    let branch = repo.git(&["branch", "--show-current"]);
    repo.git(&["checkout", "-q", "-b", "side"]);
    repo.write("app.txt", b"side\n");
    repo.git(&["commit", "-qam", "side"]);
    repo.git(&["checkout", "-q", &branch]);
    repo.write("app.txt", b"main\n");
    repo.git(&["commit", "-qam", "main"]);
    let merge = Command::new("git")
        .current_dir(&repo.root)
        .args(["merge", "--no-commit", "side"])
        .output()
        .unwrap_or_else(|error| panic!("run merge: {error}"));
    assert!(!merge.status.success());

    let mut wb = open_workbench(&repo.root);
    wb.refresh_git_state();
    assert!(
        wb.git.reviewed_preflight().is_none(),
        "unmerged conflict must clear reviewed_preflight"
    );
    assert!(
        wb.git
            .commit_entries()
            .iter()
            .any(|entry| entry.path() == "app.txt"),
        "conflict entry must still be displayed for user resolution"
    );
}

#[test]
fn commit_runs_off_ui_thread_and_completes() {
    let repo = TempGitDir::new_repo();
    let mut wb = open_workbench(&repo.root);
    repo.write("app.txt", b"async-commit-change\n");
    wb.stage_file_disk("app.txt")
        .unwrap_or_else(|error| panic!("stage app.txt: {error}"));
    let head_before = repo.git(&["rev-parse", "HEAD"]);

    // The Commit button must return immediately instead of waiting ~1501ms on Git subprocesses.
    let started = std::time::Instant::now();
    wb.begin_commit_async(
        "feat: async commit".to_owned(),
        false,
        CommitPushMode::CommitOnly,
    )
    .unwrap_or_else(|error| panic!("begin commit failed: {error}"));
    assert!(
        started.elapsed() < std::time::Duration::from_millis(500),
        "begin_commit_async must return without waiting on Git, took {:?}",
        started.elapsed()
    );
    assert!(
        wb.git.is_committing(),
        "background commit job must be in flight right after begin"
    );

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut outcome = None;
    while std::time::Instant::now() < deadline {
        if let Some(completed) = wb.poll_commit_completion() {
            outcome = Some(completed);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let outcome = outcome.unwrap_or_else(|| panic!("background commit must complete within 10s"));
    assert!(matches!(
        outcome.result,
        Ok(crate::workbench_app::git::CommitJobResult::Committed { pushed: false, .. })
    ));
    assert_ne!(
        repo.git(&["rev-parse", "HEAD"]),
        head_before,
        "HEAD must advance after the background commit completes"
    );
}

#[test]
fn async_commit_refreshes_git_log_and_open_head_vs_index_diff() {
    let repo = TempGitDir::new_repo();
    let mut wb = open_workbench(&repo.root);
    repo.write("app.txt", b"line1\nchanged-a\nchanged-b\n");
    wb.stage_file_disk("app.txt")
        .unwrap_or_else(|error| panic!("stage app.txt: {error}"));
    wb.git_log_mut()
        .open_diff_path("app.txt", kode_git::DiffCompareMode::HeadVsIndex)
        .unwrap_or_else(|error| panic!("open diff: {error}"));
    let before = wb
        .git_log()
        .diff_projection()
        .unwrap_or_else(|| panic!("expected open diff projection"));
    assert!(before.added_lines > 0 || before.removed_lines > 0);

    let commit_msg = "feat: interactive commit check";
    wb.begin_commit_async(commit_msg.to_owned(), false, CommitPushMode::CommitOnly)
        .unwrap_or_else(|error| panic!("begin commit failed: {error}"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut done = false;
    while std::time::Instant::now() < deadline {
        if wb.poll_commit_completion().is_some() {
            done = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(done, "background commit must complete within 10s");

    let after_diff = wb
        .git_log()
        .diff_projection()
        .unwrap_or_else(|| panic!("expected refreshed diff projection"));
    assert_eq!(after_diff.added_lines, 0, "HEAD==Index after commit");
    assert_eq!(after_diff.removed_lines, 0, "HEAD==Index after commit");

    let _ = wb
        .git_log_mut()
        .drain_async_git_until_idle(std::time::Duration::from_secs(5));
    let log_view = wb.git_log().git_log_projection();
    assert!(
        log_view.commits.iter().any(|c| c.subject == commit_msg),
        "Git Log must include '{commit_msg}' after commit, got {:?}",
        log_view.commits.iter().map(|c| &c.subject).collect::<Vec<_>>()
    );
}
