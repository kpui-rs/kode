// @author kongweiguang

//! Local branch checks: name validation parity, creation, preflight, stash round-trip, locks.

use super::super::checkout::checkout_error;
use super::super::stash_switch::stash_and_switch_with;
use super::super::{
    BranchNameIssue, checkout_branch, create_branch_planned, list_branches, preflight_checkout,
    stash_and_switch_branch, validate_branch_name,
};
use super::{TempGit, add_busy_worktree, open_repo, seeded_repo};

#[test]
fn validate_branch_name_matches_git_check_ref_format() {
    let repo = TempGit::new("name-parity", false);
    let candidates = [
        "main",
        "feature/x",
        "功能/测试",
        "release-1.2",
        "a_b",
        "head",
        "refs/heads/x",
        "feature//x",
        "feature/x/",
        "/x",
        "x.lock",
        "x.lock/y",
        "foo/.bar",
        "foo/bar.",
        "a..b",
        "a@{b}",
        "@",
        "HEAD",
        "-x",
        "x y",
        "x:y",
        "x~y",
        "x^y",
        "x?y",
        "x*y",
        "x[y",
        "x\\y",
        "x@y",
        "hotfix/中文-分支",
        "tag-and-branch",
        "",
    ];
    for name in candidates {
        let ours = validate_branch_name(name).is_ok();
        let theirs = repo.git_allows(&["check-ref-format", "--branch", name]);
        assert_eq!(
            ours, theirs,
            "validator diverged from git check-ref-format --branch for '{name}'"
        );
    }
    assert_eq!(validate_branch_name(""), Err(BranchNameIssue::Empty));
    assert_eq!(
        validate_branch_name("x.lock"),
        Err(BranchNameIssue::LockComponent)
    );
}

#[test]
fn create_branch_planned_handles_existing_tag_slash_cjk_and_remote_tracking() {
    let repo = seeded_repo("create-planned");
    let remote = TempGit::new("create-remote", true);
    repo.git(&["remote", "add", "origin", &remote.path_str()]);
    repo.git(&["push", "-q", "-u", "origin", "main"]);
    repo.git(&["tag", "release"]);
    repo.git(&["update-ref", "refs/remotes/origin/topic", &repo.head()]);
    let cli = open_repo(&repo.root);

    let existing_tag_name = create_branch_planned(&cli, "release", None, true)
        .unwrap_or_else(|error| panic!("tag-shared branch create failed: {error}"));
    assert!(!existing_tag_name.already_exists());
    assert_eq!(repo.current_branch(), "release");
    assert!(existing_tag_name.upstream().is_none());

    let created = create_branch_planned(&cli, "feature/功能-a", None, true)
        .unwrap_or_else(|error| panic!("slash/CJK create failed: {error}"));
    assert_eq!(created.name(), "feature/功能-a");
    assert_eq!(repo.current_branch(), "feature/功能-a");

    let again = create_branch_planned(&cli, "feature/功能-a", None, false)
        .unwrap_or_else(|error| panic!("existing branch outcome failed: {error}"));
    assert!(again.already_exists(), "existing branch must be reported");
    assert_eq!(again.name(), "feature/功能-a");

    let tracked = create_branch_planned(&cli, "topic", None, true)
        .unwrap_or_else(|error| panic!("remote tracking create failed: {error}"));
    assert_eq!(tracked.upstream(), Some("origin/topic"));
    assert_eq!(
        repo.git(&["rev-parse", "--abbrev-ref", "topic@{upstream}"]),
        "origin/topic"
    );
    assert_eq!(
        repo.git(&["branch", "--show-current"]),
        "topic",
        "tracked branch must be checked out"
    );

    let local_ref =
        create_branch_planned(&cli, "local-copy", Some("refs/remotes/origin/topic"), false)
            .unwrap_or_else(|error| panic!("explicit remote start failed: {error}"));
    assert_eq!(local_ref.upstream(), Some("origin/topic"));
    assert_eq!(repo.current_branch(), "topic");

    let invalid = create_branch_planned(&cli, "bad..name", None, false);
    assert!(invalid.is_err(), "invalid branch name must be rejected");
    assert_eq!(repo.current_branch(), "topic");
}

#[test]
fn preflight_checkout_detects_overwrite_untracked_staged_clean_and_dirty_buffers() {
    let repo = seeded_repo("preflight");
    repo.git(&["switch", "-q", "-c", "topic"]);
    repo.write("a.txt", "topic-a\n");
    repo.write("c.txt", "topic-c\n");
    repo.commit_all("topic work");
    repo.git(&["switch", "-q", "main"]);
    let cli = open_repo(&repo.root);

    let clean = preflight_checkout(&cli, "refs/heads/topic", &[])
        .unwrap_or_else(|error| panic!("clean preflight failed: {error}"));
    assert!(!clean.requires_prompt());
    assert!(clean.would_overwrite().is_empty());
    assert!(!clean.can_stash());
    assert_eq!(clean.target_name(), "topic");

    repo.write("a.txt", "dirty-a\n");
    let dirty = preflight_checkout(&cli, "refs/heads/topic", &[])
        .unwrap_or_else(|error| panic!("dirty preflight failed: {error}"));
    assert!(dirty.requires_prompt());
    assert!(dirty.would_overwrite().iter().any(|path| path == "a.txt"));
    assert!(!dirty.git_detail().is_empty());
    assert!(dirty.can_stash());
    assert_eq!(
        repo.read("a.txt"),
        "dirty-a\n",
        "preflight must be read-only"
    );
    assert_eq!(repo.head(), repo.git(&["rev-parse", "refs/heads/main"]));

    repo.git(&["checkout", "--", "a.txt"]);
    repo.write("c.txt", "untracked-c\n");
    let untracked = preflight_checkout(&cli, "refs/heads/topic", &[])
        .unwrap_or_else(|error| panic!("untracked preflight failed: {error}"));
    assert!(untracked.requires_prompt());
    assert!(
        untracked
            .would_overwrite()
            .iter()
            .any(|path| path == "c.txt")
    );
    std::fs::remove_file(repo.root.join("c.txt")).ok();

    let dirty_buffer = preflight_checkout(&cli, "refs/heads/topic", &["a.txt".to_owned()])
        .unwrap_or_else(|error| panic!("dirty-buffer preflight failed: {error}"));
    assert!(dirty_buffer.requires_prompt());
    assert_eq!(dirty_buffer.dirty_buffers(), ["a.txt"]);
    assert!(dirty_buffer.would_overwrite().is_empty());

    repo.write("b.txt", "staged-unrelated\n");
    repo.git(&["add", "b.txt"]);
    let staged = preflight_checkout(&cli, "refs/heads/topic", &[])
        .unwrap_or_else(|error| panic!("staged preflight failed: {error}"));
    assert!(
        !staged.requires_prompt(),
        "unrelated staged change must not trigger overwrite prompt: {staged:?}"
    );
}

#[test]
fn preflight_and_checkout_block_worktree_occupied_and_active_repo_op() {
    let repo = seeded_repo("occupied");
    add_busy_worktree(&repo, "busy");
    let cli = open_repo(&repo.root);
    let blocked = preflight_checkout(&cli, "refs/heads/busy", &[]);
    assert!(blocked.is_err(), "occupied branch must be rejected");
    let message = blocked.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(
        message.contains("already checked out in worktree"),
        "unexpected blocked message: {message}"
    );
    let direct = checkout_branch(&cli, "refs/heads/busy");
    assert!(direct.is_err());
    assert_eq!(repo.current_branch(), "main");

    let op_repo = seeded_repo("busy-op");
    op_repo.git(&["switch", "-q", "-c", "other"]);
    op_repo.git(&["switch", "-q", "main"]);
    std::fs::write(
        op_repo.root.join(".git/MERGE_HEAD"),
        format!("{}\n", op_repo.head()),
    )
    .unwrap_or_else(|error| panic!("write MERGE_HEAD: {error}"));
    let cli = open_repo(&op_repo.root);
    let busy = preflight_checkout(&cli, "refs/heads/other", &[]);
    assert!(busy.is_err(), "merge-in-progress checkout must be refused");
    assert!(
        busy.err()
            .map(|e| e.to_string())
            .unwrap_or_default()
            .contains("merge")
    );
    assert_eq!(op_repo.current_branch(), "main");
}

#[test]
fn stash_and_switch_keeps_stash_and_restores_on_switch_failure() {
    let repo = seeded_repo("stash-switch");
    repo.git(&["switch", "-q", "-c", "topic"]);
    repo.write("a.txt", "topic-a\n");
    repo.commit_all("topic a");
    repo.git(&["switch", "-q", "main"]);
    repo.write("a.txt", "dirty-a\n");
    repo.write("untracked.txt", "u\n");
    let cli = open_repo(&repo.root);

    let switched = stash_and_switch_branch(&cli, "refs/heads/topic", "kode smart switch")
        .unwrap_or_else(|error| panic!("stash switch failed: {error}"));
    assert_eq!(switched.stash_selector(), Some("stash@{0}"));
    assert_eq!(repo.current_branch(), "topic");
    assert_eq!(repo.read("a.txt"), "topic-a\n");
    assert!(!repo.root.join("untracked.txt").exists());
    assert_eq!(
        repo.git(&["stash", "list", "--format=%gs"]),
        "On main: kode smart switch"
    );
    assert!(
        repo.git(&["stash", "show", "-p", "--include-untracked", "stash@{0}"])
            .contains("dirty-a")
    );

    repo.write("a.txt", "dirty-restore\n");
    let head_before = repo.head();
    let failed = stash_and_switch_with(&cli, "refs/heads/main", "restore me", |_, _| {
        Err(checkout_error("simulated switch failure"))
    });
    assert!(failed.is_err());
    let message = failed.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(
        message.contains("restored from stash"),
        "failure must explain stash restoration: {message}"
    );
    assert_eq!(repo.head(), head_before, "failed switch must not move HEAD");
    assert_eq!(repo.read("a.txt"), "dirty-restore\n");
    assert_eq!(
        repo.git(&["stash", "list", "--format=%gs"]),
        "On main: kode smart switch",
        "failed switch must pop only its own temporary stash"
    );

    repo.git(&["checkout", "--", "a.txt"]);
    let occupied = {
        let other = seeded_repo("stash-occupied-target");
        add_busy_worktree(&other, "busy");
        let cli2 = open_repo(&other.root);
        stash_and_switch_branch(&cli2, "refs/heads/busy", "blocked")
    };
    assert!(occupied.is_err());
}

#[test]
fn detached_head_unborn_repo_index_lock_and_tag_name_edges() {
    let empty = TempGit::new("empty-repo", false);
    let cli = open_repo(&empty.root);
    let listed = list_branches(&cli).unwrap_or_else(|error| panic!("list empty: {error}"));
    assert!(listed.local().is_empty());
    assert!(listed.current_branch().is_some());
    let created = create_branch_planned(&cli, "trunk", None, true)
        .unwrap_or_else(|error| panic!("create on unborn repo failed: {error}"));
    assert_eq!(created.name(), "trunk");
    assert!(
        created.oid().is_none(),
        "unborn branch has no commit OID yet"
    );
    assert_eq!(empty.current_branch(), "trunk");
    let second = create_branch_planned(&cli, "next", None, false);
    assert!(
        second.is_err(),
        "branch creation from HEAD requires an existing commit"
    );

    let repo = seeded_repo("locks-detached");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.git(&["switch", "-q", "main"]);
    std::fs::write(repo.root.join(".git/index.lock"), "busy").ok();
    let locked = checkout_branch(&open_repo(&repo.root), "refs/heads/other");
    assert!(locked.is_err());
    assert!(
        locked
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
            .contains("index.lock"),
        "index.lock stderr must be preserved"
    );
    assert_eq!(repo.current_branch(), "main");
    std::fs::remove_file(repo.root.join(".git/index.lock")).ok();

    repo.git(&["checkout", "-q", "--detach", "HEAD"]);
    let cli = open_repo(&repo.root);
    let detached = list_branches(&cli).unwrap_or_else(|error| panic!("list detached: {error}"));
    assert!(detached.current_branch().is_none());
    assert!(detached.detached_head_oid().is_some());
    assert!(checkout_branch(&cli, "refs/heads/other").is_ok());
    assert_eq!(repo.current_branch(), "other");
}
