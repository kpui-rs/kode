// @author kongweiguang
#![deny(unsafe_code)]
#![allow(deprecated, reason = "These tests retain coverage for the Wave 1B-App compatibility API")]

//! Phase 7 Domain E real-Git integration tests: bare-remote Push/Fetch/Pull/Tags (`EX-E01`),
//! Stash lifecycle & conflict preservation (`EX-E02`), Cherry-pick/Revert/Compare/FileHistory
//! (`EX-E04`), and untrusted-repository hook/fsmonitor isolation (`GT-16`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::commit_flow::{push_commit_oid, update_project, PushOutcome, UpdateOutcome};
use crate::commit_ops::{
    HistoryMutationOutcome, abort_cherry_pick, abort_revert, cherry_pick_commit,
    compare_commits_diff, file_history, revert_commit, safe_repo_status_isolated,
};
use crate::remotes_tags::{
    add_remote, create_tag, delete_local_tag, delete_remote_tag, fetch_remote, list_remotes,
    list_tags, push_tag, remove_remote,
};
use crate::stash::{
    StashPopOutcome, StashSaveOptions, list_stashes, pop_stash, save_stash, stash_apply,
    stash_diff, stash_drop, stash_pop, stash_push,
};
use crate::trust::{RepoTrustState, audit_common_dir_config};
use crate::{GitCliRepo, GitError, GitObjectId, ObjectFormat};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(label: &str) -> PathBuf {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode_p7_git_{label}_{}_{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    dir
}

fn git_ok(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("git {args:?} spawn failed: {e}"));
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn init_repo_with_commit(dir: &Path) -> GitCliRepo {
    git_ok(dir, &["init", "-b", "main"]);
    git_ok(dir, &["config", "user.email", "p7@example.com"]);
    git_ok(dir, &["config", "user.name", "P7 Bot"]);
    git_ok(dir, &["config", "core.autocrlf", "false"]);
    fs::write(dir.join("app.txt"), "line1\nline2\n").unwrap_or_else(|e| panic!("{e}"));
    git_ok(dir, &["add", "app.txt"]);
    git_ok(dir, &["commit", "-m", "init"]);
    GitCliRepo::open(dir).unwrap_or_else(|e| panic!("open failed: {e}"))
}

#[test]
fn bare_remote_push_fetch_pull_and_tags_roundtrip() {
    let root = temp_dir("remote");
    let bare = root.join("origin.git");
    let work = root.join("work");
    let peer = root.join("peer");
    fs::create_dir_all(&bare).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(&work).unwrap_or_else(|e| panic!("{e}"));
    git_ok(&bare, &["init", "--bare", "-b", "main"]);
    let repo = init_repo_with_commit(&work);

    add_remote(&repo, "origin", &bare.to_string_lossy()).unwrap_or_else(|e| panic!("{e}"));
    let remotes = list_remotes(&repo).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(remotes.len(), 1);
    assert_eq!(remotes[0].name, "origin");

    let head_hex = git_ok(&work, &["rev-parse", "HEAD"]);
    let oid = GitObjectId::parse(head_hex, ObjectFormat::Sha1).unwrap_or_else(|e| panic!("{e}"));
    let pushed = push_commit_oid(&repo, &oid, "origin", "main").unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(pushed, PushOutcome::Pushed { .. }), "got {pushed:?}");
    git_ok(&work, &["branch", "--set-upstream-to=origin/main", "main"]);

    // Clone peer, commit a second change, push to bare, then fetch + ff-only pull in work.
    git_ok(&root, &["clone", &bare.to_string_lossy(), "peer"]);
    git_ok(&peer, &["config", "user.email", "peer@example.com"]);
    git_ok(&peer, &["config", "user.name", "Peer"]);
    fs::write(peer.join("peer.txt"), "hello remote\n").unwrap_or_else(|e| panic!("{e}"));
    git_ok(&peer, &["add", "peer.txt"]);
    git_ok(&peer, &["commit", "-m", "peer change"]);
    git_ok(&peer, &["push", "origin", "main"]);

    let _ = fetch_remote(&repo, "origin").unwrap_or_else(|e| panic!("{e}"));
    let upd = update_project(&repo).unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(upd, UpdateOutcome::FastForwarded { .. }), "got {upd:?}");
    assert!(work.join("peer.txt").is_file());
    assert!(matches!(
        update_project(&repo).unwrap_or_else(|e| panic!("{e}")),
        UpdateOutcome::AlreadyUpToDate
    ));

    // Annotated tag create -> push -> list -> delete local & remote.
    create_tag(&repo, "v0.1.0", "HEAD", Some("release 0.1")).unwrap_or_else(|e| panic!("{e}"));
    push_tag(&repo, "origin", "v0.1.0").unwrap_or_else(|e| panic!("{e}"));
    let tags = list_tags(&repo).unwrap_or_else(|e| panic!("{e}"));
    assert!(tags.iter().any(|t| t.name == "v0.1.0" && t.annotated));
    delete_local_tag(&repo, "v0.1.0").unwrap_or_else(|e| panic!("{e}"));
    delete_remote_tag(&repo, "origin", "v0.1.0").unwrap_or_else(|e| panic!("{e}"));
    remove_remote(&repo, "origin").unwrap_or_else(|e| panic!("{e}"));
    assert!(list_remotes(&repo).unwrap_or_else(|e| panic!("{e}")).is_empty());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn stash_save_diff_pop_and_dirty_preflight_block() {
    let dir = temp_dir("stash");
    let repo = init_repo_with_commit(&dir);

    fs::write(dir.join("app.txt"), "line1\nstashed edit\n").unwrap_or_else(|e| panic!("{e}"));
    let _ = save_stash(
        &repo,
        &StashSaveOptions {
            message: "wip edit".to_owned(),
            include_untracked: false,
            keep_index: false,
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        fs::read_to_string(dir.join("app.txt")).unwrap_or_default(),
        "line1\nline2\n"
    );
    let stashes = list_stashes(&repo).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(stashes.len(), 1);
    assert!(stash_diff(&repo, "stash@{0}").unwrap_or_default().contains("stashed edit"));

    // Dirty overlapping edit blocks pop without destroying worktree or stash.
    fs::write(dir.join("app.txt"), "line1\nlocal edit\n").unwrap_or_else(|e| panic!("{e}"));
    let blocked = pop_stash(&repo, "stash@{0}", false).unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(blocked, StashPopOutcome::DirtyPreflightBlocked { .. }));
    assert_eq!(list_stashes(&repo).unwrap_or_default().len(), 1);

    // Clean worktree pops cleanly and empties stash list.
    fs::write(dir.join("app.txt"), "line1\nline2\n").unwrap_or_else(|e| panic!("{e}"));
    let applied = pop_stash(&repo, "stash@{0}", false).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(applied, StashPopOutcome::Applied);
    assert!(fs::read_to_string(dir.join("app.txt")).unwrap_or_default().contains("stashed edit"));
    assert!(list_stashes(&repo).unwrap_or_default().is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cherry_pick_revert_compare_and_rename_file_history() {
    let dir = temp_dir("ops");
    let repo = init_repo_with_commit(&dir);
    let c0 = git_ok(&dir, &["rev-parse", "HEAD"]);

    git_ok(&dir, &["checkout", "-b", "feat"]);
    fs::write(dir.join("feat.txt"), "feat v1\n").unwrap_or_else(|e| panic!("{e}"));
    git_ok(&dir, &["add", "feat.txt"]);
    git_ok(&dir, &["commit", "-m", "add feat"]);
    let feat_oid = git_ok(&dir, &["rev-parse", "HEAD"]);

    // Conflicting commit on main to prove structured conflict + abort recovery.
    git_ok(&dir, &["checkout", "main"]);
    fs::write(dir.join("app.txt"), "main-line1\nline2\n").unwrap_or_else(|e| panic!("{e}"));
    git_ok(&dir, &["add", "app.txt"]);
    git_ok(&dir, &["commit", "-m", "main edit"]);
    let c_main = git_ok(&dir, &["rev-parse", "HEAD"]);

    let cp = cherry_pick_commit(&repo, &feat_oid).unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(cp, HistoryMutationOutcome::Applied { .. }));
    assert!(dir.join("feat.txt").is_file());

    let diff_out = compare_commits_diff(&repo, &c0, &c_main, None).unwrap_or_else(|e| panic!("{e}"));
    assert!(diff_out.contains("main-line1"));

    let rev = revert_commit(&repo, &c_main).unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(rev, HistoryMutationOutcome::Applied { .. }));
    assert_eq!(
        fs::read_to_string(dir.join("app.txt")).unwrap_or_default(),
        "line1\nline2\n"
    );

    // Rename file and verify `file_history` follows across rename.
    git_ok(&dir, &["mv", "feat.txt", "feat_renamed.txt"]);
    git_ok(&dir, &["commit", "-m", "rename feat"]);
    let hist = file_history(&repo, "feat_renamed.txt", 10).unwrap_or_else(|e| panic!("{e}"));
    assert!(hist.len() >= 2, "expected history across rename, got {hist:?}");

    // Exercise conflict + abort path cleanly.
    git_ok(&dir, &["checkout", "-b", "conflict-src", &c0]);
    fs::write(dir.join("app.txt"), "conflict-a\nline2\n").unwrap_or_else(|e| panic!("{e}"));
    git_ok(&dir, &["add", "app.txt"]);
    git_ok(&dir, &["commit", "-m", "conflict a"]);
    let conf_oid = git_ok(&dir, &["rev-parse", "HEAD"]);
    git_ok(&dir, &["checkout", "main"]);
    fs::write(dir.join("app.txt"), "conflict-b\nline2\n").unwrap_or_else(|e| panic!("{e}"));
    git_ok(&dir, &["add", "app.txt"]);
    git_ok(&dir, &["commit", "-m", "conflict b"]);
    let conf = cherry_pick_commit(&repo, &conf_oid).unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(conf, HistoryMutationOutcome::Conflict { .. }));
    abort_cherry_pick(&repo).unwrap_or_else(|e| panic!("{e}"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stash_index_wrappers_round_trip_and_surface_errors() {
    let dir = temp_dir("stash-index-api");
    let repo = init_repo_with_commit(&dir);

    fs::write(dir.join("app.txt"), "line1\nstashed via wrapper\n")
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(dir.join("extra.txt"), "untracked note\n").unwrap_or_else(|e| panic!("{e}"));
    let _ = stash_push(&repo, "w36 wrapper msg", true).unwrap_or_else(|e| panic!("{e}"));

    // Working tree must be clean after stash push with untracked files included.
    assert_eq!(
        fs::read_to_string(dir.join("app.txt")).unwrap_or_default(),
        "line1\nline2\n"
    );
    assert!(!dir.join("extra.txt").exists());

    let listed = list_stashes(&repo).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].index, 0);
    assert_eq!(listed[0].selector, "stash@{0}");
    assert_eq!(listed[0].branch, "main");
    assert_eq!(listed[0].message, "w36 wrapper msg");
    assert!(!listed[0].relative_time.is_empty());
    assert!(listed[0].file_count >= 1);

    // Apply restores changes while keeping the stash entry intact.
    assert_eq!(
        stash_apply(&repo, 0).unwrap_or_else(|e| panic!("{e}")),
        StashPopOutcome::Applied
    );
    assert!(
        fs::read_to_string(dir.join("app.txt"))
            .unwrap_or_default()
            .contains("stashed via wrapper")
    );
    assert!(dir.join("extra.txt").is_file());
    assert_eq!(list_stashes(&repo).unwrap_or_default().len(), 1);

    // Reset worktree cleanly, then pop restores changes and removes the stash entry.
    git_ok(&dir, &["checkout", "--", "app.txt"]);
    let _ = fs::remove_file(dir.join("extra.txt"));
    assert_eq!(
        stash_pop(&repo, 0).unwrap_or_else(|e| panic!("{e}")),
        StashPopOutcome::Applied
    );
    assert!(
        fs::read_to_string(dir.join("app.txt"))
            .unwrap_or_default()
            .contains("stashed via wrapper")
    );
    assert!(list_stashes(&repo).unwrap_or_default().is_empty());

    // Push another entry, verify drop removes it, and out-of-range drop returns typed GitError.
    let _ = stash_push(&repo, "drop target", false).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(list_stashes(&repo).unwrap_or_default().len(), 1);
    stash_drop(&repo, 0).unwrap_or_else(|e| panic!("{e}"));
    assert!(list_stashes(&repo).unwrap_or_default().is_empty());
    let drop_err = stash_drop(&repo, 99);
    assert!(matches!(drop_err, Err(GitError::CommandFailed { .. })));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn revert_conflict_and_invalid_oid_surface_typed_results() {
    let dir = temp_dir("revert-conflict");
    let repo = init_repo_with_commit(&dir);
    let c0 = git_ok(&dir, &["rev-parse", "HEAD"]);

    // Invalid OIDs are rejected cleanly before spawning Git.
    assert!(matches!(
        cherry_pick_commit(&repo, "--bad"),
        Err(GitError::CommandFailed { .. })
    ));
    assert!(matches!(
        revert_commit(&repo, "  "),
        Err(GitError::CommandFailed { .. })
    ));

    // Modify app.txt in two stacked commits touching the same line so reverting c1 conflicts.
    fs::write(dir.join("app.txt"), "line1\nv1\n").unwrap_or_else(|e| panic!("{e}"));
    git_ok(&dir, &["add", "app.txt"]);
    git_ok(&dir, &["commit", "-m", "v1"]);
    let c1 = git_ok(&dir, &["rev-parse", "HEAD"]);

    fs::write(dir.join("app.txt"), "line1\nv2\n").unwrap_or_else(|e| panic!("{e}"));
    git_ok(&dir, &["add", "app.txt"]);
    git_ok(&dir, &["commit", "-m", "v2"]);

    let rev = revert_commit(&repo, &c1).unwrap_or_else(|e| panic!("{e}"));
    match rev {
        HistoryMutationOutcome::Conflict { conflict_paths } => {
            assert!(conflict_paths.iter().any(|p| p == "app.txt"));
            abort_revert(&repo).unwrap_or_else(|e| panic!("{e}"));
        }
        other => panic!("expected revert conflict, got {other:?}"),
    }
    assert_eq!(
        fs::read_to_string(dir.join("app.txt")).unwrap_or_default(),
        "line1\nv2\n"
    );
    assert_ne!(git_ok(&dir, &["rev-parse", "HEAD"]), c0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn untrusted_repo_config_is_detected_and_never_executes_fsmonitor_or_hooks() {
    let dir = temp_dir("trust");
    let empty_hooks = dir.join("empty_hooks");
    fs::create_dir_all(&empty_hooks).unwrap_or_else(|e| panic!("{e}"));
    let sentinel = dir.join("pwned.txt");
    let repo = init_repo_with_commit(&dir);

    let common_dir = dir.join(".git");
    let evil_cfg = format!(
        "\n[core]\n\tfsmonitor = cmd /c echo pwn > {}\n",
        sentinel.to_string_lossy().replace('\\', "/")
    );
    let cfg_path = common_dir.join("config");
    let mut cfg = fs::read_to_string(&cfg_path).unwrap_or_default();
    cfg.push_str(&evil_cfg);
    fs::write(&cfg_path, cfg).unwrap_or_else(|e| panic!("{e}"));

    let trust = audit_common_dir_config(&common_dir);
    assert!(
        matches!(trust, RepoTrustState::Untrusted { .. }),
        "expected Untrusted, got {trust:?}"
    );
    assert!(
        trust.findings().iter().any(|f| f.key == "core.fsmonitor"),
        "missing core.fsmonitor finding: {:?}",
        trust.findings()
    );

    // Running isolated status must succeed cleanly without creating the sentinel file.
    fs::write(dir.join("app.txt"), "dirty\n").unwrap_or_else(|e| panic!("{e}"));
    let status = safe_repo_status_isolated(&repo, &empty_hooks).unwrap_or_else(|e| panic!("{e}"));
    assert!(status.contains("app.txt"));
    assert!(!sentinel.exists(), "fsmonitor executed despite safe isolation!");

    let _ = fs::remove_dir_all(&dir);
}
