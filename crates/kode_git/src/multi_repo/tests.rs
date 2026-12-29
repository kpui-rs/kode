// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for bounded multi-repo discovery, ignore rules, and active-file ownership routing.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{
    DEFAULT_REPO_SCAN_DEPTH, discover_workspace_repos, read_head_branch_fast, repo_owning_path,
};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

struct TempTree(PathBuf);

impl TempTree {
    fn new(label: &str) -> Self {
        let seq = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-multirepo-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        Self(dir)
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_fake_repo(path: &std::path::Path, head_content: &str) {
    let git_dir = path.join(".git");
    fs::create_dir_all(&git_dir).unwrap_or_else(|e| panic!("mkdir .git failed: {e}"));
    fs::write(git_dir.join("HEAD"), head_content)
        .unwrap_or_else(|e| panic!("write HEAD failed: {e}"));
}

#[test]
fn discovers_kpui_like_multi_repo_tree_and_skips_ignored_dirs() {
    let tree = TempTree::new("kpui_layout");
    let root = &tree.0;
    make_fake_repo(&root.join("code/kpui"), "ref: refs/heads/main\n");
    make_fake_repo(&root.join("code/kode"), "ref: refs/heads/w7/git-multirepo-async\n");
    make_fake_repo(&root.join("code/kpui-docs"), "ref: refs/heads/docs\n");
    // Ignored directories must NEVER surface as workspace repositories.
    make_fake_repo(&root.join("code/kode/target/vendored"), "ref: refs/heads/bad\n");
    make_fake_repo(&root.join("node_modules/pkg"), "ref: refs/heads/bad\n");
    make_fake_repo(&root.join("ref/winc"), "ref: refs/heads/bad\n");
    make_fake_repo(&root.join("code/.wt-kode-w7-git"), "ref: refs/heads/bad\n");

    let repos = discover_workspace_repos(root, DEFAULT_REPO_SCAN_DEPTH);
    let names: Vec<&str> = repos.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, vec!["kode", "kpui", "kpui-docs"]);

    assert_eq!(repos[0].relative_path, "code/kode");
    assert_eq!(repos[0].branch_hint.as_deref(), Some("w7/git-multirepo-async"));
    assert_eq!(repos[1].relative_path, "code/kpui");
    assert_eq!(repos[1].branch_hint.as_deref(), Some("main"));
    assert_eq!(repos[2].relative_path, "code/kpui-docs");
    assert_eq!(repos[2].branch_hint.as_deref(), Some("docs"));

    let owned = repo_owning_path(&repos, &root.join("code/kode/apps/kode/src/main.rs"));
    assert_eq!(owned.map(|r| r.name.as_str()), Some("kode"));

    let unowned = repo_owning_path(&repos, &root.join("docs/README.md"));
    assert!(unowned.is_none());
}

#[test]
fn non_git_directory_returns_empty_without_error() {
    let tree = TempTree::new("non_git");
    fs::create_dir_all(tree.0.join("src")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(tree.0.join("src/notes.txt"), "hello").unwrap_or_else(|e| panic!("{e}"));

    let repos = discover_workspace_repos(&tree.0, DEFAULT_REPO_SCAN_DEPTH);
    assert!(repos.is_empty());
}

#[test]
fn single_repo_and_detached_head_hint_resolve_cleanly() {
    let tree = TempTree::new("single_detached");
    make_fake_repo(&tree.0, "0123456789abcdef0123456789abcdef01234567\n");
    let repos = discover_workspace_repos(&tree.0, DEFAULT_REPO_SCAN_DEPTH);
    assert_eq!(repos.len(), 1);
    assert_eq!(repos[0].relative_path, ".");
    assert_eq!(repos[0].branch_hint.as_deref(), Some("detached"));
    assert_eq!(
        read_head_branch_fast(&repos[0].dirs.git_dir).as_deref(),
        Some("detached")
    );
}
