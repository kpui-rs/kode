// @author kongweiguang

//! B9 regression: `Commit (N)` must read the staged-entry count, not the total changed rows (A8).

use kode_git::{GitCliRepo, build_change_entries};

use super::staged_commit_count;
use crate::test_support::{TempWorkspace, run_git};

fn temp_repo(tag: &str) -> TempWorkspace {
    let repo = TempWorkspace::new(tag);
    for args in [
        &["init", "-b", "main"][..],
        &["config", "user.name", "Kode B9"],
        &["config", "user.email", "b9@kode.local"],
        &["config", "core.autocrlf", "false"],
    ] {
        run_git(repo.path(), args);
    }
    repo
}

#[test]
fn commit_button_reads_staged_entry_count_not_total_rows() {
    let repo = temp_repo("commit-staged-count");
    repo.write("staged.txt", "base\n");
    repo.write("unstaged.txt", "base\n");
    run_git(repo.path(), &["add", "-A"]);
    run_git(repo.path(), &["commit", "-m", "base"]);

    // One fully staged path, one unstaged path, one untracked path.
    repo.write("staged.txt", "staged change\n");
    run_git(repo.path(), &["add", "staged.txt"]);
    repo.write("unstaged.txt", "unstaged change\n");
    repo.write("untracked.txt", "brand new\n");

    let cli = GitCliRepo::open(repo.path()).unwrap_or_else(|e| panic!("open repo failed: {e}"));
    let snapshot = cli
        .status()
        .unwrap_or_else(|e| panic!("status failed: {e}"));
    let entries = build_change_entries(snapshot.entries());

    assert_eq!(entries.len(), 3, "three changed paths in the worktree");
    assert_eq!(
        staged_commit_count(&entries),
        1,
        "only the fully staged path is counted toward Commit (N)"
    );
}

#[test]
fn staged_commit_count_excludes_untracked_and_preserves_partial_staging() {
    // A repo with a staged-and-worktree-modified path counts once (partially staged).
    let repo = temp_repo("commit-partial");
    repo.write("both.txt", "base\n");
    run_git(repo.path(), &["add", "-A"]);
    run_git(repo.path(), &["commit", "-m", "base"]);
    repo.write("both.txt", "staged part\n");
    run_git(repo.path(), &["add", "both.txt"]);
    repo.write("both.txt", "worktree part\n");

    let cli = GitCliRepo::open(repo.path()).unwrap_or_else(|e| panic!("open repo failed: {e}"));
    let snapshot = cli
        .status()
        .unwrap_or_else(|e| panic!("status failed: {e}"));
    let entries = build_change_entries(snapshot.entries());
    assert_eq!(staged_commit_count(&entries), 1);
}
