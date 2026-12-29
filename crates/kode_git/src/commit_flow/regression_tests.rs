// @author kongweiguang

//! Focused regression tests for Wave 5 Codex adversarial audit fixes (P0-01 and P1-03).

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::git::tests_support::{TempRepository, commit_all, must};
use crate::git::{GitCliRepo, GitError};

use super::*;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

/// Disposable directory used for bare remotes in regression tests.
struct AuxDir(PathBuf);

impl AuxDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-g2-reg-{prefix}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("create temp dir {}: {error}", path.display()));
        Self(path)
    }

    fn init_bare_remote(&self) {
        let out = Command::new("git")
            .current_dir(&self.0)
            .args(["init", "--bare", "--quiet"])
            .output()
            .unwrap_or_else(|error| panic!("init bare remote: {error}"));
        assert!(out.status.success());
    }
}

impl Drop for AuxDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_hook(repo: &TempRepository, name: &str, body: &[u8]) {
    let hook_path = repo.root.join(".git").join("hooks").join(name);
    std::fs::write(&hook_path, body).unwrap_or_else(|error| panic!("write hook {name}: {error}"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook_path, std::fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|error| panic!("chmod hook {name}: {error}"));
    }
}

#[test]
fn deleted_branch_matching_tracked_filename_preserves_worktree_edits() {
    let temp = TempRepository::new();
    temp.write("notes", b"committed-line\n");
    commit_all(&temp);
    let main_branch = String::from_utf8_lossy(&temp.git_checked(&["branch", "--show-current"]))
        .trim()
        .to_owned();

    // Create branch `notes` matching tracked file `notes`, switch back, and edit the file.
    temp.git_checked(&["branch", "notes"]);
    let modified = b"unsaved-important-user-edits\n";
    temp.write("notes", modified);

    // Delete branch `notes` externally before the stale checkout runs.
    temp.git_checked(&["branch", "-D", "notes"]);

    let repo = must(GitCliRepo::open(&temp.root));
    for stale_target in ["notes", "refs/heads/notes"] {
        let err = checkout_branch(&repo, stale_target);
        assert!(
            matches!(err, Err(GitError::CommandFailed { .. })),
            "expected checkout error for deleted branch '{stale_target}', got {err:?}"
        );
        let disk = std::fs::read(temp.root.join("notes"))
            .unwrap_or_else(|error| panic!("read notes: {error}"));
        assert_eq!(disk, modified, "worktree edits must remain untouched");
        assert_eq!(
            must(list_branches(&repo)).current_branch(),
            Some(main_branch.as_str())
        );
    }
}

#[test]
fn checkout_remote_branch_uses_full_ref_and_tracks_local_branch() {
    let remote = AuxDir::new("remote");
    remote.init_bare_remote();

    let temp = TempRepository::new();
    temp.write("base.txt", b"base\n");
    commit_all(&temp);
    let main_branch = String::from_utf8_lossy(&temp.git_checked(&["branch", "--show-current"]))
        .trim()
        .to_owned();
    let url = remote.0.to_string_lossy().into_owned();
    temp.git_checked(&["remote", "add", "origin", &url]);
    temp.git_checked(&["push", "-u", "origin", &main_branch]);

    temp.git_checked(&["checkout", "-q", "-b", "topic/demo"]);
    temp.write("topic.txt", b"demo\n");
    temp.git_checked(&["add", "topic.txt"]);
    temp.git_checked(&["commit", "-q", "-m", "topic"]);
    temp.git_checked(&["push", "-u", "origin", "topic/demo"]);
    temp.git_checked(&["switch", "-q", "--no-guess", &main_branch]);
    temp.git_checked(&["branch", "-D", "topic/demo"]);

    let repo = must(GitCliRepo::open(&temp.root));
    must(checkout_branch(&repo, "refs/remotes/origin/topic/demo"));
    assert_eq!(
        must(list_branches(&repo)).current_branch(),
        Some("topic/demo")
    );
}

#[test]
fn post_commit_symbolic_head_drift_pauses_auto_push() {
    let temp = TempRepository::new();
    temp.write("file.txt", b"v1\n");
    commit_all(&temp);
    temp.git_checked(&["branch", "other"]);

    write_hook(
        &temp,
        "post-commit",
        b"#!/bin/sh\ngit symbolic-ref HEAD refs/heads/other\n",
    );

    let repo = must(GitCliRepo::open(&temp.root));
    temp.write("file.txt", b"v2\n");
    must(stage_whole_files(&repo, &["file.txt"]));

    let preflight = must(capture_commit_preflight(&repo));
    let result = must(commit_checked_with_hooks(
        &repo,
        &preflight,
        "feat: drift ref",
        CommitMode::Create,
        true,
    ));
    assert!(result.head_ref_drifted());
    assert!(!result.auto_push_allowed());
    assert!(
        result
            .warning()
            .is_some_and(|text| text.contains("symbolic HEAD"))
    );
    assert_eq!(result.symbolic_ref(), Some("refs/heads/other"));
}

#[test]
fn post_commit_parent_ancestry_drift_pauses_auto_push() {
    let temp = TempRepository::new();
    temp.write("file.txt", b"v1\n");
    commit_all(&temp);

    write_hook(
        &temp,
        "post-commit",
        b"#!/bin/sh\nif [ ! -f .git/hook_ran ]; then\n  touch .git/hook_ran\n  echo extra > extra.txt\n  git add extra.txt\n  git commit -q -m extra\nfi\n",
    );

    let repo = must(GitCliRepo::open(&temp.root));
    temp.write("file.txt", b"v2\n");
    must(stage_whole_files(&repo, &["file.txt"]));

    let preflight = must(capture_commit_preflight(&repo));
    let result = must(commit_checked_with_hooks(
        &repo,
        &preflight,
        "feat: drift parent",
        CommitMode::Create,
        true,
    ));
    assert!(result.parent_drifted());
    assert!(!result.auto_push_allowed());
    assert!(
        result
            .warning()
            .is_some_and(|text| text.contains("parent ancestry"))
    );
}

#[test]
fn reviewed_commit_view_retries_and_converges_on_mid_capture_index_change() {
    let temp = TempRepository::new();
    temp.write("a.txt", b"a1\n");
    commit_all(&temp);

    let repo = must(GitCliRepo::open(&temp.root));
    temp.write("a.txt", b"a2\n");
    must(stage_whole_files(&repo, &["a.txt"]));

    // Capture the expected tree OID only after the concurrent `git add b.txt` completes.
    let mut attempts = 0usize;
    let view = must(commit::capture_reviewed_commit_view_with_hook(
        &repo,
        3,
        |attempt| {
            attempts = attempts.saturating_add(1);
            if attempt == 0 {
                temp.write("b.txt", b"b1\n");
                temp.git_checked(&["add", "b.txt"]);
            }
        },
    ));
    let expected_tree = String::from_utf8_lossy(&temp.git_checked(&["write-tree"]))
        .trim()
        .to_owned();

    assert_eq!(attempts, 2, "capture must retry once after attempt 0 drift");
    assert_eq!(view.preflight().reviewed_tree_oid().as_str(), expected_tree);
    assert_eq!(view.preflight().staged_file_count(), 2);
    assert!(
        view.entries().iter().any(|entry| entry.path() == "a.txt")
            && view.entries().iter().any(|entry| entry.path() == "b.txt"),
        "converged entries must include the newly staged file alongside its matching preflight"
    );
    assert_eq!(
        view.folder_summaries()[""].state(),
        StageCheckState::FullyStaged
    );
}

#[test]
fn reviewed_commit_view_errors_when_index_remains_unstable() {
    let temp = TempRepository::new();
    temp.write("a.txt", b"v0\n");
    commit_all(&temp);

    let repo = must(GitCliRepo::open(&temp.root));
    let mut attempts = 0usize;
    let result = commit::capture_reviewed_commit_view_with_hook(&repo, 3, |attempt| {
        attempts = attempts.saturating_add(1);
        let rel = format!("churn-{attempt}.txt");
        temp.write(&rel, format!("payload-{attempt}\n").as_bytes());
        temp.git_checked(&["add", &rel]);
    });

    assert_eq!(
        attempts, 4,
        "capture must run initial attempt plus 3 retries"
    );
    assert!(
        matches!(result, Err(GitError::CommandFailed { .. })),
        "unstable mid-capture repository must return Err, got {result:?}"
    );
}

#[test]
fn post_commit_same_tree_amend_with_rewritten_message_pauses_auto_push() {
    let temp = TempRepository::new();
    temp.write("file.txt", b"v1\n");
    commit_all(&temp);

    write_hook(
        &temp,
        "post-commit",
        b"#!/bin/sh\nif [ ! -f .git/hook_ran ]; then\n  touch .git/hook_ran\n  git commit --amend -m \"rewritten\" --no-verify -q\nfi\n",
    );

    let repo = must(GitCliRepo::open(&temp.root));
    temp.write("file.txt", b"v2\n");
    must(stage_whole_files(&repo, &["file.txt"]));

    let preflight = must(capture_commit_preflight(&repo));
    assert!(preflight.reflog_enabled());
    assert!(preflight.reflog_count().is_some_and(|count| count >= 1));

    let result = must(commit_checked_with_hooks(
        &repo,
        &preflight,
        "feat: original message",
        CommitMode::Create,
        true,
    ));
    // Same tree, same parents, same symbolic branch — only reflog count and message prove drift.
    assert!(!result.tree_modified_by_hook());
    assert!(!result.head_ref_drifted());
    assert!(!result.parent_drifted());
    assert!(result.reflog_drifted());
    assert!(result.message_drifted());
    assert!(!result.auto_push_allowed());
    assert!(
        result
            .warning()
            .is_some_and(|text| text.contains("reflog depth") && text.contains("commit message")),
        "unexpected warning: {:?}",
        result.warning()
    );
}

#[test]
fn post_commit_same_tree_same_message_amend_detected_by_reflog() {
    let temp = TempRepository::new();
    temp.write("file.txt", b"v1\n");
    commit_all(&temp);

    write_hook(
        &temp,
        "post-commit",
        b"#!/bin/sh\nif [ ! -f .git/hook_ran ]; then\n  touch .git/hook_ran\n  git commit --amend --no-edit --no-verify -q\nfi\n",
    );

    let repo = must(GitCliRepo::open(&temp.root));
    temp.write("file.txt", b"v2\n");
    must(stage_whole_files(&repo, &["file.txt"]));

    let preflight = must(capture_commit_preflight(&repo));
    let result = must(commit_checked_with_hooks(
        &repo,
        &preflight,
        "feat: exact",
        CommitMode::Create,
        true,
    ));
    assert!(!result.tree_modified_by_hook());
    assert!(!result.head_ref_drifted());
    assert!(!result.parent_drifted());
    assert!(result.reflog_drifted());
    assert!(!result.message_drifted());
    assert!(!result.auto_push_allowed());
}

#[test]
fn reflog_enabled_clean_commit_allows_auto_push() {
    let temp = TempRepository::new();
    temp.write("file.txt", b"v1\n");
    commit_all(&temp);

    let repo = must(GitCliRepo::open(&temp.root));
    temp.write("file.txt", b"v2\n");
    must(stage_whole_files(&repo, &["file.txt"]));

    let preflight = must(capture_commit_preflight(&repo));
    assert!(preflight.reflog_enabled());
    assert!(preflight.reflog_count().is_some_and(|count| count >= 1));

    let result = must(commit_checked(&repo, &preflight, "feat: clean", false));
    assert!(!result.tree_modified_by_hook());
    assert!(!result.head_ref_drifted());
    assert!(!result.parent_drifted());
    assert!(!result.reflog_drifted());
    assert!(!result.message_drifted());
    assert!(result.auto_push_allowed());
    assert!(result.warning().is_none());
}

#[test]
fn reflog_disabled_pauses_auto_push_and_still_detects_message_drift() {
    let temp = TempRepository::new();
    temp.git_checked(&["config", "core.logAllRefUpdates", "false"]);
    temp.write("file.txt", b"v1\n");
    commit_all(&temp);

    let repo = must(GitCliRepo::open(&temp.root));
    temp.write("file.txt", b"v2\n");
    must(stage_whole_files(&repo, &["file.txt"]));
    let clean_preflight = must(capture_commit_preflight(&repo));
    assert!(!clean_preflight.reflog_enabled());
    assert_eq!(clean_preflight.reflog_count(), None);
    let clean_result = must(commit_checked(
        &repo,
        &clean_preflight,
        "feat: clean",
        false,
    ));
    // Local commit succeeded with matching tree, branch, parents, and message,
    // yet auto-push must pause because disabled reflog cannot prove commit identity.
    assert_eq!(must(repo.head_oid()).as_ref(), Some(clean_result.oid()));
    assert!(!clean_result.tree_modified_by_hook());
    assert!(!clean_result.head_ref_drifted());
    assert!(!clean_result.parent_drifted());
    assert!(clean_result.reflog_drifted());
    assert!(!clean_result.message_drifted());
    assert!(!clean_result.auto_push_allowed());
    assert!(
        clean_result.warning().is_some_and(|text| {
            text.contains("reflog recording is disabled or unavailable")
                && text.contains("auto-push paused")
        }),
        "unexpected warning: {:?}",
        clean_result.warning()
    );

    write_hook(
        &temp,
        "post-commit",
        b"#!/bin/sh\nif [ ! -f .git/hook_ran ]; then\n  touch .git/hook_ran\n  git commit --amend -m \"rewritten\" --no-verify -q\nfi\n",
    );
    temp.write("file.txt", b"v3\n");
    must(stage_whole_files(&repo, &["file.txt"]));
    let drift_preflight = must(capture_commit_preflight(&repo));
    let drift_result = must(commit_checked_with_hooks(
        &repo,
        &drift_preflight,
        "feat: original",
        CommitMode::Create,
        true,
    ));
    assert!(drift_result.reflog_drifted());
    assert!(drift_result.message_drifted());
    assert!(!drift_result.auto_push_allowed());
}

#[test]
fn missing_preflight_reflog_count_with_post_count_one_marks_reflog_drifted() {
    // Direct unit check for P1-03: unknown pre-commit reflog count must never default to 0.
    assert!(commit::reflog_count_drifted(true, None, Some(1)));
    assert!(commit::reflog_count_drifted(true, None, None));
    assert!(commit::reflog_count_drifted(false, Some(0), Some(1)));
    assert!(commit::reflog_count_drifted(true, Some(u64::MAX), Some(0)));
    assert!(!commit::reflog_count_drifted(true, Some(0), Some(1)));

    // Unborn repository with reflog enabled yields a confirmed `Some(0)` preflight count.
    let unborn = TempRepository::new();
    unborn.write("file.txt", b"v1\n");
    let repo = must(GitCliRepo::open(&unborn.root));
    must(stage_whole_files(&repo, &["file.txt"]));

    let mut preflight = must(capture_commit_preflight(&repo));
    assert!(preflight.reflog_enabled());
    assert_eq!(preflight.reflog_count(), Some(0));

    // Simulate an unreadable preflight reflog count (`None`) followed by a real commit creating
    // reflog depth `1` (`Some(1)`): `commit_checked` must pause auto-push.
    preflight.set_reflog_count_for_test(None);
    let result = must(commit_checked(
        &repo,
        &preflight,
        "feat: missing pre-reflog",
        false,
    ));
    let post_count = String::from_utf8_lossy(&unborn.git_checked(&[
        "rev-list",
        "--walk-reflogs",
        "--count",
        "HEAD",
    ]))
    .trim()
    .to_owned();
    assert_eq!(post_count, "1");
    assert!(result.reflog_drifted());
    assert!(!result.auto_push_allowed());
    assert!(
        result.warning().is_some_and(|text| {
            text.contains("reflog recording is disabled or unavailable")
                && text.contains("auto-push paused")
        }),
        "unexpected warning: {:?}",
        result.warning()
    );
}

#[test]
fn reviewed_commit_view_does_not_rewrite_live_index_bytes() {
    let temp = TempRepository::new();
    temp.write("src/a.txt", b"v1\n");
    commit_all(&temp);

    // Stage a new blob via `update-index` so Git invalidates the `TREE` cache-tree extension.
    temp.write("src/a.txt", b"v2\n");
    let blob = String::from_utf8_lossy(&temp.git_checked(&["hash-object", "-w", "src/a.txt"]))
        .trim()
        .to_owned();
    let cacheinfo = format!("100644,{blob},src/a.txt");
    temp.git_checked(&["update-index", "--cacheinfo", &cacheinfo]);

    let repo = must(GitCliRepo::open(&temp.root));
    let before = std::fs::read(repo.index_path()).unwrap_or_else(|e| panic!("read index: {e}"));
    let view = must(commit::capture_reviewed_commit_view_with_hook(
        &repo,
        0,
        |_| {},
    ));
    let after = std::fs::read(repo.index_path()).unwrap_or_else(|e| panic!("read index: {e}"));

    assert_eq!(
        before, after,
        "read-only reviewed commit capture must never rewrite `.git/index`"
    );
    assert_eq!(view.preflight().staged_file_count(), 1);
    let expected_tree = String::from_utf8_lossy(&temp.git_checked(&["write-tree"]))
        .trim()
        .to_owned();
    assert_eq!(view.preflight().reviewed_tree_oid().as_str(), expected_tree);
}
