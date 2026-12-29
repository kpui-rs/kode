// @author kongweiguang
#![deny(unsafe_code)]

//! Integration & stress tests for Wave 7 multi-repo discovery, async non-blocking Git Log,
//! stale-generation discarding, and calm non-Git empty states.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::super::KodeWorkbench;
use kode_git::{DEFAULT_REPO_SCAN_DEPTH, discover_workspace_repos};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w7-git-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn init_commit_repo(dir: &Path, filename: &str) {
    fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir repo: {e}"));
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init", "-b", "main"]);
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "user.name", "Test"]);
    fs::write(dir.join(filename), "initial\n").unwrap_or_else(|e| panic!("write: {e}"));
    run(&["add", filename]);
    run(&["commit", "-m", "initial"]);
}

#[test]
fn multi_repo_discovery_hydrates_switches_and_follows_tabs() {
    let tmp = TempDir::new("multirepo");
    let root = &tmp.0;
    init_commit_repo(&root.join("code/kpui"), "lib.rs");
    init_commit_repo(&root.join("code/kode"), "main.rs");
    init_commit_repo(&root.join("code/kpui-docs"), "README.md");
    fs::create_dir_all(root.join("target/fake/.git")).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(root.join("ref/winc/.git")).unwrap_or_else(|e| panic!("{e}"));

    let mut wb = KodeWorkbench::new_skeleton(root).unwrap_or_else(|e| panic!("{e}"));
    wb.start_background_hydration();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let _ = wb.poll_async_services();
        if !wb.is_startup_hydrating() && wb.discovered_repo_count() == 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(wb.discovered_repo_count(), 3);
    assert_eq!(wb.active_repo_index(), Some(0));

    // Auto-follow switches active repo when opening a file inside another discovered repo.
    wb.follow_repo_for_path(&root.join("code/kpui-docs/README.md"));
    assert_eq!(wb.active_repo_index(), Some(2));
    assert!(wb.switch_active_git_repo(1));
    assert_eq!(wb.active_repo_index(), Some(1));
}

#[test]
fn rapid_20x_async_git_log_toggles_and_switches_never_block_ui_thread() {
    let tmp = TempDir::new("rapid_async");
    let root = &tmp.0;
    init_commit_repo(&root.join("code/repo-a"), "a.rs");
    init_commit_repo(&root.join("code/repo-b"), "b.rs");

    let repos = discover_workspace_repos(root, DEFAULT_REPO_SCAN_DEPTH);
    assert_eq!(repos.len(), 2);

    let mut wb = KodeWorkbench::new_skeleton(root).unwrap_or_else(|e| panic!("{e}"));
    wb.apply_discovered_repos(repos, Some(0), None, None);

    for step in 0..20 {
        let started = Instant::now();
        let target = step % 2;
        let _ = wb.select_git_log_repo(Some(target));
        wb.git_log_mut().refresh_async();
        wb.git_log_mut().toggle_regex_async();
        wb.git_log_mut().toggle_case_async();
        wb.git_log_mut().clear_filters_async();
        let elapsed_ms = started.elapsed().as_millis();
        assert!(
            elapsed_ms < 16,
            "UI-thread git log dispatch exceeded 16ms budget at step {step}: {elapsed_ms}ms"
        );
    }

    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let _ = wb.poll_async_services();
        if !wb.git_log().git_log_projection().loading
            && !wb.git_log().git_log_projection().commits.is_empty()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let view = wb.git_log().git_log_projection();
    assert!(!view.loading);
    assert!(view.available);
    assert!(!view.commits.is_empty());
}

#[test]
fn non_git_directory_finishes_with_zero_repos_and_not_stuck_loading() {
    let tmp = TempDir::new("non_git");
    fs::write(tmp.0.join("notes.txt"), "plain folder").unwrap_or_else(|e| panic!("{e}"));

    let mut wb = KodeWorkbench::new_skeleton(&tmp.0).unwrap_or_else(|e| panic!("{e}"));
    wb.start_background_hydration();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let _ = wb.poll_async_services();
        if !wb.is_startup_hydrating() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(wb.discovered_repo_count(), 0);
    let view = wb.git_log_view_data();
    assert!(!view.available);
    assert!(!view.loading, "non-Git workspace must NOT remain stuck loading");
    assert_ne!(wb.git.branch(), "No repository");
}

fn wait_and_expand_repos(wb: &mut KodeWorkbench, dirs: &[&str]) -> Vec<crate::explorer::ExplorerRow> {
    let root_deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < root_deadline {
        let _ = wb.poll_explorer();
        let rows = wb.explorer_projected_rows("");
        if dirs.iter().all(|d| rows.iter().any(|r| r.path == *d)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    for dir in dirs {
        wb.expand_directory(dir)
            .unwrap_or_else(|e| panic!("expand {dir}: {e}"));
    }
    let expand_deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < expand_deadline {
        let _ = wb.poll_explorer();
        let rows = wb.explorer_projected_rows("");
        let has_alpha = rows.iter().any(|r| r.path.replace('\\', "/") == "repo-alpha/modified_alpha.rs");
        let has_beta = rows.iter().any(|r| r.path.replace('\\', "/") == "repo-beta/modified_beta.ts");
        if has_alpha && has_beta {
            return rows;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    wb.explorer_projected_rows("")
}

#[test]
fn multi_repo_explorer_aggregates_git_statuses_across_all_sub_repos() {
    use kode_core::workspace::GitFileStatus;

    let tmp = TempDir::new("explorer_agg");
    let root = &tmp.0;
    init_commit_repo(&root.join("repo-alpha"), "modified_alpha.rs");
    init_commit_repo(&root.join("repo-beta"), "modified_beta.ts");
    fs::write(root.join("repo-beta/clean_beta.ts"), "export const ok = true;\n").unwrap_or_else(|e| panic!("{e}"));
    for args in [&["add", "clean_beta.ts"][..], &["commit", "-m", "add clean"][..]] {
        let out = Command::new("git").current_dir(root.join("repo-beta")).args(args).output().unwrap_or_else(|e| panic!("{e}"));
        assert!(out.status.success(), "git {args:?} failed");
    }
    fs::write(root.join("repo-alpha/modified_alpha.rs"), "changed alpha\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(root.join("repo-alpha/untracked_alpha.rs"), "new alpha\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(root.join("repo-beta/modified_beta.ts"), "changed beta\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(root.join("repo-beta/untracked_beta.md"), "new beta\n").unwrap_or_else(|e| panic!("{e}"));

    let mut wb = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("wb init: {e}"));
    let repos = discover_workspace_repos(root, DEFAULT_REPO_SCAN_DEPTH);
    assert_eq!(repos.len(), 2);
    wb.apply_discovered_repos(repos, Some(0), None, None);

    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let _ = wb.poll_async_services();
        if wb.git_multi.status_rev() > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(wb.git_multi.status_rev() > 0);
    let rows = wait_and_expand_repos(&mut wb, &["repo-alpha", "repo-beta"]);
    let dump: Vec<(String, GitFileStatus, Option<&str>)> = rows.iter().map(|r| (r.path.clone(), r.status, r.badge)).collect();
    let find = |rel: &str| rows.iter().find(|r| r.path.replace('\\', "/") == rel).map(|r| (r.status, r.badge));
    assert_eq!(find("repo-alpha/modified_alpha.rs"), Some((GitFileStatus::Modified, Some("M"))), "rows={dump:?}");
    assert_eq!(find("repo-alpha/untracked_alpha.rs"), Some((GitFileStatus::Untracked, Some("U"))), "rows={dump:?}");
    assert_eq!(find("repo-beta/modified_beta.ts"), Some((GitFileStatus::Modified, Some("M"))), "rows={dump:?}");
    assert_eq!(find("repo-beta/untracked_beta.md"), Some((GitFileStatus::Untracked, Some("U"))), "rows={dump:?}");
    assert_eq!(find("repo-beta/clean_beta.ts"), Some((GitFileStatus::Clean, None)), "rows={dump:?}");
}
