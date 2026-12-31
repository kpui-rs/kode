// @author kongweiguang

//! Real temporary Git repository tests for `log_graph`, filters, diffstat trees, and console redaction.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use super::{
    DiffstatBlock, GitConsoleLog, GitLogFilter, GitRefKind, GraphPaginator, build_commit_file_tree,
    compute_diffstat_bars, flatten_commit_files, load_commit_details, load_refs,
    redact_sensitive_text,
};
use crate::git::GitCliRepo;

mod stdin;
mod stream_rebase;

struct TempGitRepo {
    dir: PathBuf,
}

impl TempGitRepo {
    fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("kode-g3-log-{name}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let repo = Self { dir };
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.name", "Alice Dev"]);
        repo.git(&["config", "user.email", "alice@kode.local"]);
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

    fn commit(&self, msg: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-m", msg]);
        self.git(&["rev-parse", "HEAD"])
    }
}

impl Drop for TempGitRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn cross_page_pagination_keeps_graph_lanes_continuous_across_boundaries() {
    let temp = TempGitRepo::new("lanes");
    temp.write("base.txt", "v0\n");
    temp.commit("base commit");

    temp.git(&["checkout", "-b", "feature/ui"]);
    temp.write("src/ui/panel.rs", "pub fn panel() {}\n");
    let feat_1 = temp.commit("feat: add panel");
    temp.write("src/ui/panel.rs", "pub fn panel() { let x = 1; }\n");
    temp.commit("feat: polish panel");

    temp.git(&["checkout", "main"]);
    temp.write("src/core/app.rs", "pub fn app() {}\n");
    temp.commit("core: add app");
    temp.git(&["merge", "--no-ff", "feature/ui", "-m", "merge feature/ui"]);
    temp.git(&["tag", "v0.1.0"]);

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let mut paginator = GraphPaginator::new(GitLogFilter::default(), 2);

    let first_count = paginator
        .load_next_page(&repo)
        .unwrap_or_else(|e| panic!("page 1 failed: {e}"));
    assert_eq!(first_count, 2);
    assert!(paginator.has_more());
    let pending_after_page_1 = paginator.active_lanes().to_vec();
    assert!(
        pending_after_page_1.iter().any(Option::is_some),
        "merge branch lane must stay active at page boundary"
    );

    let mut page_2_first_incoming = Vec::new();
    let second_count = paginator
        .load_next_page(&repo)
        .unwrap_or_else(|e| panic!("page 2 failed: {e}"));
    assert!(second_count >= 1);
    if let Some(commit) = paginator.commits().get(2) {
        page_2_first_incoming = commit.incoming_lanes.clone();
    }
    assert!(!page_2_first_incoming.is_empty());
    let expected_active: Vec<usize> = pending_after_page_1
        .iter()
        .enumerate()
        .filter_map(|(idx, slot)| slot.as_ref().map(|_| idx))
        .collect();
    assert_eq!(page_2_first_incoming, expected_active);

    while paginator.has_more() {
        let _ = paginator
            .load_next_page(&repo)
            .unwrap_or_else(|e| panic!("next page failed: {e}"));
    }
    let feat_commit = paginator
        .commits()
        .iter()
        .find(|c| c.oid.as_str() == feat_1)
        .unwrap_or_else(|| panic!("feature commit missing"));
    assert_eq!(
        paginator
            .handles()
            .resolve(feat_commit.handle)
            .map(|id| id.as_str()),
        Some(feat_1.as_str())
    );

    let refs = load_refs(&repo).unwrap_or_else(|e| panic!("load_refs failed: {e}"));
    assert!(refs.iter().any(|r| r.kind == GitRefKind::Head));
    assert!(
        refs.iter()
            .any(|r| r.kind == GitRefKind::Local && r.name == "main")
    );
    assert!(
        refs.iter()
            .any(|r| r.kind == GitRefKind::Local && r.name == "feature/ui")
    );
    assert!(
        refs.iter()
            .any(|r| r.kind == GitRefKind::Tag && r.name == "v0.1.0")
    );
}

#[test]
fn filters_regex_case_and_author_narrow_results_accurately() {
    let temp = TempGitRepo::new("filters");
    temp.write("a.rs", "1\n");
    temp.commit("Fix: uppercase issue");
    temp.git(&["config", "user.name", "Bob Builder"]);
    temp.git(&["config", "user.email", "bob@kode.local"]);
    temp.write("b.rs", "2\n");
    temp.commit("feat: add diff viewer");

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));

    let mut regex_filter = GitLogFilter {
        query: "^feat:.*viewer$".to_owned(),
        regex: true,
        case_sensitive: true,
        ..GitLogFilter::default()
    };
    let mut paginator = GraphPaginator::new(regex_filter.clone(), 50);
    let _ = paginator
        .load_next_page(&repo)
        .unwrap_or_else(|e| panic!("regex load failed: {e}"));
    assert_eq!(paginator.commits().len(), 1);
    assert_eq!(paginator.commits()[0].subject, "feat: add diff viewer");

    regex_filter.query = "fix:".to_owned();
    regex_filter.regex = false;
    regex_filter.case_sensitive = true;
    paginator.reset_with_filter(regex_filter.clone());
    let _ = paginator
        .load_next_page(&repo)
        .unwrap_or_else(|e| panic!("case load failed: {e}"));
    assert!(paginator.commits().is_empty());

    regex_filter.case_sensitive = false;
    regex_filter.author = Some("alice".to_owned());
    paginator.reset_with_filter(regex_filter);
    let _ = paginator
        .load_next_page(&repo)
        .unwrap_or_else(|e| panic!("author load failed: {e}"));
    assert_eq!(paginator.commits().len(), 1);
    assert_eq!(paginator.commits()[0].subject, "Fix: uppercase issue");
}

#[test]
fn commit_details_diffstat_bars_and_collapsible_tree_work_on_real_repo() {
    let temp = TempGitRepo::new("details");
    temp.write("src/a/one.rs", "l1\nl2\n");
    temp.write("src/a/two.rs", "x1\n");
    let _ = temp.commit("root");
    temp.write("src/a/one.rs", "l1\nl2_mod\nl3_add\nl4_add\n");
    temp.write("src/a/two.rs", "x1\nx2\n");
    let oid_str = temp.commit("update src/a files");

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let oid = crate::git::GitObjectId::parse(oid_str, repo.object_format())
        .unwrap_or_else(|e| panic!("oid parse failed: {e}"));
    let details = load_commit_details(&repo, &oid, 0)
        .unwrap_or_else(|e| panic!("load_commit_details failed: {e}"));
    assert_eq!(details.files.len(), 2);
    assert!(details.containing_branches.iter().any(|b| b == "main"));

    let flat = flatten_commit_files(&details.files);
    assert_eq!(flat.len(), 2);

    let mut collapsed = BTreeSet::new();
    let expanded_tree = build_commit_file_tree(&details.files, &collapsed);
    assert!(expanded_tree.iter().any(|n| n.is_dir && n.path == "src/a"));
    assert!(
        expanded_tree
            .iter()
            .any(|n| !n.is_dir && n.path == "src/a/one.rs")
    );

    collapsed.insert("src/a".to_owned());
    let collapsed_tree = build_commit_file_tree(&details.files, &collapsed);
    assert!(
        !collapsed_tree
            .iter()
            .any(|n| !n.is_dir && n.path == "src/a/one.rs")
    );

    let bars = compute_diffstat_bars(3, 1);
    assert_eq!(
        bars.iter().filter(|b| **b == DiffstatBlock::Added).count(),
        3
    );
    assert_eq!(
        bars.iter()
            .filter(|b| **b == DiffstatBlock::Deleted)
            .count(),
        1
    );
}

#[test]
fn console_log_bounds_ring_buffer_and_redacts_secrets() {
    let mut console = GitConsoleLog::new(2);
    let leaked = "fatal: failed https://alice:supersecret@example.com/repo.git Authorization: Bearer ghp_1234567890abcdef token=my_tok password=pw_val";
    let _ = console.record(100, "kode", "git fetch", 42, Some(128), leaked);
    let _ = console.record(200, "kode", "git status", 5, Some(0), "");
    let _ = console.record(300, "kode", "git log", 8, Some(0), "");

    assert_eq!(console.len(), 2);
    assert_eq!(console.entries()[0].command_label, "git status");

    let sanitized = redact_sensitive_text(leaked);
    for secret in ["supersecret", "ghp_1234567890abcdef", "my_tok", "pw_val"] {
        assert!(
            !sanitized.contains(secret),
            "secret leaked in sanitized text: {sanitized}"
        );
    }
    assert!(sanitized.contains("[REDACTED]") || sanitized.contains("***@"));
}

#[test]
fn commit_details_parses_non_ascii_utf8_and_renamed_paths_without_quoting() {
    let temp = TempGitRepo::new("utf8-paths");
    let orig = "文档/示例.txt";
    let renamed = "文档/重命名.txt";
    temp.write(
        orig,
        "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\n",
    );
    let add_oid_str = temp.commit("add non-ascii file");

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let add_oid = crate::git::GitObjectId::parse(add_oid_str, repo.object_format())
        .unwrap_or_else(|e| panic!("parse oid failed: {e}"));
    let add_details = load_commit_details(&repo, &add_oid, 0)
        .unwrap_or_else(|e| panic!("load_commit_details failed: {e}"));
    assert_eq!(add_details.files.len(), 1);
    assert_eq!(add_details.files[0].path, orig);
    assert_eq!(add_details.files[0].status, "A");
    assert_eq!(add_details.files[0].added, 8);

    temp.git(&["mv", orig, renamed]);
    temp.write(
        renamed,
        "line 1\nline 2 modified\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\n",
    );
    let mv_oid_str = temp.commit("rename non-ascii file");
    let mv_oid = crate::git::GitObjectId::parse(mv_oid_str, repo.object_format())
        .unwrap_or_else(|e| panic!("parse oid failed: {e}"));
    let mv_details = load_commit_details(&repo, &mv_oid, 0)
        .unwrap_or_else(|e| panic!("load rename details failed: {e}"));
    assert_eq!(mv_details.files.len(), 1);
    assert_eq!(mv_details.files[0].path, renamed);
    assert_eq!(mv_details.files[0].old_path.as_deref(), Some(orig));
    assert_eq!(mv_details.files[0].status, "R");
}

#[test]
fn pinned_pagination_prevents_duplicates_when_new_commit_arrives_between_pages() {
    let temp = TempGitRepo::new("pinned-pages");
    for i in 1..=36 {
        temp.write("history.txt", &format!("commit {i}\n"));
        temp.commit(&format!("commit #{i:02}"));
    }
    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let mut paginator = GraphPaginator::new(GitLogFilter::default(), 30);

    let first = paginator
        .load_next_page(&repo)
        .unwrap_or_else(|e| panic!("page 1 failed: {e}"));
    assert_eq!(first, 30);
    assert!(paginator.has_more());

    // Create a brand-new commit between page 1 and page 2.
    temp.write("history.txt", "commit 37\n");
    let concurrent_oid = temp.commit("concurrent commit #37");

    let second = paginator
        .load_next_page(&repo)
        .unwrap_or_else(|e| panic!("page 2 failed: {e}"));
    assert_eq!(second, 6);
    assert!(!paginator.has_more());

    let unique: BTreeSet<&str> = paginator.commits().iter().map(|c| c.oid.as_str()).collect();
    assert_eq!(
        unique.len(),
        36,
        "pinned pagination must produce 0 duplicates"
    );
    assert!(
        !unique.contains(concurrent_oid.as_str()),
        "concurrent commit must not shift page 2"
    );

    // Refreshing unpins tips and picks up the new commit.
    paginator.reset_with_filter(GitLogFilter::default());
    let refreshed = paginator
        .load_next_page(&repo)
        .unwrap_or_else(|e| panic!("refresh failed: {e}"));
    assert_eq!(refreshed, 30);
    assert!(
        paginator
            .commits()
            .iter()
            .any(|c| c.oid.as_str() == concurrent_oid)
    );
}

#[test]
fn for_each_ref_pins_unmerged_side_branch_and_tag_only_commit_across_pages() {
    let temp = TempGitRepo::new("all-refs-pinned");
    temp.write("base.txt", "base\n");
    let _base_oid = temp.commit("base");

    // Create an unmerged side branch commit that is NOT reachable from HEAD.
    temp.git(&["checkout", "-b", "side/unmerged"]);
    temp.write("side.txt", "side\n");
    let side_oid = temp.commit("side-unmerged-commit");

    // Create a detached tag-only commit that is NOT reachable from any branch or HEAD.
    temp.git(&["checkout", "--detach", "main"]);
    temp.write("tag.txt", "tag\n");
    let tag_oid = temp.commit("tag-only-commit");
    temp.git(&["tag", "-a", "v-orphan", "-m", "annotated orphan tag"]);

    // Advance main with enough commits to span multiple pages.
    temp.git(&["checkout", "main"]);
    for i in 1..=6 {
        temp.write("main.txt", &format!("main {i}\n"));
        temp.commit(&format!("main-commit-{i}"));
    }

    let repo = GitCliRepo::open(&temp.dir).unwrap_or_else(|e| panic!("open failed: {e}"));
    let mut paginator = GraphPaginator::new(GitLogFilter::default(), 2);

    let _ = paginator
        .load_next_page(&repo)
        .unwrap_or_else(|e| panic!("page 1 failed: {e}"));

    // Move main forward AND delete the side branch/tag AFTER page 1 to verify tips were pinned.
    temp.write("main.txt", "main 7\n");
    let late_oid = temp.commit("late-concurrent-commit");
    temp.git(&["branch", "-D", "side/unmerged"]);
    temp.git(&["tag", "-d", "v-orphan"]);

    while paginator.has_more() {
        let _ = paginator
            .load_next_page(&repo)
            .unwrap_or_else(|e| panic!("next page failed: {e}"));
    }
    let oids: BTreeSet<&str> = paginator.commits().iter().map(|c| c.oid.as_str()).collect();
    assert!(
        oids.contains(side_oid.as_str()),
        "unmerged side branch commit must appear in default All history and stay pinned"
    );
    assert!(
        oids.contains(tag_oid.as_str()),
        "annotated tag-only commit must appear in default All history and stay pinned"
    );
    assert!(
        !oids.contains(late_oid.as_str()),
        "concurrent commit after page 1 must not leak into pinned pagination"
    );
}

#[test]
fn parse_pinned_tip_lines_fails_closed_on_malformed_records() {
    let err = super::parse::parse_pinned_tip_lines(
        "refs/heads/main%x1fcommit%x1fabc",
        crate::git::ObjectFormat::Sha1,
    )
    .expect_err("literal %x1f malformed record must fail closed");
    assert!(matches!(
        err,
        crate::git::GitError::InvalidGitOutput {
            command: "git for-each-ref"
        }
    ));

    let bad_oid_err = super::parse::parse_pinned_tip_lines(
        "refs/heads/main\x1fcommit\x1fnot-a-valid-oid\x1f\x1f",
        crate::git::ObjectFormat::Sha1,
    )
    .expect_err("invalid commit OID must fail closed");
    assert!(matches!(
        bad_oid_err,
        crate::git::GitError::InvalidGitOutput { .. }
    ));
}

#[test]
fn merged_log_interleaves_repos_by_timestamp_with_full_hhmm() {
    let repo_a = TempGitRepo::new("merge-a");
    let repo_b = TempGitRepo::new("merge-b");
    let make_dated = |repo: &TempGitRepo, file: &str, msg: &str, iso: &str| {
        repo.write(file, msg);
        repo.git(&["add", "-A"]);
        let out = Command::new("git")
            .arg("-C")
            .arg(&repo.dir)
            .env("GIT_AUTHOR_DATE", iso)
            .env("GIT_COMMITTER_DATE", iso)
            .args(["commit", "-m", msg])
            .output()
            .unwrap_or_else(|e| panic!("dated commit failed: {e}"));
        assert!(out.status.success(), "dated commit stderr: {}", String::from_utf8_lossy(&out.stderr));
    };
    make_dated(&repo_a, "a1.txt", "a-oldest", "2026-12-20T09:15:00+00:00");
    make_dated(&repo_b, "b1.txt", "b-middle", "2026-12-21T14:30:00+00:00");
    make_dated(&repo_a, "a2.txt", "a-newest", "2026-12-22T23:45:00+00:00");

    let discovered = vec![
        crate::multi_repo::DiscoveredRepo {
            dirs: crate::multi_repo::resolve_git_dirs(&repo_a.dir)
                .unwrap_or_else(|e| panic!("resolve a: {e}")),
            name: "alpha".to_owned(),
            relative_path: "alpha".to_owned(),
            branch_hint: Some("main".to_owned()),
        },
        crate::multi_repo::DiscoveredRepo {
            dirs: crate::multi_repo::resolve_git_dirs(&repo_b.dir)
                .unwrap_or_else(|e| panic!("resolve b: {e}")),
            name: "beta".to_owned(),
            relative_path: "beta".to_owned(),
            branch_hint: Some("main".to_owned()),
        },
    ];
    let merged = super::load_merged_log(&discovered, &GitLogFilter::default(), 50, 200);
    let summary: Vec<(&str, &str)> = merged
        .iter()
        .map(|e| (e.repo_name.as_str(), e.record.subject.as_str()))
        .collect();
    assert_eq!(
        summary,
        vec![("alpha", "a-newest"), ("beta", "b-middle"), ("alpha", "a-oldest")]
    );
    assert_eq!(merged[0].record.date.len(), 16, "expected YYYY-MM-DD HH:mm, got {:?}", merged[0].record.date);
    assert!(merged[0].record.date.contains(':'));
}

#[path = "tests/date_filter.rs"]
mod date_filter;
