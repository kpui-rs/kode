// @author kongweiguang

//! Real temporary-repository acceptance tests for Git hunk staging and index publication.

use std::process::Command;

use super::tests_support::{TempRepository, absolute, commit_all, must};
use super::*;
use crate::{DiffSummaryReason, DocumentRevision};

fn document_revision() -> DocumentRevision {
    DocumentRevision::new(17)
}

fn open_repository(temporary: &TempRepository) -> GitCliRepo {
    must(GitCliRepo::open(&temporary.root))
}

fn first_hunk(diff: &GitDiffSnapshot) -> crate::DiffHunk {
    diff.snapshot()
        .hunks()
        .first()
        .cloned()
        .unwrap_or_else(|| panic!("expected at least one diff hunk"))
}

#[test]
fn single_hunk_stage_modifies_only_target_bytes_and_preserves_unrelated_stage() {
    let temporary = TempRepository::new();
    let path = "dir/a[bc].txt";
    let original = b"head\r\nold-a\nc1\r\nc2\nc3\r\nc4\nc5\r\nc6\nc7\r\nold-b\nlast-no-eof";
    let worktree = b"head\r\nnew-a\nc1\r\nc2\nc3\r\nc4\nc5\r\nc6\nc7\r\nnew-b\nlast-no-eof";
    temporary.write(path, original);
    temporary.git_checked(&["add", "--", path]);
    temporary.git_checked(&["update-index", "--chmod=+x", "--", path]);
    temporary.write("unrelated.txt", b"staged version\n");
    temporary.git_checked(&["add", "--", "unrelated.txt"]);
    temporary.write("unrelated.txt", b"unstaged version\n");
    temporary.write(path, worktree);

    let repo = open_repository(&temporary);
    let diff = must(repo.diff_worktree(
        path,
        std::str::from_utf8(worktree).unwrap_or_else(|error| panic!("UTF-8 fixture: {error}")),
        document_revision(),
    ));
    assert_eq!(diff.snapshot().hunks().len(), 2);
    let hunk = first_hunk(&diff);
    let transaction = must(diff.stage_hunk(hunk.header().id()));
    must(transaction.execute(&repo, document_revision));

    let expected = b"head\r\nnew-a\nc1\r\nc2\nc3\r\nc4\nc5\r\nc6\nc7\r\nold-b\nlast-no-eof";
    assert_eq!(
        temporary.staged_bytes(path).as_deref(),
        Some(expected.as_slice())
    );
    assert_eq!(temporary.staged_mode(path), Some(0o100755));
    assert_eq!(
        temporary.staged_bytes("unrelated.txt").as_deref(),
        Some(b"staged version\n".as_slice())
    );
    assert_eq!(temporary.staged_mode("unrelated.txt"), Some(0o100644));
    assert_eq!(
        std::fs::read(temporary.root.join(path)).ok().as_deref(),
        Some(worktree.as_slice())
    );
    assert_eq!(
        std::fs::read(temporary.root.join("unrelated.txt"))
            .ok()
            .as_deref(),
        Some(b"unstaged version\n".as_slice())
    );
}

#[test]
fn unborn_head_stage_and_unstage() {
    let temporary = TempRepository::new();
    let path = "new file.txt";
    let contents = b"first\r\nsecond\n";
    temporary.write(path, contents);
    let repo = open_repository(&temporary);
    let diff = must(repo.diff_worktree(
        path,
        std::str::from_utf8(contents).unwrap_or_else(|error| panic!("UTF-8 fixture: {error}")),
        document_revision(),
    ));
    assert!(
        diff.identity_for_hunk(first_hunk(&diff).header().id())
            .is_ok()
    );
    assert_eq!(diff.snapshot().hunks().len(), 1);
    let hunk = first_hunk(&diff);
    let stage = must(diff.stage_hunk(hunk.header().id()));
    let staged = must(stage.execute(&repo, document_revision));
    assert!(staged.identity().head_oid().is_none());
    assert_eq!(
        temporary.staged_bytes(path).as_deref(),
        Some(contents.as_slice())
    );

    let staged_diff = must(repo.diff_staged(path, document_revision()));
    let unstage_hunk = first_hunk(&staged_diff);
    let unstage = must(staged_diff.unstage_hunk(unstage_hunk.header().id()));
    must(unstage.execute(&repo, document_revision));
    assert!(!temporary.is_staged(path));
    assert_eq!(
        std::fs::read(temporary.root.join(path)).ok().as_deref(),
        Some(contents.as_slice())
    );
}

#[test]
fn linked_worktree_resolves_and_publishes_its_own_index() {
    let temporary = TempRepository::new();
    temporary.write("tracked.txt", b"before\n");
    commit_all(&temporary);
    let linked = temporary.root.with_extension("linked-worktree");
    let linked_text = absolute(&linked);
    temporary.git_checked(&["worktree", "add", "--detach", &linked_text, "HEAD"]);
    let main_repo = open_repository(&temporary);
    let linked_repo = must(GitCliRepo::open(&linked));
    assert_ne!(main_repo.index_path(), linked_repo.index_path());
    assert_eq!(
        std::fs::canonicalize(linked_repo.worktree_dir()).ok(),
        std::fs::canonicalize(&linked).ok()
    );

    std::fs::write(linked.join("tracked.txt"), b"after\n")
        .unwrap_or_else(|error| panic!("write linked worktree file: {error}"));
    let diff = must(linked_repo.diff_worktree("tracked.txt", "after\n", document_revision()));
    let hunk = first_hunk(&diff);
    let transaction = must(diff.stage_hunk(hunk.header().id()));
    must(transaction.execute(&linked_repo, document_revision));
    assert_eq!(
        temporary.staged_bytes("tracked.txt").as_deref(),
        Some(b"before\n".as_slice())
    );
    let linked_stage = Command::new("git")
        .current_dir(&linked)
        .args(["show", ":tracked.txt"])
        .output()
        .unwrap_or_else(|error| panic!("read linked index: {error}"));
    assert_eq!(linked_stage.stdout, b"after\n");
}

#[test]
fn split_index_and_index_v4_round_trip() {
    let temporary = TempRepository::new();
    temporary.git_checked(&["config", "core.splitIndex", "true"]);
    temporary.git_checked(&["config", "index.version", "4"]);
    temporary.write("target.txt", b"old\n");
    temporary.write("other.txt", b"other\n");
    temporary.git_checked(&["add", "--", "target.txt", "other.txt"]);
    temporary.git_checked(&["update-index", "--split-index"]);
    temporary.git_checked(&["update-index", "--index-version", "4"]);
    let shared_indexes = std::fs::read_dir(temporary.root.join(".git"))
        .unwrap_or_else(|error| panic!("read git directory: {error}"))
        .filter_map(Result::ok)
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("sharedindex.")
        });
    assert!(shared_indexes);

    temporary.write("target.txt", b"new\n");
    let repo = open_repository(&temporary);
    let diff = must(repo.diff_worktree("target.txt", "new\n", document_revision()));
    let hunk = first_hunk(&diff);
    let transaction = must(diff.stage_hunk(hunk.header().id()));
    must(transaction.execute(&repo, document_revision));
    assert_eq!(
        temporary.staged_bytes("target.txt").as_deref(),
        Some(b"new\n".as_slice())
    );
    assert_eq!(
        temporary.staged_bytes("other.txt").as_deref(),
        Some(b"other\n".as_slice())
    );
    assert_eq!(
        temporary.git_checked(&["config", "--get", "core.splitIndex"]),
        b"true\n"
    );
    assert_eq!(
        temporary.git_checked(&["config", "--get", "index.version"]),
        b"4\n"
    );
}

#[test]
fn external_concurrent_git_add_race_is_rejected_without_overwriting_external_entry() {
    let temporary = TempRepository::new();
    temporary.write("target.txt", b"old\n");
    temporary.git_checked(&["add", "--", "target.txt"]);
    temporary.write("target.txt", b"new\n");
    let repo = open_repository(&temporary);
    let diff = must(repo.diff_worktree("target.txt", "new\n", document_revision()));
    let hunk = first_hunk(&diff);
    let transaction = must(diff.stage_hunk(hunk.header().id()));

    let hook_ran = std::cell::Cell::new(false);
    let error = transaction.execute_with_hook(&repo, document_revision, || {
        hook_ran.set(true);
        temporary.write("external.txt", b"external staged change\n");
        temporary.git_checked(&["add", "--", "external.txt"]);
        Ok(())
    });
    assert!(hook_ran.get());
    assert!(matches!(error, Err(GitError::Conflict { .. })));
    assert_eq!(
        temporary.staged_bytes("target.txt").as_deref(),
        Some(b"old\n".as_slice())
    );
    assert_eq!(
        temporary.staged_bytes("external.txt").as_deref(),
        Some(b"external staged change\n".as_slice())
    );
}

#[test]
fn preexisting_index_lock_fails_cleanly_and_is_never_deleted() {
    let temporary = TempRepository::new();
    temporary.write("target.txt", b"old\n");
    temporary.git_checked(&["add", "--", "target.txt"]);
    temporary.write("target.txt", b"new\n");
    let repo = open_repository(&temporary);
    let diff = must(repo.diff_worktree("target.txt", "new\n", document_revision()));
    let hunk = first_hunk(&diff);
    let transaction = must(diff.stage_hunk(hunk.header().id()));
    let lock_path = repo.index_path().with_file_name("index.lock");
    let sentinel = b"another Git process owns this lock";
    std::fs::write(&lock_path, sentinel)
        .unwrap_or_else(|error| panic!("create held lock fixture: {error}"));

    let error = transaction.execute(&repo, document_revision);
    assert!(matches!(error, Err(GitError::ActiveIndexLock { .. })));
    assert_eq!(
        std::fs::read(&lock_path).ok().as_deref(),
        Some(sentinel.as_slice())
    );
    assert_eq!(
        temporary.staged_bytes("target.txt").as_deref(),
        Some(b"old\n".as_slice())
    );
}

#[test]
fn stale_document_revision_callback_aborts_and_cleans_owned_index_files() {
    let temporary = TempRepository::new();
    temporary.write("target.txt", b"old\n");
    temporary.git_checked(&["add", "--", "target.txt"]);
    temporary.write("target.txt", b"new\n");
    let repo = open_repository(&temporary);
    let diff = must(repo.diff_worktree("target.txt", "new\n", document_revision()));
    let hunk = first_hunk(&diff);
    let transaction = must(diff.stage_hunk(hunk.header().id()));
    let original_index = std::fs::read(repo.index_path())
        .unwrap_or_else(|error| panic!("read original index: {error}"));

    let error = transaction.execute(&repo, || DocumentRevision::new(18));
    assert!(matches!(error, Err(GitError::StaleDocumentRevision { .. })));
    assert_eq!(std::fs::read(repo.index_path()).ok(), Some(original_index));
    assert!(!repo.index_path().with_file_name("index.lock").exists());
    let leftovers = std::fs::read_dir(
        repo.index_path()
            .parent()
            .unwrap_or_else(|| panic!("index parent missing")),
    )
    .unwrap_or_else(|error| panic!("read index directory: {error}"))
    .filter_map(Result::ok)
    .any(|entry| {
        entry
            .file_name()
            .to_string_lossy()
            .starts_with(".kode-index-")
    });
    assert!(!leftovers);
}

#[test]
fn conditional_unstage_refuses_to_revert_an_external_staged_blob() {
    let temporary = TempRepository::new();
    temporary.write("target.txt", b"base\n");
    commit_all(&temporary);
    temporary.write("target.txt", b"staged version\n");
    temporary.git_checked(&["add", "--", "target.txt"]);
    let repo = open_repository(&temporary);
    let diff = must(repo.diff_staged("target.txt", document_revision()));
    let hunk = first_hunk(&diff);
    let transaction = must(diff.unstage_hunk(hunk.header().id()));

    temporary.write("target.txt", b"external git add version\n");
    temporary.git_checked(&["add", "--", "target.txt"]);
    let error = transaction.execute(&repo, document_revision);
    assert!(matches!(
        error,
        Err(GitError::StaleRepositoryRevision { .. } | GitError::Conflict { .. })
    ));
    assert_eq!(
        temporary.staged_bytes("target.txt").as_deref(),
        Some(b"external git add version\n".as_slice())
    );
}

#[test]
fn myers_budget_rejects_oversized_input_before_frontier_allocation() {
    let many_lines = "x\n".repeat(250_001);
    let summary = must(crate::DiffSnapshot::compute(
        &many_lines,
        &many_lines,
        crate::RepositoryRevision::INITIAL,
        document_revision(),
    ));
    assert_eq!(
        summary.summary().map(|value| value.reason),
        Some(DiffSummaryReason::ComparisonBudgetExceeded)
    );
}

#[test]
fn mixed_eol_hunk_splice_preserves_each_terminator_and_eof_newline() {
    let temporary = TempRepository::new();
    let path = "mixed.txt";
    let original = b"alpha\r\nbefore\nmiddle\r\nlast-no-newline";
    let replacement = b"alpha\r\nchanged\nmiddle\r\nlast-with-newline\n";
    temporary.write(path, original);
    temporary.git_checked(&["add", "--", path]);
    temporary.write(path, replacement);
    let repo = open_repository(&temporary);
    let diff = must(repo.diff_worktree(
        path,
        std::str::from_utf8(replacement).unwrap_or_else(|error| panic!("UTF-8 fixture: {error}")),
        document_revision(),
    ));
    let hunk = first_hunk(&diff);
    let transaction = must(diff.stage_hunk(hunk.header().id()));
    must(transaction.execute(&repo, document_revision));
    assert_eq!(
        temporary.staged_bytes(path).as_deref(),
        Some(replacement.as_slice())
    );
}

#[test]
fn literal_path_normalization_rejects_escape_components() {
    assert!(command::normalize_repo_path(std::path::Path::new("../outside")).is_err());
    assert_eq!(
        command::normalize_repo_path(std::path::Path::new("dir/a[bc].txt")),
        Ok("dir/a[bc].txt".to_owned())
    );
}
