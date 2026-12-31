// @author kongweiguang

//! Wave 9 unit tests: inline quick-actions, discard-with-backup, non-clobbering Amend, and branch preflight.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_git::RepoOpState;

use super::branch_ops::{MergeOutcome, validate_branch_delete, validate_branch_merge};
use super::quick_ops::{AmendDraftState, AmendToggleResult};
use crate::workbench_app::controller::KodeWorkbench;

static NEXT_W9_DIR_ID: AtomicU64 = AtomicU64::new(1);

struct TempGitDir {
    root: PathBuf,
}

impl TempGitDir {
    fn new_repo() -> Self {
        let id = NEXT_W9_DIR_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("kode-w9-commit-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root)
            .unwrap_or_else(|error| panic!("create temp dir {}: {error}", root.display()));
        let dir = Self { root };
        dir.git(&["init", "--quiet"]);
        dir.git(&["config", "user.name", "Kode W9 Test"]);
        dir.git(&["config", "user.email", "kode-w9@example.invalid"]);
        dir.git(&["config", "core.autocrlf", "false"]);
        dir.write("app.txt", b"line1\nline2\nline3\n");
        dir.write("extra.txt", b"extra-base\n");
        dir.git(&["add", "--", "."]);
        dir.git(&["commit", "--quiet", "-m", "baseline"]);
        dir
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
        let out = Command::new("git")
            .current_dir(&self.root)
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
}

impl Drop for TempGitDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn open_wb(dir: &TempGitDir) -> KodeWorkbench {
    KodeWorkbench::new(&dir.root).unwrap_or_else(|e| panic!("open workbench failed: {e}"))
}

#[test]
fn inline_quick_stage_unstage_and_discard_with_backup() {
    let dir = TempGitDir::new_repo();
    dir.write("app.txt", b"modified local bytes\n");
    dir.write("scratch.tmp", b"untracked payload\n");
    let mut wb = open_wb(&dir);

    // Stage and unstage quick actions.
    wb.stage_file_quick("app.txt")
        .unwrap_or_else(|e| panic!("quick stage failed: {e}"));
    wb.unstage_file_quick("app.txt")
        .unwrap_or_else(|e| panic!("quick unstage failed: {e}"));

    // Path traversal is rejected.
    assert!(wb.discard_file_with_backup("../escape.txt").is_err());

    // Discard modified tracked file creates backup matching modified bytes and restores HEAD.
    let tracked_backup = wb
        .discard_file_with_backup("app.txt")
        .unwrap_or_else(|e| panic!("discard tracked failed: {e}"));
    assert!(!tracked_backup.was_untracked);
    let _ = wb
        .git_log_mut()
        .drain_async_git_until_idle(std::time::Duration::from_secs(5));
    let saved_tracked = std::fs::read(&tracked_backup.backup_path)
        .unwrap_or_else(|e| panic!("read backup failed: {e}"));
    assert_eq!(saved_tracked, b"modified local bytes\n");
    let restored = std::fs::read(dir.root.join("app.txt"))
        .unwrap_or_else(|e| panic!("read restored failed: {e}"));
    assert_eq!(restored, b"line1\nline2\nline3\n");

    // Discard untracked file backs up bytes before removing from worktree.
    let untracked_backup = wb
        .discard_file_with_backup("scratch.tmp")
        .unwrap_or_else(|e| panic!("discard untracked failed: {e}"));
    assert!(untracked_backup.was_untracked);
    let saved_untracked = std::fs::read(&untracked_backup.backup_path)
        .unwrap_or_else(|e| panic!("read untracked backup failed: {e}"));
    assert_eq!(saved_untracked, b"untracked payload\n");
    assert!(!dir.root.join("scratch.tmp").exists());
}

#[test]
fn non_clobbering_amend_preserves_user_draft() {
    let mut state = AmendDraftState::default();

    // Unborn branch without HEAD commit message.
    let (draft, res) = state.toggle("", None);
    assert_eq!(draft, "");
    assert_eq!(res, AmendToggleResult::EnabledNoHeadCommit);
    let (draft, res) = state.toggle(&draft, None);
    assert_eq!(res, AmendToggleResult::DisabledKeptDraft);
    assert_eq!(draft, "");

    // Empty draft loads HEAD commit message cleanly.
    let (draft, res) = state.toggle("", Some("feat: previous commit"));
    assert_eq!(draft, "feat: previous commit");
    assert_eq!(
        res,
        AmendToggleResult::EnabledLoadedHead {
            message: "feat: previous commit".to_owned()
        }
    );

    // Toggling off keeps draft intact.
    let (draft, res) = state.toggle(&draft, Some("feat: previous commit"));
    assert_eq!(draft, "feat: previous commit");
    assert_eq!(res, AmendToggleResult::DisabledKeptDraft);

    // User-edited draft must NEVER be overwritten when Amend is enabled.
    let user_text = "wip: my custom commit note";
    state.mark_draft_edited(user_text);
    let (draft, res) = state.toggle(user_text, Some("feat: previous commit"));
    assert_eq!(draft, user_text);
    assert_eq!(
        res,
        AmendToggleResult::EnabledKeptUserDraft {
            head_message: "feat: previous commit".to_owned()
        }
    );
}

#[test]
fn branch_delete_and_merge_preflight_enforce_safety_rules() {
    let dir = TempGitDir::new_repo();
    let current = dir.git(&["branch", "--show-current"]);
    dir.git(&["checkout", "-b", "feature/merged"]);
    dir.write("merged.txt", b"ok\n");
    dir.git(&["add", "-A"]);
    dir.git(&["commit", "--quiet", "-m", "merged work"]);
    dir.git(&["checkout", &current]);
    dir.git(&["merge", "--no-ff", "--no-edit", "feature/merged"]);

    dir.git(&["checkout", "-b", "feature/unmerged"]);
    dir.write("app.txt", b"unmerged edit\n");
    dir.git(&["add", "-A"]);
    dir.git(&["commit", "--quiet", "-m", "unmerged work"]);
    dir.git(&["checkout", &current]);

    let mut wb = open_wb(&dir);
    let _ = wb
        .git_log_mut()
        .drain_async_git_until_idle(std::time::Duration::from_secs(5));
    // Reject deleting current branch.
    let cur_check = wb.preflight_delete_branch(&current);
    assert!(!cur_check.allowed);
    assert!(cur_check.is_current);

    // Reject unknown branch.
    assert!(!wb.preflight_delete_branch("does/not/exist").allowed);

    // Warn on unmerged branch and refuse non-force delete.
    let unmerged_check = wb.preflight_delete_branch("feature/unmerged");
    assert!(unmerged_check.allowed);
    assert!(!unmerged_check.is_merged);
    assert!(unmerged_check.warning.is_some());
    assert!(wb.delete_branch_checked("feature/unmerged", false).is_err());

    // Merged branch deletes cleanly without force.
    let merged_check = wb.preflight_delete_branch("feature/merged");
    assert!(merged_check.allowed);
    assert!(merged_check.is_merged);
    assert!(merged_check.warning.is_none());
    let deleted = wb
        .delete_branch_checked("feature/merged", false)
        .unwrap_or_else(|e| panic!("delete merged failed: {e}"));
    assert_eq!(deleted, "feature/merged");

    // Merge preflight rejects self-merge, non-normal op state, and unknown branch.
    assert!(!wb.preflight_merge_branch(&current).allowed);
    assert!(
        !validate_branch_merge(
            wb.git.branches(),
            "feature/unmerged",
            RepoOpState::Merge,
            false
        )
        .allowed
    );
    assert!(!validate_branch_delete(wb.git.branches(), "nonexistent", false).allowed);

    // Dirty worktree produces a warning before merging.
    dir.write("extra.txt", b"dirty change\n");
    wb.refresh_git_state();
    let dirty_merge = wb.preflight_merge_branch("feature/unmerged");
    assert!(dirty_merge.allowed);
    assert!(dirty_merge.warning.is_some());

    // Clean merge succeeds.
    dir.write("extra.txt", b"extra-base\n");
    wb.refresh_git_state();
    let outcome = wb
        .merge_branch_checked("feature/unmerged")
        .unwrap_or_else(|e| panic!("merge failed: {e}"));
    assert!(matches!(outcome, MergeOutcome::Merged { .. }));
    let _ = wb
        .git_log_mut()
        .drain_async_git_until_idle(std::time::Duration::from_secs(5));
    assert_eq!(dir.git(&["log", "-1", "--format=%s"]).trim(), "unmerged work");
}
