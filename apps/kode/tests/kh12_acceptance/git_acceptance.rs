// @author kongweiguang
#![deny(unsafe_code)]

//! Real Git hunk staging over mixed EOL data with external-index race and lock injection.

use std::process::{Command, Output};
use std::time::Instant;

use kode_buffer::DocumentRevision;
use kode_git::git::{GitCliRepo, GitError};
use kode_git::{DiffHunk, GitDiffSnapshot};

use super::{Metric, TempDir, must};

const TARGET_PATH: &str = "mixed.txt";
const DOCUMENT_REVISION: DocumentRevision = DocumentRevision::new(17);

/// Stages one mixed-EOL hunk and checks stale-race and pre-existing lock rejection.
pub(super) fn run() -> Vec<Metric> {
    vec![d10_real_git_stage_and_faults()]
}

/// Builds an isolated repository and confirms failures preserve both index and lock ownership.
fn d10_real_git_stage_and_faults() -> Metric {
    let started = Instant::now();
    let temporary = TempDir::new("d10");
    git_checked(temporary.path(), &["init", "--quiet"]);
    git_checked(temporary.path(), &["config", "core.autocrlf", "false"]);
    let original = b"head\r\nold-a\nc1\r\nc2\nc3\r\nc4\nc5\r\nc6\nc7\r\nold-b\nlast-no-eof";
    let worktree = b"head\r\nnew-a\nc1\r\nc2\nc3\r\nc4\nc5\r\nc6\nc7\r\nnew-b\nlast-no-eof";
    must(
        std::fs::write(temporary.path().join(TARGET_PATH), original),
        "write Git baseline",
    );
    git_checked(temporary.path(), &["add", "--", TARGET_PATH]);
    must(
        std::fs::write(temporary.path().join(TARGET_PATH), worktree),
        "write mixed-EOL worktree",
    );
    let repo = must(
        GitCliRepo::open(temporary.path()),
        "open temporary Git repository",
    );
    let worktree_text = std::str::from_utf8(worktree)
        .unwrap_or_else(|error| panic!("mixed-EOL test bytes were not UTF-8: {error}"));
    let expected_staged = b"head\r\nnew-a\nc1\r\nc2\nc3\r\nc4\nc5\r\nc6\nc7\r\nold-b\nlast-no-eof";

    stage_first_mixed_eol_hunk(&temporary, &repo, worktree_text, expected_staged);
    assert_external_index_race(&temporary, &repo, worktree_text, expected_staged);
    assert_held_index_lock_preserves_index(&repo, worktree_text);

    Metric::new(
        "D10 real Git mixed-EOL stage and faults",
        "published_target_blob_bytes",
        started,
        (original.len() + worktree.len()) as u64,
        expected_staged.len() as u64,
        1,
    )
}

/// Publishes the first hunk while preserving the remaining mixed-EOL blob bytes.
fn stage_first_mixed_eol_hunk(
    temporary: &TempDir,
    repo: &GitCliRepo,
    worktree_text: &str,
    expected_staged: &[u8],
) {
    let diff = must(
        repo.diff_worktree(TARGET_PATH, worktree_text, DOCUMENT_REVISION),
        "compute mixed-EOL worktree diff",
    );
    assert_eq!(diff.snapshot().hunks().len(), 2);
    let first = first_hunk(&diff);
    let transaction = must(
        diff.stage_hunk(first.header().id()),
        "bind first mixed-EOL hunk",
    );
    must(
        transaction.execute(repo, || DOCUMENT_REVISION),
        "stage first mixed-EOL hunk",
    );
    assert_eq!(staged_bytes(temporary.path(), TARGET_PATH), expected_staged);
}

/// Confirms an external index update makes the captured hunk stale without losing either stage.
fn assert_external_index_race(
    temporary: &TempDir,
    repo: &GitCliRepo,
    worktree_text: &str,
    expected_staged: &[u8],
) {
    let stale_diff = must(
        repo.diff_worktree(TARGET_PATH, worktree_text, DOCUMENT_REVISION),
        "capture second hunk before external index change",
    );
    let stale_hunk = first_hunk(&stale_diff);
    let stale_transaction = must(
        stale_diff.stage_hunk(stale_hunk.header().id()),
        "bind second hunk before external index change",
    );
    must(
        std::fs::write(temporary.path().join("external.txt"), b"external stage\n"),
        "write external race file",
    );
    git_checked(temporary.path(), &["add", "--", "external.txt"]);
    let stale_result = stale_transaction.execute(repo, || DOCUMENT_REVISION);
    assert!(matches!(
        stale_result,
        Err(GitError::Conflict { .. } | GitError::StaleRepositoryRevision { .. })
    ));
    assert_eq!(staged_bytes(temporary.path(), TARGET_PATH), expected_staged);
    assert_eq!(
        staged_bytes(temporary.path(), "external.txt"),
        b"external stage\n"
    );
}

/// Confirms a caller-owned index lock and the protected index contents survive the failure.
fn assert_held_index_lock_preserves_index(repo: &GitCliRepo, worktree_text: &str) {
    let lock_diff = must(
        repo.diff_worktree(TARGET_PATH, worktree_text, DOCUMENT_REVISION),
        "capture hunk before held index-lock check",
    );
    let lock_hunk = first_hunk(&lock_diff);
    let lock_transaction = must(
        lock_diff.stage_hunk(lock_hunk.header().id()),
        "bind hunk before held index-lock check",
    );
    let index_before_lock = must(
        std::fs::read(repo.index_path()),
        "capture Git index before held lock",
    );
    let lock_path = repo.index_path().with_file_name("index.lock");
    let sentinel = b"owned by another Git process";
    must(
        std::fs::write(&lock_path, sentinel),
        "create held Git index lock",
    );
    let lock_result = lock_transaction.execute(repo, || DOCUMENT_REVISION);
    assert!(matches!(lock_result, Err(GitError::ActiveIndexLock { .. })));
    assert_eq!(
        must(std::fs::read(&lock_path), "read held index lock"),
        sentinel
    );
    assert_eq!(
        must(std::fs::read(repo.index_path()), "read protected Git index"),
        index_before_lock
    );
}

/// Returns the first immutable hunk while keeping missing-change failures explicit.
fn first_hunk(diff: &GitDiffSnapshot) -> DiffHunk {
    diff.snapshot()
        .hunks()
        .first()
        .cloned()
        .unwrap_or_else(|| panic!("expected a Git diff hunk"))
}

/// Runs a Git subprocess and preserves stderr when a fixture command fails.
fn git_checked(root: &std::path::Path, arguments: &[&str]) -> Output {
    let output = must(
        Command::new("git")
            .current_dir(root)
            .args(arguments)
            .output(),
        "start Git fixture command",
    );
    assert!(
        output.status.success(),
        "git {arguments:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// Reads a staged blob through Git's porcelain interface to compare exact mixed-EOL bytes.
fn staged_bytes(root: &std::path::Path, path: &str) -> Vec<u8> {
    git_checked(root, &["show", &format!(":{path}")]).stdout
}
