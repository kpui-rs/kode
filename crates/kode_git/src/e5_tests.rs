// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic real-git integration tests for WP-E5: branch prefs/fuzzy scoring,
//! conflict-safe stash lifecycle, linked worktrees, remotes/tags CRUD, and live blame.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{
    BRANCH_PREFS_FILENAME, BranchGroup, BranchPrefs, GitCliRepo, LiveBlameCache,
    RECENT_BRANCH_CAP, StashPopOutcome, StashSaveOptions, add_remote, add_worktree,
    compute_blame_with_contents, create_tag, default_worktree_sibling_path, delete_local_tag,
    group_branch_prefix, list_remotes, list_stashes, list_tags, list_worktrees, lock_worktree,
    pop_stash, remove_remote, remove_worktree, rename_remote, save_stash, score_branch_query,
    set_remote_url, stash_diff, unlock_worktree,
};

static E5_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempRepo {
    root: PathBuf,
    extra_cleanup: Vec<PathBuf>,
}

impl TempRepo {
    fn new(label: &str) -> Self {
        let seq = E5_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-wp-e5-{label}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let repo = Self {
            root: dir,
            extra_cleanup: Vec::new(),
        };
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.name", "Alice"]);
        repo.git(&["config", "user.email", "alice@example.com"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?} failed to run: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn write(&self, rel: &str, text: &str) {
        let full = self.root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent failed: {e}"));
        }
        fs::write(&full, text.as_bytes()).unwrap_or_else(|e| panic!("write failed: {e}"));
    }

    fn open(&self) -> GitCliRepo {
        GitCliRepo::open(&self.root).unwrap_or_else(|e| panic!("open repo failed: {e}"))
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        for path in self.extra_cleanup.drain(..) {
            let _ = fs::remove_dir_all(path);
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn commit_all(repo: &TempRepo, msg: &str) {
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", msg]);
}

#[test]
fn branch_prefs_atomic_roundtrip_and_fuzzy_rank() {
    let tmp = TempRepo::new("prefs");
    tmp.write("a.txt", "hello\n");
    commit_all(&tmp, "init");
    let repo = tmp.open();

    let mut prefs = BranchPrefs::default();
    assert!(prefs.toggle_favorite("refs/heads/main"));
    for i in 0..7 {
        prefs.record_recent(&format!("refs/heads/b{i}"));
    }
    assert_eq!(prefs.recent.len(), RECENT_BRANCH_CAP);
    prefs.ignore_revs = true;
    prefs
        .save_to_common_dir(repo.common_dir())
        .unwrap_or_else(|e| panic!("save prefs failed: {e}"));
    assert!(repo.common_dir().join(BRANCH_PREFS_FILENAME).is_file());

    let loaded = BranchPrefs::load_from_common_dir(repo.common_dir())
        .unwrap_or_else(|e| panic!("load prefs failed: {e}"));
    assert_eq!(loaded, prefs);
    assert_eq!(
        loaded.classify_group("refs/heads/main", BranchGroup::Local),
        BranchGroup::Favorites
    );
    assert_eq!(
        loaded.classify_group("refs/heads/b6", BranchGroup::Local),
        BranchGroup::Recent
    );
    assert_eq!(group_branch_prefix("feature/git-suite"), Some(("feature", "git-suite")));

    let s_exact = score_branch_query("feat", "feat").unwrap_or(0);
    let s_prefix = score_branch_query("feature/x", "feat").unwrap_or(0);
    let s_boundary = score_branch_query("team/feature-1", "feat").unwrap_or(0);
    let s_subseq = score_branch_query("f-e-a-t-other", "feat").unwrap_or(0);
    assert!(s_exact > s_prefix);
    assert!(s_prefix > s_boundary);
    assert!(s_boundary > s_subseq);
}

#[test]
fn stash_and_worktree_lifecycle() {
    let mut tmp = TempRepo::new("stash-wt");
    tmp.write("file.txt", "line1\nline2\n");
    commit_all(&tmp, "initial");
    let repo = tmp.open();

    // Save stash with untracked file and inspect diff.
    tmp.write("file.txt", "line1\nstashed_change\n");
    tmp.write("untracked.txt", "new note\n");
    let _ = save_stash(
        &repo,
        &StashSaveOptions {
            message: "wip save".to_owned(),
            include_untracked: true,
            keep_index: false,
        },
    )
    .unwrap_or_else(|e| panic!("save stash failed: {e}"));
    let stashes = list_stashes(&repo).unwrap_or_else(|e| panic!("list stashes failed: {e}"));
    assert_eq!(stashes.len(), 1);
    assert_eq!(stashes[0].selector, "stash@{0}");
    let diff = stash_diff(&repo, "stash@{0}").unwrap_or_else(|e| panic!("stash diff: {e}"));
    assert!(diff.contains("stashed_change"));

    // Dirty preflight blocks overlapping local edit.
    tmp.write("file.txt", "line1\nlocal_conflicting\n");
    let blocked = pop_stash(&repo, "stash@{0}", false)
        .unwrap_or_else(|e| panic!("preflight pop failed: {e}"));
    assert!(matches!(blocked, StashPopOutcome::DirtyPreflightBlocked { .. }));

    // Commit conflicting edit so forced apply produces a real conflict; stash MUST be preserved!
    commit_all(&tmp, "conflict base");
    let outcome = pop_stash(&repo, "stash@{0}", true)
        .unwrap_or_else(|e| panic!("forced pop failed: {e}"));
    assert!(
        matches!(outcome, StashPopOutcome::ConflictPreservedStash { .. }),
        "expected conflict outcome, got {outcome:?}"
    );
    let still_there = list_stashes(&repo).unwrap_or_else(|e| panic!("list after conflict: {e}"));
    assert_eq!(still_there.len(), 1, "stash must NOT be dropped on conflict");
    // Reset conflicted working tree cleanly before worktree checks.
    tmp.git(&["reset", "--hard", "HEAD"]);

    // Linked worktree creation uses a `.git` file (not a directory) and shares common_dir!
    let wt_path = default_worktree_sibling_path(&tmp.root, "feat/wt");
    tmp.extra_cleanup.push(wt_path.clone());
    add_worktree(&repo, &wt_path, "feat/wt", true)
        .unwrap_or_else(|e| panic!("add worktree failed: {e}"));
    assert!(wt_path.join(".git").is_file(), "linked worktree .git must be a file");
    let wt_repo = GitCliRepo::open(&wt_path).unwrap_or_else(|e| panic!("open linked wt: {e}"));
    assert_eq!(
        fs::canonicalize(wt_repo.common_dir()).ok(),
        fs::canonicalize(repo.common_dir()).ok()
    );
    let prefs = BranchPrefs::load_from_common_dir(wt_repo.common_dir())
        .unwrap_or_else(|e| panic!("load shared prefs from linked wt: {e}"));
    assert_eq!(prefs, BranchPrefs::default());

    let listed = list_worktrees(&repo).unwrap_or_else(|e| panic!("list worktrees: {e}"));
    assert_eq!(listed.len(), 2);
    lock_worktree(&repo, &wt_path, Some("testing")).unwrap_or_else(|e| panic!("lock wt: {e}"));
    unlock_worktree(&repo, &wt_path).unwrap_or_else(|e| panic!("unlock wt: {e}"));
    remove_worktree(&repo, &wt_path, false).unwrap_or_else(|e| panic!("remove wt: {e}"));
    assert_eq!(list_worktrees(&repo).unwrap_or_default().len(), 1);
}

#[test]
fn remotes_and_tags_crud_lifecycle() {
    let tmp = TempRepo::new("remotes-tags");
    tmp.write("README.md", "ok\n");
    commit_all(&tmp, "root");
    let repo = tmp.open();

    add_remote(&repo, "upstream", "https://example.com/a.git")
        .unwrap_or_else(|e| panic!("add remote: {e}"));
    set_remote_url(&repo, "upstream", "https://example.com/b.git", None)
        .unwrap_or_else(|e| panic!("set remote url: {e}"));
    rename_remote(&repo, "upstream", "origin2").unwrap_or_else(|e| panic!("rename remote: {e}"));
    let remotes = list_remotes(&repo).unwrap_or_else(|e| panic!("list remotes: {e}"));
    assert_eq!(remotes.len(), 1);
    assert_eq!(remotes[0].name, "origin2");
    assert_eq!(remotes[0].fetch_url, "https://example.com/b.git");
    remove_remote(&repo, "origin2").unwrap_or_else(|e| panic!("remove remote: {e}"));
    assert!(list_remotes(&repo).unwrap_or_default().is_empty());

    create_tag(&repo, "v0.1.0", "HEAD", None).unwrap_or_else(|e| panic!("light tag: {e}"));
    create_tag(&repo, "v1.0.0", "HEAD", Some("release"))
        .unwrap_or_else(|e| panic!("annotated tag: {e}"));
    let tags = list_tags(&repo).unwrap_or_else(|e| panic!("list tags: {e}"));
    assert_eq!(tags.len(), 2);
    assert!(tags.iter().any(|t| t.name == "v1.0.0" && t.annotated));
    delete_local_tag(&repo, "v0.1.0").unwrap_or_else(|e| panic!("delete tag: {e}"));
    assert_eq!(list_tags(&repo).unwrap_or_default().len(), 1);
}

#[test]
fn live_blame_interpolation_and_idle_refresh() {
    let tmp = TempRepo::new("blame");
    let body = (1..=10).map(|i| format!("line {i}\n")).collect::<String>();
    tmp.write("src.rs", &body);
    commit_all(&tmp, "add 10 lines");
    let repo = tmp.open();

    let lines = compute_blame_with_contents(&repo, "src.rs", &body, true)
        .unwrap_or_else(|e| panic!("blame failed: {e}"));
    assert_eq!(lines.len(), 10);
    assert_eq!(lines[4].author.as_ref(), "Alice");
    let original_line5_oid = lines[4].oid.clone();

    let mut cache = LiveBlameCache::new(1, 1, lines.clone());
    let stale_gen = cache.idle_timer_gen;
    // Insert 3 lines at 1-based line 5.
    cache.apply_line_edit(5, 0, 3);
    assert_eq!(cache.lines.len(), 13);
    for line_no in 5..=7 {
        assert!(
            cache.line(line_no).is_some_and(|l| l.is_uncommitted()),
            "inserted line {line_no} must be marked uncommitted"
        );
    }
    assert_eq!(
        cache.line(8).map(|l| &l.oid),
        Some(&original_line5_oid),
        "old line 5 must shift to line 8"
    );
    // Stale async result from before edit must be dropped.
    assert!(!cache.replace_if_current(stale_gen, 2, 1, lines.clone()));
    // Matching generation swaps cleanly.
    let fresh_gen = cache.idle_timer_gen;
    assert!(cache.replace_if_current(fresh_gen, 2, 1, lines));
    let _ = Path::new("src.rs");
}

#[test]
fn blame_large_file_over_128kb_streams_without_pipe_deadlock() {
    let tmp = TempRepo::new("blame-large");
    let line_template = "let value_sample_padding_for_pipe_buffer = 1234567890_u64;\n";
    let line_count = 3_000_usize;
    let body = line_template.repeat(line_count);
    assert!(body.len() > 128 * 1024, "fixture must exceed 128 KiB");
    tmp.write("large.rs", &body);
    commit_all(&tmp, "add large file");
    let repo = tmp.open();

    let lines = compute_blame_with_contents(&repo, "large.rs", &body, false)
        .unwrap_or_else(|e| panic!("large blame failed: {e}"));
    assert_eq!(lines.len(), line_count);
    assert_eq!(lines[0].author.as_ref(), "Alice");
    assert_eq!(lines[line_count - 1].author.as_ref(), "Alice");
}
