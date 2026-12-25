// @author kongweiguang
#![deny(unsafe_code)]

//! Real temp-repository integration tests verifying WP-E2 `actions.rs` and unified Amend state.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::prelude::WindowId;

use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::git_commit::reduce_git_commit_message;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};

use super::actions::{CommitE2Msg, reduce_commit_e2};

static NEXT_OPS_ID: AtomicU64 = AtomicU64::new(1);

struct TempRepo {
    root: PathBuf,
}

impl TempRepo {
    fn new(prefix: &str) -> Self {
        let id = NEXT_OPS_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-e2-ops-{prefix}-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn init_with_commit() -> Self {
        let repo = Self::new("repo");
        repo.git(&["init", "--quiet"]);
        repo.git(&["config", "user.name", "Kode Test"]);
        repo.git(&["config", "user.email", "kode-test@example.invalid"]);
        repo.write("app.txt", "base\n");
        repo.git(&["add", "--", "app.txt"]);
        repo.git(&["commit", "--quiet", "-m", "initial commit"]);
        repo
    }

    fn init_bare() -> Self {
        let repo = Self::new("bare");
        repo.git(&["init", "--bare", "--quiet"]);
        repo
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, text).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.root.join(rel)).unwrap()
    }

    fn git(&self, args: &[&str]) -> String {
        git_cmd(&self.root, args)
    }

    fn head_subject(&self) -> String {
        self.git(&["log", "-1", "--format=%s", "HEAD"])
    }

    fn commit_count(&self) -> usize {
        self.git(&["rev-list", "--count", "HEAD"])
            .parse::<usize>()
            .unwrap()
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn git_cmd(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn make_state(root: &Path) -> WorkbenchState {
    let wb = KodeWorkbench::new(root).expect("open workbench");
    let win = WindowId::new(1, NonZeroU32::MIN);
    WorkbenchState::new(Rc::new(RefCell::new(wb)), win)
}

#[test]
fn actions_add_to_gitignore_writes_dedups_and_rejects_traversal() {
    let repo = TempRepo::init_with_commit();
    repo.write("scratch.log", "temp\n");
    let mut state = make_state(&repo.root);
    let path_id = state.paths.borrow_mut().intern("scratch.log");

    reduce_commit_e2(&mut state, CommitE2Msg::AddToGitignore(path_id)).unwrap();
    assert_eq!(repo.read(".gitignore"), "scratch.log\n");

    // Calling again deduplicates instead of appending a second line.
    reduce_commit_e2(&mut state, CommitE2Msg::AddToGitignore(path_id)).unwrap();
    assert_eq!(repo.read(".gitignore"), "scratch.log\n");

    // Traversal path is rejected with an error.
    let bad_id = state.paths.borrow_mut().intern("../escape.txt");
    assert!(reduce_commit_e2(&mut state, CommitE2Msg::AddToGitignore(bad_id)).is_err());
}

#[test]
fn actions_undo_last_commit_soft_resets_preserving_partial_staging() {
    let repo = TempRepo::init_with_commit();
    repo.write("feature.txt", "v1\n");
    repo.git(&["add", "--", "feature.txt"]);
    repo.git(&["commit", "--quiet", "-m", "second commit"]);
    let first_oid = repo.git(&["rev-parse", "HEAD~1"]);

    // Create partial staging on app.txt before undoing HEAD.
    repo.write("app.txt", "staged-line\n");
    repo.git(&["add", "--", "app.txt"]);
    repo.write("app.txt", "unstaged-line\n");

    let mut state = make_state(&repo.root);
    {
        let ctrl = state.controller.borrow();
        let (inputs, snap) = ctrl.inspect_undo_last_commit().unwrap();
        assert!(!inputs.is_unborn);
        assert!(inputs.has_parent);
        assert!(inputs.has_partial_staging);
        assert_eq!(snap.head_subject.as_deref(), Some("second commit"));
    }

    reduce_commit_e2(&mut state, CommitE2Msg::UndoLastCommit).unwrap();
    let _ = state
        .controller
        .borrow_mut()
        .git_log_mut()
        .drain_async_git_until_idle(std::time::Duration::from_secs(5));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), first_oid);
    // Partial staging on app.txt must remain intact in index and worktree.
    assert_eq!(repo.git(&["show", ":app.txt"]), "staged-line");
    assert_eq!(repo.read("app.txt"), "unstaged-line\n");
}

#[test]
fn actions_commit_staged_only_leaves_unstaged_edits() {
    let repo = TempRepo::init_with_commit();
    repo.write("app.txt", "staged-version\n");
    repo.git(&["add", "--", "app.txt"]);
    repo.write("app.txt", "worktree-only-version\n");

    let mut state = make_state(&repo.root);
    state
        .shell
        .commit_composer
        .replace_all("commit only staged", 10);
    reduce_commit_e2(&mut state, CommitE2Msg::CommitStagedOnly).unwrap();

    assert_eq!(repo.commit_count(), 2);
    assert_eq!(repo.head_subject(), "commit only staged");
    assert_eq!(repo.git(&["show", "HEAD:app.txt"]), "staged-version");
    assert_eq!(repo.read("app.txt"), "worktree-only-version\n");
    assert_eq!(
        state.shell.commit_composer.message_history.back().map(String::as_str),
        Some("commit only staged")
    );
}

#[test]
fn actions_confirm_undo_root_commit_refuses_non_root_and_resets_root() {
    let repo = TempRepo::init_with_commit();
    let mut state = make_state(&repo.root);

    // Single root commit -> UndoLastCommit opens root confirm instead of failing.
    reduce_commit_e2(&mut state, CommitE2Msg::UndoLastCommit).unwrap();
    assert!(state.shell.commit_composer.undo_root_confirm_open);

    // ConfirmUndoRootCommit deletes HEAD ref back to unborn branch.
    reduce_commit_e2(&mut state, CommitE2Msg::ConfirmUndoRootCommit).unwrap();
    let _ = state
        .controller
        .borrow_mut()
        .git_log_mut()
        .drain_async_git_until_idle(std::time::Duration::from_secs(5));
    assert!(!state.shell.commit_composer.undo_root_confirm_open);
    let head_check = Command::new("git")
        .current_dir(&repo.root)
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .unwrap();
    assert!(!head_check.status.success());

    // Two commits -> ConfirmUndoRootCommit refuses when HEAD has a parent.
    repo.git(&["commit", "--quiet", "-m", "root"]);
    repo.write("b.txt", "b\n");
    repo.git(&["add", "--", "b.txt"]);
    repo.git(&["commit", "--quiet", "-m", "child"]);
    state.controller.borrow_mut().refresh_git_state();
    assert!(reduce_commit_e2(&mut state, CommitE2Msg::ConfirmUndoRootCommit).is_err());
    assert_eq!(repo.commit_count(), 2);
}

#[test]
fn actions_diverged_rebase_and_force_with_lease_execute_real_remote() {
    let bare = TempRepo::init_bare();
    let repo = TempRepo::init_with_commit();
    let branch = repo.git(&["branch", "--show-current"]);
    let remote_url = bare.root.to_string_lossy().into_owned();
    repo.git(&["remote", "add", "origin", &remote_url]);
    repo.git(&["push", "--quiet", "-u", "origin", &branch]);

    // Clone a peer repo to advance remote with a divergent commit.
    let peer = TempRepo::new("peer");
    peer.git(&["clone", "--quiet", &remote_url, "."]);
    peer.git(&["config", "user.name", "Peer"]);
    peer.git(&["config", "user.email", "peer@example.invalid"]);
    peer.write("peer.txt", "from peer\n");
    peer.git(&["add", "--", "peer.txt"]);
    peer.git(&["commit", "--quiet", "-m", "peer commit"]);
    peer.git(&["push", "--quiet", "origin", &branch]);

    // Advance local repo with a non-conflicting commit.
    repo.write("local.txt", "from local\n");
    repo.git(&["add", "--", "local.txt"]);
    repo.git(&["commit", "--quiet", "-m", "local commit"]);
    repo.git(&["fetch", "--quiet", "origin"]);

    let mut state = make_state(&repo.root);
    // Plain ConfirmPushPreview (empty list -> push_head_oid) fails against diverged remote.
    assert!(reduce_commit_e2(&mut state, CommitE2Msg::ConfirmPushPreview).is_err());

    // Real DivergedRebase brings peer commit underneath local commit.
    reduce_commit_e2(&mut state, CommitE2Msg::DivergedRebase).unwrap();
    let _ = state
        .controller
        .borrow_mut()
        .git_log_mut()
        .drain_async_git_until_idle(std::time::Duration::from_secs(5));
    state.controller.borrow_mut().refresh_git_state();
    assert!(repo.root.join("peer.txt").is_file());
    assert_eq!(repo.commit_count(), 3);

    // After rebase, ConfirmPushPreview pushes cleanly to origin.
    reduce_commit_e2(&mut state, CommitE2Msg::ConfirmPushPreview).unwrap();
    let _ = state
        .controller
        .borrow_mut()
        .git_log_mut()
        .drain_async_git_until_idle(std::time::Duration::from_secs(5));
    let remote_head = git_cmd(&bare.root, &["rev-parse", &format!("refs/heads/{branch}")]);
    assert_eq!(remote_head, repo.git(&["rev-parse", "HEAD"]));
}

#[test]
fn toggle_amend_unifies_composer_and_shell_state() {
    let repo = TempRepo::init_with_commit();
    let mut state = make_state(&repo.root);
    state.shell.commit_composer.replace_all("new draft", 1);
    state.shell.commit_message = "new draft".to_owned();

    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend).unwrap();
    assert!(state.shell.commit_composer.amend);
    assert!(state.shell.commit_amend);
    assert_eq!(state.shell.commit_composer.text(), "initial commit");
    assert_eq!(state.shell.commit_message, "initial commit");
    assert_eq!(
        state.shell.commit_composer.stashed_new_draft.as_deref(),
        Some("new draft")
    );

    reduce_git_commit_message(&mut state, WorkbenchMsg::ToggleAmend).unwrap();
    assert!(!state.shell.commit_composer.amend);
    assert!(!state.shell.commit_amend);
    assert_eq!(state.shell.commit_composer.text(), "new draft");
    assert_eq!(state.shell.commit_message, "new draft");
}
