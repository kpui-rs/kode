// @author kongweiguang

//! Real temporary Git repository tests for Wave 5 WP-G2 commit, push, update, and branch flows.

#[path = "e8_parity_tests.rs"]
mod e8_parity_tests;

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::git::tests_support::{TempRepository, commit_all, must};
use crate::git::{GitCliRepo, GitError};

use super::*;

static NEXT_AUX_ID: AtomicU64 = AtomicU64::new(1);

/// Creates a disposable directory path for bare remotes or linked worktrees.
struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_AUX_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-g2-{prefix}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("create temp dir {}: {error}", path.display()));
        Self(path)
    }

    fn init_bare_remote(&self) {
        let output = Command::new("git")
            .current_dir(&self.0)
            .args(["init", "--bare", "--quiet"])
            .output()
            .unwrap_or_else(|error| panic!("init bare remote: {error}"));
        assert!(
            output.status.success(),
            "git init --bare failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Counts total commits reachable from `HEAD` in a test repository.
fn commit_count(repo: &TempRepository) -> usize {
    let out = repo.git_checked(&["rev-list", "--count", "HEAD"]);
    String::from_utf8_lossy(&out)
        .trim()
        .parse()
        .unwrap_or_else(|error| panic!("parse commit count: {error}"))
}

#[test]
fn tri_state_and_collapsed_folder_aggregation_are_exact() {
    let temp = TempRepository::new();
    temp.write("src/a.rs", b"a1\n");
    temp.write("src/sub/b.rs", b"b1\n");
    temp.write("src/sub/c.rs", b"c1\n");
    temp.write("top.txt", b"t1\n");
    commit_all(&temp);

    // a.rs: fully staged; b.rs: partially staged; c.rs: unstaged; top.txt: untracked not yet.
    temp.write("src/a.rs", b"a2\n");
    let repo = must(GitCliRepo::open(&temp.root));
    must(stage_whole_files(&repo, &["src/a.rs"]));

    temp.write("src/sub/b.rs", b"b2\n");
    must(stage_whole_files(&repo, &["src/sub/b.rs"]));
    temp.write("src/sub/b.rs", b"b3\n");

    temp.write("src/sub/c.rs", b"c2\n");
    temp.write("notes/[literal].txt", b"glob-like\n");

    let entries = build_change_entries(must(repo.status()).entries());
    let state_of = |path: &str| {
        entries
            .iter()
            .find(|entry| entry.path() == path)
            .map(ChangeTreeEntry::stage_state)
    };
    assert_eq!(state_of("src/a.rs"), Some(StageCheckState::FullyStaged));
    assert_eq!(
        state_of("src/sub/b.rs"),
        Some(StageCheckState::PartiallyStaged)
    );
    assert_eq!(state_of("src/sub/c.rs"), Some(StageCheckState::Unstaged));
    assert_eq!(
        state_of("notes/[literal].txt"),
        Some(StageCheckState::Unstaged)
    );

    // Aggregation covers every ancestor regardless of UI folder collapse state.
    let folders = aggregate_folder_states(&entries);
    assert_eq!(folders["src/sub"].state(), StageCheckState::PartiallyStaged);
    assert_eq!(folders["src/sub"].total(), 2);
    assert_eq!(folders["src"].state(), StageCheckState::PartiallyStaged);
    assert_eq!(folders["src"].total(), 3);
    assert_eq!(folders["notes"].state(), StageCheckState::Unstaged);
    assert_eq!(folders[""].total(), 4);

    // Stage literal bracket filename safely via GIT_LITERAL_PATHSPECS=1.
    must(stage_whole_files(&repo, &["notes/[literal].txt"]));
    let entries_after = build_change_entries(must(repo.status()).entries());
    let folders_after = aggregate_folder_states(&entries_after);
    assert_eq!(folders_after["notes"].state(), StageCheckState::FullyStaged);

    // Folder bulk stage transitions src/sub (both b.rs and c.rs) to FullyStaged.
    let staged = must(stage_folder(&repo, "src/sub", &entries_after));
    assert_eq!(staged, 2);
    let entries_src_staged = build_change_entries(must(repo.status()).entries());
    let folders_src_staged = aggregate_folder_states(&entries_src_staged);
    assert_eq!(
        folders_src_staged["src"].state(),
        StageCheckState::FullyStaged
    );

    // Unstage whole src folder cleanly restores Unstaged.
    let unstaged = must(unstage_folder(&repo, "src", &entries_src_staged));
    assert_eq!(unstaged, 3);
    let entries_reset = build_change_entries(must(repo.status()).entries());
    let folders_reset = aggregate_folder_states(&entries_reset);
    assert_eq!(folders_reset["src"].state(), StageCheckState::Unstaged);
}

#[test]
fn conflict_state_propagates_to_parent_and_is_skipped_by_folder_stage() {
    let temp = TempRepository::new();
    temp.write("pkg/conflict.txt", b"base\n");
    temp.write("pkg/clean.txt", b"base\n");
    commit_all(&temp);

    let main_branch = String::from_utf8_lossy(&temp.git_checked(&["branch", "--show-current"]))
        .trim()
        .to_owned();
    temp.git_checked(&["checkout", "-q", "-b", "side"]);
    temp.write("pkg/conflict.txt", b"side\n");
    temp.git_checked(&["commit", "-qam", "side"]);

    temp.git_checked(&["checkout", "-q", &main_branch]);
    temp.write("pkg/conflict.txt", b"main\n");
    temp.git_checked(&["commit", "-qam", "main"]);
    let merge = temp.git(&["merge", "--no-commit", "side"]);
    assert!(!merge.status.success());

    temp.write("pkg/clean.txt", b"dirty\n");
    let repo = must(GitCliRepo::open(&temp.root));
    assert_eq!(detect_repo_op_state(&repo), RepoOpState::Merge);

    let entries = build_change_entries(must(repo.status()).entries());
    let folders = aggregate_folder_states(&entries);
    assert_eq!(folders["pkg"].state(), StageCheckState::Conflict);
    assert_eq!(folders["pkg"].conflicts(), 1);

    // Bulk staging skips conflicted entries and only stages clean.txt.
    let staged = must(stage_folder(&repo, "pkg", &entries));
    assert_eq!(staged, 1);
    let entries_after = build_change_entries(must(repo.status()).entries());
    let conflict = entries_after
        .iter()
        .find(|entry| entry.path() == "pkg/conflict.txt");
    assert_eq!(
        conflict.map(ChangeTreeEntry::stage_state),
        Some(StageCheckState::Conflict)
    );
    let clean = entries_after
        .iter()
        .find(|entry| entry.path() == "pkg/clean.txt");
    assert_eq!(
        clean.map(ChangeTreeEntry::stage_state),
        Some(StageCheckState::FullyStaged)
    );

    // Branch checkout is refused while merge is in progress.
    let err = checkout_branch(&repo, "side").expect_err("checkout must fail during merge");
    assert!(
        err.to_string().contains("merge"),
        "unexpected checkout error: {err}"
    );
}

#[test]
fn preflight_amend_and_stale_index_rejection() {
    let temp = TempRepository::new();
    temp.write("file.txt", b"v1\n");
    commit_all(&temp);

    let repo = must(GitCliRepo::open(&temp.root));
    temp.write("file.txt", b"v2\n");
    must(stage_whole_files(&repo, &["file.txt"]));

    let stale_preflight = must(capture_commit_preflight(&repo));
    temp.write("file.txt", b"v3\n");
    must(stage_whole_files(&repo, &["file.txt"]));
    assert!(
        commit_checked(&repo, &stale_preflight, "should fail", false).is_err(),
        "stale preflight must be rejected"
    );

    let fresh_preflight = must(capture_commit_preflight(&repo));
    let committed = must(commit_checked(&repo, &fresh_preflight, "feat: v3", false));
    assert!(!committed.tree_modified_by_hook());
    assert!(committed.auto_push_allowed());
    assert!(!committed.amended());

    // Amend updates HEAD without increasing commit count.
    let before_amend = commit_count(&temp);
    let amend_preflight = must(capture_commit_preflight(&repo));
    let amended = must(commit_checked(
        &repo,
        &amend_preflight,
        "feat: v3 amended",
        true,
    ));
    assert!(amended.amended());
    assert_ne!(amended.oid(), committed.oid());
    assert_eq!(commit_count(&temp), before_amend);
    assert!(!amended.tree_modified_by_hook());
}

#[test]
fn hook_modified_tree_pauses_auto_push() {
    let temp = TempRepository::new();
    temp.write("app.txt", b"initial\n");
    commit_all(&temp);

    let hook_path = temp.root.join(".git").join("hooks").join("pre-commit");
    std::fs::write(
        &hook_path,
        b"#!/bin/sh\necho hook-generated > generated.txt\ngit add generated.txt\n",
    )
    .unwrap_or_else(|error| panic!("write hook: {error}"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&hook_path, perms)
            .unwrap_or_else(|error| panic!("chmod hook: {error}"));
    }

    let repo = must(GitCliRepo::open(&temp.root));
    temp.write("app.txt", b"changed\n");
    must(stage_whole_files(&repo, &["app.txt"]));

    let preflight = must(capture_commit_preflight(&repo));
    let result = must(commit_checked_with_hooks(
        &repo,
        &preflight,
        "feat: trigger hook",
        CommitMode::Create,
        true,
    ));
    assert!(result.tree_modified_by_hook());
    assert!(!result.auto_push_allowed());
    assert!(result.warning().is_some());
    assert_ne!(result.tree_oid(), result.expected_tree_oid());
}

#[test]
fn oid_bound_push_retry_never_double_commits_and_never_force_pushes() {
    let remote_dir = TempDir::new("remote");
    remote_dir.init_bare_remote();

    let temp = TempRepository::new();
    temp.write("lib.rs", b"pub fn one() {}\n");
    commit_all(&temp);
    let branch = String::from_utf8_lossy(&temp.git_checked(&["branch", "--show-current"]))
        .trim()
        .to_owned();
    let remote_url = remote_dir.0.to_string_lossy().into_owned();
    temp.git_checked(&["remote", "add", "origin", &remote_url]);
    temp.git_checked(&["push", "-u", "origin", &branch]);

    let repo = must(GitCliRepo::open(&temp.root));
    temp.write("lib.rs", b"pub fn two() {}\n");
    must(stage_whole_files(&repo, &["lib.rs"]));
    let preflight = must(capture_commit_preflight(&repo));
    let committed = must(commit_checked(&repo, &preflight, "feat: two", false));
    let expected_commits = commit_count(&temp);

    // First push fails against a missing remote name; retry binds to the exact same OID.
    let failed = must(push_commit_oid(
        &repo,
        committed.oid(),
        "missing-remote",
        &branch,
    ));
    assert!(matches!(failed, PushOutcome::Failed { .. }));
    assert_eq!(commit_count(&temp), expected_commits);

    let retried = must(push_commit_oid(&repo, committed.oid(), "origin", &branch));
    assert!(matches!(retried, PushOutcome::Pushed { .. }));
    assert_eq!(retried.oid(), committed.oid());
    assert_eq!(commit_count(&temp), expected_commits);

    // Create a divergent commit in a second clone and push it so our next push is rejected.
    let other_dir = TempDir::new("other");
    let clone_out = Command::new("git")
        .args([
            "clone",
            "--quiet",
            &remote_url,
            &other_dir.0.to_string_lossy(),
        ])
        .output()
        .unwrap_or_else(|error| panic!("clone: {error}"));
    assert!(clone_out.status.success());
    let run_other = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&other_dir.0)
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("other git {args:?}: {error}"));
        assert!(
            out.status.success(),
            "other git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run_other(&["config", "user.name", "Other"]);
    run_other(&["config", "user.email", "other@example.invalid"]);
    std::fs::write(other_dir.0.join("remote.txt"), b"from-other\n")
        .unwrap_or_else(|error| panic!("write other file: {error}"));
    run_other(&["add", "remote.txt"]);
    run_other(&["commit", "--quiet", "-m", "remote commit"]);
    run_other(&["push", "--quiet", "origin", &branch]);

    // Local divergent commit cannot fast-forward pull and push is rejected without force.
    temp.write("local.txt", b"from-local\n");
    must(stage_whole_files(&repo, &["local.txt"]));
    let div_preflight = must(capture_commit_preflight(&repo));
    let div_commit = must(commit_checked(
        &repo,
        &div_preflight,
        "local diverge",
        false,
    ));

    let rejected = must(push_commit_oid(&repo, div_commit.oid(), "origin", &branch));
    assert!(
        matches!(rejected, PushOutcome::Rejected { .. }),
        "expected Rejected, got {rejected:?}"
    );

    let update = must(update_project(&repo));
    assert!(
        matches!(update, UpdateOutcome::Diverged { .. }),
        "expected Diverged, got {update:?}"
    );
}

#[test]
fn update_project_reports_no_upstream_up_to_date_and_fast_forward() {
    let temp = TempRepository::new();
    temp.write("a.txt", b"1\n");
    commit_all(&temp);
    let branch = String::from_utf8_lossy(&temp.git_checked(&["branch", "--show-current"]))
        .trim()
        .to_owned();
    let repo = must(GitCliRepo::open(&temp.root));
    assert!(matches!(
        must(update_project(&repo)),
        UpdateOutcome::NoUpstream { .. }
    ));

    let remote_dir = TempDir::new("ff-remote");
    remote_dir.init_bare_remote();
    let remote_url = remote_dir.0.to_string_lossy().into_owned();
    temp.git_checked(&["remote", "add", "origin", &remote_url]);
    temp.git_checked(&["push", "-u", "origin", &branch]);
    assert!(matches!(
        must(update_project(&repo)),
        UpdateOutcome::AlreadyUpToDate
    ));

    let other_dir = TempDir::new("ff-other");
    let clone_out = Command::new("git")
        .args([
            "clone",
            "--quiet",
            &remote_url,
            &other_dir.0.to_string_lossy(),
        ])
        .output()
        .unwrap_or_else(|error| panic!("clone: {error}"));
    assert!(clone_out.status.success());
    let run_other = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&other_dir.0)
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("other git {args:?}: {error}"));
        assert!(out.status.success());
    };
    run_other(&["config", "user.name", "FF"]);
    run_other(&["config", "user.email", "ff@example.invalid"]);
    std::fs::write(other_dir.0.join("b.txt"), b"2\n")
        .unwrap_or_else(|error| panic!("write b.txt: {error}"));
    run_other(&["add", "b.txt"]);
    run_other(&["commit", "--quiet", "-m", "ff"]);
    run_other(&["push", "--quiet", "origin", &branch]);

    assert!(matches!(
        must(update_project(&repo)),
        UpdateOutcome::FastForwarded { .. }
    ));
}

#[test]
fn branch_list_create_checkout_and_worktree_occupation() {
    let temp = TempRepository::new();
    temp.write("init.txt", b"ok\n");
    commit_all(&temp);
    let main_branch = String::from_utf8_lossy(&temp.git_checked(&["branch", "--show-current"]))
        .trim()
        .to_owned();
    let repo = must(GitCliRepo::open(&temp.root));

    must(create_branch(&repo, "feature/a", None, true));
    let listed = must(list_branches(&repo));
    assert_eq!(listed.current_branch(), Some("feature/a"));
    assert!(
        listed
            .local()
            .iter()
            .any(|b| b.name() == "feature/a" && b.is_current())
    );
    assert!(
        listed
            .local()
            .iter()
            .any(|b| b.name() == main_branch && !b.is_current())
    );

    // Create a linked worktree holding `wt-branch`.
    let wt_dir = TempDir::new("linked-wt");
    let wt_path = wt_dir.0.join("wt");
    temp.git_checked(&[
        "worktree",
        "add",
        "-b",
        "wt-branch",
        &wt_path.to_string_lossy(),
        &main_branch,
    ]);

    let listed_wt = must(list_branches(&repo));
    let wt_entry = listed_wt
        .local()
        .iter()
        .find(|b| b.name() == "wt-branch")
        .unwrap_or_else(|| panic!("wt-branch missing"));
    assert!(wt_entry.occupied_by_other_worktree());

    let err = checkout_branch(&repo, "wt-branch");
    assert!(
        matches!(err, Err(GitError::CommandFailed { .. })),
        "expected worktree-occupation refusal, got {err:?}"
    );

    // Switching back to main succeeds.
    must(checkout_branch(&repo, &main_branch));
    assert_eq!(
        must(list_branches(&repo)).current_branch(),
        Some(main_branch.as_str())
    );
}
