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

fn init_probe_file(repo_dir: &Path, nested_rel: &str) {
    let probe = repo_dir.join(nested_rel);
    if let Some(parent) = probe.parent() {
        fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir probe: {e}"));
    }
    fs::write(&probe, "# line 1\n# line 2\n").unwrap_or_else(|e| panic!("write base: {e}"));
    for args in [&["add", nested_rel][..], &["commit", "-m", "add probe"][..]] {
        let out = Command::new("git")
            .current_dir(repo_dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(out.status.success(), "git {args:?} failed");
    }
    fs::write(&probe, "# line 1 modified\n# line 2\n# line 3\n")
        .unwrap_or_else(|e| panic!("write mod: {e}"));
}

fn assert_commit_group_never_empties(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    nested_rel: &str,
    label: &str,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut saw_settled = false;
    while Instant::now() < deadline {
        let _ = state.controller.borrow_mut().poll_async_services();
        let _ = super::sync_git_multi_ui(state);
        let multi = &state.shell.w6.git_multi;
        assert!(multi.is_multi_repo(), "{label}: lost multi-repo state");
        let has_probe = multi.commit_groups.iter().any(|g| {
            g.repo_name == "repo-beta" && g.entries.iter().any(|e| e.path() == nested_rel)
        });
        assert!(
            has_probe,
            "{label}: commit tree emptied to No changes across repositories: {:?}",
            multi.commit_groups
        );
        let c = state.controller.borrow();
        if c.git_multi.open_rx.is_none()
            && !c.git.is_updating()
            && !c.git.commit_entries().is_empty()
        {
            saw_settled = true;
            break;
        }
        drop(c);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(saw_settled, "{label}: async refresh did not settle");
}

fn wait_for_beta_probe(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    nested_rel: &str,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let _ = state.controller.borrow_mut().poll_async_services();
        let _ = super::sync_git_multi_ui(state);
        let has_probe = state.shell.w6.git_multi.commit_groups.iter().any(|g| {
            g.repo_name == "repo-beta" && g.entries.iter().any(|e| e.path() == nested_rel)
        });
        if has_probe {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for repo-beta commit group to populate");
}

fn assert_async_diff_populates(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    nested_rel: &str,
) {
    let diff_deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < diff_deadline {
        let _ = state.controller.borrow_mut().poll_async_services();
        let populated = state
            .controller
            .borrow()
            .git_log()
            .diff_projection()
            .is_some_and(|p| p.path == nested_rel && !p.rows.is_empty() && (p.added_lines > 0 || p.removed_lines > 0));
        if populated {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let proj = state
        .controller
        .borrow()
        .git_log()
        .diff_projection()
        .unwrap_or_else(|| panic!("expected populated async diff projection"));
    assert_eq!(proj.path, nested_rel);
    assert!(
        !proj.rows.is_empty() && (proj.added_lines > 0 || proj.removed_lines > 0),
        "async diff worker must populate rows for {nested_rel}: added={} removed={} rows={}",
        proj.added_lines,
        proj.removed_lines,
        proj.rows.len()
    );
}

fn assert_close_cancels_in_flight_diff_open(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    beta_idx: usize,
    nested_rel: &str,
) {
    let mut c = state.controller.borrow_mut();
    let root_beta = c.git_multi.repos[beta_idx].dirs.worktree_root.clone();
    c.git_log_mut().open_diff_path_async(
        root_beta,
        nested_rel.to_owned(),
        None,
        kode_git::DiffCompareMode::IndexVsWorktree,
        true,
    );
    c.git_log_mut().close_diff();
    c.sync_diff_active();
    let _ = c.git_log_mut().drain_async_git_until_idle(Duration::from_secs(5));
    assert!(
        !c.git_log().is_diff_active() && !c.is_diff_toolbar_active(),
        "stale async diff completion must not resurrect a closed Diff tab"
    );
}

#[test]
fn multi_repo_ctrl_d_and_switch_open_diff_preserve_commit_tree_across_async_refreshes() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use kpui::platform::PlatformEvent;
    use kpui::types::WindowId;

    use crate::workbench_app::controller::git_multi_repo::force_sync_git_multi_ui;
    use crate::workbench_app::emit::project::commit::actions::{CommitE2Msg, reduce_commit_e2};
    use crate::workbench_app::input::routing::handle_platform_input;
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::shell_state::{ActiveInput, PanelId};

    const MOD_CONTROL: u16 = 2;

    let tmp = TempDir::new("w31_multirepo_diff");
    let root = &tmp.0;
    let nested_rel = "tests/visual/wave26_plugins_and_pillars_probe.ps1";
    init_commit_repo(&root.join("repo-alpha"), "alpha.rs");
    init_commit_repo(&root.join("repo-beta"), "beta.rs");
    init_probe_file(&root.join("repo-beta"), nested_rel);

    let repos = discover_workspace_repos(root, DEFAULT_REPO_SCAN_DEPTH);
    assert_eq!(repos.len(), 2);
    let alpha_idx = repos.iter().position(|r| r.name == "repo-alpha").unwrap_or_else(|| panic!("missing repo-alpha"));
    let beta_idx = repos.iter().position(|r| r.name == "repo-beta").unwrap_or_else(|| panic!("missing repo-beta"));

    let wb = KodeWorkbench::new_skeleton(root).unwrap_or_else(|e| panic!("wb: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    state.shell.activate_panel(PanelId::Commit);
    state.shell.panel_focus = Some(PanelId::Commit);
    state.shell.active_input = ActiveInput::Editor;
    state.shell.w6.explorer_tree_focused = false;
    state.controller.borrow_mut().apply_discovered_repos(repos, Some(alpha_idx), None, None);
    wait_for_beta_probe(&mut state, nested_rel);

    // Clicking a nested file row in the inactive dirty repo triggers async SwitchAndOpenDiff.
    let path_id = state.paths.borrow_mut().intern(nested_rel);
    let packed = ((beta_idx as u64) & 0xffff) | (path_id << 16);
    let click_started = Instant::now();
    reduce_commit_e2(&mut state, CommitE2Msg::SwitchAndOpenDiff(packed))
        .unwrap_or_else(|e| panic!("switch_and_open_diff: {e}"));
    let click_elapsed_ms = click_started.elapsed().as_millis();
    assert!(click_elapsed_ms < 50, "SwitchAndOpenDiff stalled UI thread: {click_elapsed_ms}ms");
    assert!(state.controller.borrow().is_diff_toolbar_active());
    assert_eq!(state.controller.borrow().git_log().diff_layout(), kode_git::DiffViewLayout::SideBySide);
    assert_commit_group_never_empties(&mut state, nested_rel, "after SwitchAndOpenDiff");
    assert_async_diff_populates(&mut state, nested_rel);
    assert_close_cancels_in_flight_diff_open(&mut state, beta_idx, nested_rel);

    // Pressing Ctrl+D in the focused Commit panel re-opens Diff and preserves commit_groups.
    {
        let mut c = state.controller.borrow_mut();
        c.request_git_async_refresh();
        c.spawn_multi_repo_summaries();
    }
    state.shell.commit_drawers.tree_nav.select_path(nested_rel);
    assert!(handle_platform_input(
        &mut state,
        &PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x44, pressed: true, modifiers: MOD_CONTROL },
    ));
    assert!(state.controller.borrow().is_diff_toolbar_active());
    assert_commit_group_never_empties(&mut state, nested_rel, "after Commit Ctrl+D");

    // Deterministic check: syncing right after repo switch before snapshot arrival keeps cached rows.
    {
        let mut c = state.controller.borrow_mut();
        assert!(c.switch_active_git_repo(alpha_idx));
        assert!(c.switch_active_git_repo(beta_idx));
        let root_beta = c.git_multi.repos[beta_idx].dirs.worktree_root.clone();
        let opened = kode_git::GitCliRepo::open(&root_beta).ok();
        let svc = c.git_service.clone();
        c.git_multi.open_rx = None;
        c.git.set_repo_and_service(opened, svc);
        assert!(c.git.commit_entries().is_empty());
        assert!(!c.sync_active_repo_multi_cache());
        assert!(c.git_multi.cached_entries.get(&root_beta).is_some_and(|e| e.iter().any(|item| item.path() == nested_rel)));
    }
    force_sync_git_multi_ui(&mut state);
    assert!(state.shell.w6.git_multi.commit_groups.iter().any(|g| {
        g.repo_name == "repo-beta" && g.entries.iter().any(|e| e.path() == nested_rel)
    }));
}
