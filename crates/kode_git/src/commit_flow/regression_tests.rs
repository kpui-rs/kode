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
    let result = must(commit_checked(&repo, &preflight, "feat: drift ref", false));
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
    let result = must(commit_checked(
        &repo,
        &preflight,
        "feat: drift parent",
        false,
    ));
    assert!(result.parent_drifted());
    assert!(!result.auto_push_allowed());
    assert!(
        result
            .warning()
            .is_some_and(|text| text.contains("parent ancestry"))
    );
}
