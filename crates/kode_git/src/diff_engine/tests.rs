// @author kongweiguang

//! Unit and real temporary Git repository tests for `diff_engine`.

use std::path::PathBuf;
use std::process::Command;

use kode_buffer::DocumentRevision;

use super::{
    ConnectorKind, DiffAnchorPoint, DiffCompareMode, DiffDocument, DiffEngineError, DiffScrollMap,
    DiffViewRow, DiffWhitespacePolicy, compute_repo_diff_document, compute_visible_connectors,
};
use crate::RepositoryRevision;
use crate::diff::{DiffRow, DiffSummaryReason};
use crate::git::GitCliRepo;

struct TempGitRepo {
    dir: PathBuf,
}

impl TempGitRepo {
    fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "kode-g3-diff-{name}-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let repo = Self { dir };
        repo.git(&["init"]);
        repo.git(&["config", "user.name", "Kode Test"]);
        repo.git(&["config", "user.email", "test@kode.local"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {:?} failed: {e}", args));
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        }
        std::fs::write(path, content).unwrap_or_else(|e| panic!("write failed: {e}"));
    }
}

impl Drop for TempGitRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn three_compare_modes_and_head_vs_worktree_forbids_stage_hunk() {
    let temp = TempGitRepo::new("modes");
    temp.write("app.rs", "line1\nline2\nline3\n");
    temp.git(&["add", "app.rs"]);
    temp.git(&["commit", "-m", "initial"]);

    // Stage one edit, then apply a second unstaged edit in worktree.
    temp.write("app.rs", "line1\nline2_staged\nline3\n");
    temp.git(&["add", "app.rs"]);
    temp.write("app.rs", "line1\nline2_staged\nline3_worktree\n");

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let rev = RepositoryRevision::new(1);
    let doc_rev = DocumentRevision::new(1);

    let idx_wt = compute_repo_diff_document(
        &repo,
        1,
        "app.rs",
        DiffCompareMode::IndexVsWorktree,
        DiffWhitespacePolicy::Exact,
        rev,
        doc_rev,
    )
    .unwrap_or_else(|e| panic!("index vs worktree failed: {e}"));
    assert!(idx_wt.mode().allows_stage_hunk());
    assert!(idx_wt.added_lines() >= 1);

    let head_idx = compute_repo_diff_document(
        &repo,
        2,
        "app.rs",
        DiffCompareMode::HeadVsIndex,
        DiffWhitespacePolicy::Exact,
        rev,
        doc_rev,
    )
    .unwrap_or_else(|e| panic!("head vs index failed: {e}"));
    assert!(!head_idx.mode().allows_stage_hunk());
    assert!(head_idx.added_lines() >= 1);

    let head_wt = compute_repo_diff_document(
        &repo,
        3,
        "app.rs",
        DiffCompareMode::HeadVsWorktree,
        DiffWhitespacePolicy::Exact,
        rev,
        doc_rev,
    )
    .unwrap_or_else(|e| panic!("head vs worktree failed: {e}"));
    assert!(!head_wt.mode().allows_stage_hunk());
    let first_hunk = head_wt
        .exact_snapshot()
        .hunks()
        .first()
        .map(|h| h.header().id())
        .unwrap_or_else(|| panic!("expected hunk"));
    let err = head_wt
        .stage_hunk_exact(first_hunk, "line1\nline2\nline3\n", rev, doc_rev, false)
        .expect_err("HEAD vs Worktree must reject Stage Hunk");
    assert!(matches!(err, DiffEngineError::StageForbiddenForMode { .. }));
}

#[test]
fn fold_expand_collapse_preserves_snapshot_stable_row_ids() {
    let mut old_lines = Vec::new();
    let mut new_lines = Vec::new();
    for i in 1..=30 {
        let line = format!("fn item_{i}() {{}}\n");
        old_lines.push(line.clone());
        if i == 15 {
            new_lines.push(format!("fn item_{i}_changed() {{}}\n"));
        } else {
            new_lines.push(line);
        }
    }
    let old_text = old_lines.concat();
    let new_text = new_lines.concat();
    let mut doc = DiffDocument::compute(
        42,
        "lib.rs",
        DiffCompareMode::IndexVsWorktree,
        &old_text,
        &new_text,
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("diff compute failed: {e}"));

    let folds = doc.folds();
    assert!(!folds.is_empty(), "expected collapsible unchanged folds");
    let fold_id = folds[0].fold_id;
    let collapsed_rows = doc.visible_rows();
    let changed_id_before = collapsed_rows
        .iter()
        .find_map(|row| match row {
            DiffViewRow::Content {
                id,
                row: DiffRow::Modified { .. },
                ..
            } => Some(*id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("modified row missing"));
    assert!(collapsed_rows.iter().any(|row| matches!(
        row,
        DiffViewRow::UnchangedFold {
            expanded: false,
            ..
        }
    )));

    assert_eq!(doc.toggle_fold(fold_id), Some(true));
    let expanded_rows = doc.visible_rows();
    assert!(expanded_rows.len() > collapsed_rows.len());
    let changed_id_after = expanded_rows
        .iter()
        .find_map(|row| match row {
            DiffViewRow::Content {
                id,
                row: DiffRow::Modified { .. },
                ..
            } => Some(*id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("modified row missing after expand"));
    assert_eq!(changed_id_before, changed_id_after);

    assert_eq!(doc.toggle_fold(fold_id), Some(false));
    assert_eq!(doc.visible_rows().len(), collapsed_rows.len());
}

#[test]
fn ignore_whitespace_hides_view_noise_without_altering_exact_hunk_source() {
    let old_text = "let a = 1;\nlet b = 2;\n";
    let new_text = "let   a   =   1;\nlet b = 2;\n";
    let mut doc = DiffDocument::compute(
        7,
        "ws.rs",
        DiffCompareMode::IndexVsWorktree,
        old_text,
        new_text,
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("diff compute failed: {e}"));
    doc.set_whitespace_policy(DiffWhitespacePolicy::IgnoreWhitespace);

    assert_eq!(doc.added_lines(), 0);
    assert_eq!(doc.removed_lines(), 0);
    assert_eq!(doc.exact_snapshot().hunks().len(), 1);
    let hunk_id = doc.exact_snapshot().hunks()[0].header().id();
    let staged = doc
        .stage_hunk_exact(
            hunk_id,
            old_text,
            RepositoryRevision::new(1),
            DocumentRevision::new(1),
            false,
        )
        .unwrap_or_else(|e| panic!("exact stage must still apply exact bytes: {e}"));
    assert_eq!(staged, new_text);

    doc.set_whitespace_policy(DiffWhitespacePolicy::Exact);
    assert_eq!(doc.added_lines(), 1);
    assert_eq!(doc.removed_lines(), 1);
}

#[test]
fn scroll_map_and_visible_connectors_clip_accurately() {
    let map = DiffScrollMap::from_anchors(vec![
        DiffAnchorPoint {
            left: 0.0,
            right: 0.0,
        },
        DiffAnchorPoint {
            left: 10.0,
            right: 20.0,
        },
        DiffAnchorPoint {
            left: 30.0,
            right: 40.0,
        },
    ]);
    assert!((map.map_left_to_right(5.0) - 10.0).abs() < 1e-9);
    assert!((map.map_right_to_left(10.0) - 5.0).abs() < 1e-9);
    assert!((map.map_left_to_right(20.0) - 30.0).abs() < 1e-9);
    assert!((map.map_right_to_left(30.0) - 20.0).abs() < 1e-9);

    let old_text = "a\nb\nc\nd\ne\n";
    let new_text = "a\nB\nC\nd\ne\n";
    let doc = DiffDocument::compute(
        9,
        "conn.rs",
        DiffCompareMode::IndexVsWorktree,
        old_text,
        new_text,
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("compute failed: {e}"));
    let visible = doc.visible_rows();
    let bands = compute_visible_connectors(&visible, 20.0, 25.0, 55.0)
        .unwrap_or_else(|e| panic!("connector compute failed: {e}"));
    assert_eq!(bands.len(), 1);
    assert_eq!(bands[0].kind, ConnectorKind::Modified);
    assert!((bands[0].left_top - 0.0).abs() < 1e-9);
    assert!((bands[0].left_bottom - 30.0).abs() < 1e-9);
}

#[test]
fn budget_fallbacks_trigger_for_oversized_text_and_single_line() {
    let huge_line = "x".repeat(1024 * 1024 + 16);
    let doc_line = DiffDocument::compute(
        1,
        "huge_line.txt",
        DiffCompareMode::IndexVsWorktree,
        "ok\n",
        &huge_line,
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("huge line fallback failed: {e}"));
    assert_eq!(
        doc_line.summary_reason(),
        Some(DiffSummaryReason::HugeSingleLine)
    );

    let huge_text = "a".repeat(16 * 1024 * 1024 + 32);
    let doc_text = DiffDocument::compute(
        2,
        "huge_text.txt",
        DiffCompareMode::IndexVsWorktree,
        "ok\n",
        &huge_text,
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("huge text fallback failed: {e}"));
    assert_eq!(
        doc_text.summary_reason(),
        Some(DiffSummaryReason::TextBudgetExceeded)
    );
}

#[test]
fn repo_diff_distinguishes_absent_blob_from_git_failure_and_supports_utf8_paths() {
    let temp = TempGitRepo::new("errors-utf8");
    let utf8_path = "文档/示例.txt";
    temp.write(utf8_path, "first\nsecond\n");
    temp.git(&["add", "-A"]);
    temp.git(&["commit", "-m", "add utf8 file"]);
    let commit_oid_str = temp.git(&["rev-parse", "HEAD"]);
    temp.write(utf8_path, "first\nsecond_mod\n");

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let rev = RepositoryRevision::new(1);
    let doc_rev = DocumentRevision::new(1);

    // Unborn-like absent path on a new file succeeds cleanly with empty old side.
    temp.write("new_only.txt", "hello\n");
    let new_doc = compute_repo_diff_document(
        &repo,
        10,
        "new_only.txt",
        DiffCompareMode::HeadVsWorktree,
        DiffWhitespacePolicy::Exact,
        rev,
        doc_rev,
    )
    .unwrap_or_else(|e| panic!("absent HEAD path should succeed: {e}"));
    assert_eq!(new_doc.added_lines(), 1);
    assert_eq!(new_doc.removed_lines(), 0);

    // Non-ASCII UTF-8 filename loads cleanly from both HEAD and worktree.
    let utf8_doc = compute_repo_diff_document(
        &repo,
        11,
        utf8_path,
        DiffCompareMode::HeadVsWorktree,
        DiffWhitespacePolicy::Exact,
        rev,
        doc_rev,
    )
    .unwrap_or_else(|e| panic!("utf8 path diff failed: {e}"));
    assert_eq!(utf8_doc.added_lines(), 1);
    assert_eq!(utf8_doc.removed_lines(), 1);

    // Bogus commit OID must propagate a real Git error instead of silently returning "".
    let bogus_hex = "0".repeat(repo.object_format().hex_len());
    let bogus_oid = crate::git::GitObjectId::parse(bogus_hex, repo.object_format())
        .unwrap_or_else(|e| panic!("parse bogus oid failed: {e}"));
    let real_oid = crate::git::GitObjectId::parse(commit_oid_str, repo.object_format())
        .unwrap_or_else(|e| panic!("parse real oid failed: {e}"));
    let err = compute_repo_diff_document(
        &repo,
        12,
        utf8_path,
        DiffCompareMode::CommitVsParent {
            commit: bogus_oid,
            parent: Some(real_oid),
        },
        DiffWhitespacePolicy::Exact,
        rev,
        doc_rev,
    )
    .expect_err("missing commit object must return Git error");
    assert!(matches!(
        err,
        DiffEngineError::Git(crate::git::GitError::CommandFailed {
            command: "git show",
            ..
        })
    ));
}

#[test]
fn revert_hunk_allowed_for_index_and_head_vs_index_only() {
    assert!(DiffCompareMode::IndexVsWorktree.allows_revert_hunk());
    assert!(DiffCompareMode::HeadVsIndex.allows_revert_hunk());
    assert!(!DiffCompareMode::HeadVsWorktree.allows_revert_hunk());
    assert!(
        DiffCompareMode::HeadVsIndex
            .validate_revert_allowed()
            .is_ok()
    );
    assert!(
        DiffCompareMode::HeadVsWorktree
            .validate_revert_allowed()
            .is_err()
    );
}

#[test]
fn historical_rename_diff_uses_old_path_for_parent_blob() {
    let temp = TempGitRepo::new("rename-old-path");
    let old_path = "文档/示例.txt";
    let new_path = "文档/重命名.txt";
    temp.write(
        old_path,
        "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\n",
    );
    temp.git(&["add", "-A"]);
    temp.git(&["commit", "-m", "add original utf8 file"]);
    let parent_oid_str = temp.git(&["rev-parse", "HEAD"]);

    temp.git(&["mv", old_path, new_path]);
    temp.write(
        new_path,
        "line 1\nline 2\nline 3 edited\nline 4\nline 5\nline 6\nline 7\nline 8\n",
    );
    temp.git(&["add", "-A"]);
    temp.git(&["commit", "-m", "rename with one edited line"]);
    let commit_oid_str = temp.git(&["rev-parse", "HEAD"]);

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let parent_oid = crate::git::GitObjectId::parse(parent_oid_str, repo.object_format())
        .unwrap_or_else(|e| panic!("parse parent oid failed: {e}"));
    let commit_oid = crate::git::GitObjectId::parse(commit_oid_str, repo.object_format())
        .unwrap_or_else(|e| panic!("parse commit oid failed: {e}"));

    let details = crate::log_graph::load_commit_details(&repo, &commit_oid, 0)
        .unwrap_or_else(|e| panic!("load details failed: {e}"));
    assert_eq!(details.files.len(), 1);
    assert_eq!(details.files[0].old_path.as_deref(), Some(old_path));

    let doc = super::compute_repo_diff_document_with_request(
        &repo,
        super::RepoDiffRequest {
            snapshot_id: 99,
            relative_path: &details.files[0].path,
            old_relative_path: details.files[0].old_path.as_deref(),
            mode: DiffCompareMode::CommitVsParent {
                commit: commit_oid,
                parent: Some(parent_oid),
            },
            whitespace_policy: DiffWhitespacePolicy::Exact,
            repository_revision: RepositoryRevision::new(1),
            document_revision: DocumentRevision::new(1),
        },
    )
    .unwrap_or_else(|e| panic!("rename diff failed: {e}"));
    assert_eq!(doc.path(), new_path);
    assert_eq!(
        doc.added_lines(),
        1,
        "rename with 1 edited line must show 1 added line, not 8"
    );
    assert_eq!(
        doc.removed_lines(),
        1,
        "rename with 1 edited line must show 1 removed line"
    );
}
