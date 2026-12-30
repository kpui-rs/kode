// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 22 unit and integration tests covering every Surface 1 (Commit panel) capability:
//! multi-repo targeting & 1-click secondary repo actions, `Ctrl+Enter` submit vs `Enter` newline,
//! header `⋮` -> More + reachable Stash list/apply/pop/diff/drop, file row `Copy Path` /
//! `Show History` / `Stash`, and real pre-commit whitespace/newline checks.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_git::{DEFAULT_REPO_SCAN_DEPTH, StageCheckState, discover_workspace_repos};
use kpui::platform::{PlatformCommand, PlatformEvent};
use kpui::prelude::WindowId;

use super::actions::{CommitE2Msg, reduce_commit_e2};
use super::menus::CommitMenuKind;
use super::multi_repo_actions::{pack_repo_path, unpack_repo_path};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::git_commit::pre_commit::{
    PreCommitOptions, apply_pre_commit_checks, format_text_for_commit,
};
use crate::workbench_app::input::routing::handle_platform_input;
const MOD_CONTROL: u16 = 2;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

static NEXT_W22_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_W22_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w22-commit-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self(dir)
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
        }
        std::fs::write(path, content).unwrap_or_else(|e| panic!("write {rel}: {e}"));
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn init_repo(dir: &Path, file: &str, body: &str) {
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    git(dir, &["init", "--quiet", "-b", "main"]);
    git(dir, &["config", "user.name", "Kode W22"]);
    git(dir, &["config", "user.email", "w22@kode.local"]);
    git(dir, &["config", "core.autocrlf", "false"]);
    std::fs::write(dir.join(file), body).unwrap_or_else(|e| panic!("write: {e}"));
    git(dir, &["add", file]);
    git(dir, &["commit", "--quiet", "-m", "initial commit"]);
}

fn make_state(root: &Path) -> WorkbenchState {
    let wb = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("wb: {e}"));
    WorkbenchState::new(
        Rc::new(RefCell::new(wb)),
        WindowId::new(1, NonZeroU32::MIN),
    )
}

fn key_event(vk: u32, pressed: bool, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::new(1, NonZeroU32::MIN),
        virtual_key: vk,
        pressed,
        modifiers,
    }
}

#[test]
fn w22_codec_and_repo_path_pack_round_trip() {
    let packed = pack_repo_path(7, 123_456);
    assert_eq!(unpack_repo_path(packed), (7, 123_456));

    for msg in [
        CommitE2Msg::SwitchAndOpenDiff(packed),
        CommitE2Msg::SwitchAndToggleStageFile(packed),
        CommitE2Msg::SwitchAndToggleStageRepo(5),
        CommitE2Msg::OpenStashListMenu,
        CommitE2Msg::CloseStashDiffPreview,
        CommitE2Msg::CopyFilePath(42),
        CommitE2Msg::ShowFileHistory(99),
        CommitE2Msg::StashFile(12),
        CommitE2Msg::ToggleChecksMenu,
        CommitE2Msg::ToggleEnsureFinalNewline,
        CommitE2Msg::RunPreCommitChecksNow,
    ] {
        assert_eq!(CommitE2Msg::decode(msg.encode()), msg);
    }
}

#[test]
fn multi_repo_active_targeting_and_one_click_secondary_actions() {
    let ws = TempDir::new("multi-repo");
    let alpha = ws.0.join("repo-alpha");
    let beta = ws.0.join("repo-beta");
    init_repo(&alpha, "alpha.rs", "fn alpha() {}\n");
    init_repo(&beta, "beta.rs", "fn beta() {}\n");
    std::fs::write(alpha.join("alpha.rs"), "fn alpha() { 1; }\n").unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(beta.join("beta.rs"), "fn beta() { 2; }\n").unwrap_or_else(|e| panic!("{e}"));

    let mut state = make_state(&ws.0);
    let repos = discover_workspace_repos(&ws.0, DEFAULT_REPO_SCAN_DEPTH);
    assert_eq!(repos.len(), 2);
    state
        .controller
        .borrow_mut()
        .apply_discovered_repos(repos, Some(0), None, None);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && state.controller.borrow().git_multi_status_rev() == 0 {
        let _ = state.controller.borrow_mut().poll_async_services();
        std::thread::sleep(Duration::from_millis(5));
    }

    // Active repo root must point at repo-alpha, NOT the non-git monorepo root.
    let active_root = super::actions_ops::active_repo_root(&state).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(active_root.file_name().and_then(|n| n.to_str()), Some("repo-alpha"));

    // One-click stage on secondary sub-repo (repo-beta) switches AND stages in a single dispatch.
    let beta_path_id = state.paths.borrow_mut().intern("beta.rs");
    let packed = pack_repo_path(1, beta_path_id);
    reduce_commit_e2(&mut state, CommitE2Msg::SwitchAndToggleStageFile(packed))
        .unwrap_or_else(|e| panic!("switch+stage failed: {e}"));
    assert_eq!(state.shell.w6.git_multi.active_index, Some(1));
    let beta_group = state
        .shell
        .w6
        .git_multi
        .commit_groups
        .iter()
        .find(|g| g.repo_index == 1)
        .unwrap_or_else(|| panic!("missing beta group"));
    let beta_entry = beta_group
        .entries
        .iter()
        .find(|e| e.path() == "beta.rs")
        .unwrap_or_else(|| panic!("missing beta.rs"));
    assert_eq!(beta_entry.stage_state(), StageCheckState::FullyStaged);

    // One-click OpenDiff on repo-alpha switches back AND opens Diff for alpha.rs.
    let alpha_path_id = state.paths.borrow_mut().intern("alpha.rs");
    let alpha_packed = pack_repo_path(0, alpha_path_id);
    reduce_commit_e2(&mut state, CommitE2Msg::SwitchAndOpenDiff(alpha_packed))
        .unwrap_or_else(|e| panic!("switch+diff failed: {e}"));
    assert_eq!(state.shell.w6.git_multi.active_index, Some(0));
    assert_eq!(
        state.shell.commit_drawers.tree_nav.selected_path(),
        Some("alpha.rs")
    );

    // OpenSelectedSource resolves sub-repo path relative to workspace root.
    reduce_commit_e2(&mut state, CommitE2Msg::OpenSelectedSource)
        .unwrap_or_else(|e| panic!("open selected source failed: {e}"));
    assert!(
        state
            .controller
            .borrow()
            .active_relative_path()
            .ends_with("repo-alpha/alpha.rs"),
        "expected repo-alpha/alpha.rs, got {}",
        state.controller.borrow().active_relative_path()
    );

    // One-click StashSave works against active sub-repo (repo-alpha), not monorepo root.
    reduce_commit_e2(&mut state, CommitE2Msg::StashSave)
        .unwrap_or_else(|e| panic!("stash save failed: {e}"));
    assert_eq!(state.shell.commit_drawers.stash_items.len(), 1);
    assert_eq!(
        std::fs::read_to_string(alpha.join("alpha.rs")).unwrap_or_default(),
        "fn alpha() {}\n"
    );
}

#[test]
fn enter_inserts_newline_and_ctrl_enter_submits_commit() {
    let repo = TempDir::new("ctrl-enter");
    init_repo(&repo.0, "main.rs", "fn main() {}\n");
    repo.write("main.rs", "fn main() { let x = 1; }\n");
    git(&repo.0, &["add", "main.rs"]);

    let mut state = make_state(&repo.0);
    state.shell.activate_panel(PanelId::Commit);
    state.shell.active_input = ActiveInput::Commit;
    state.shell.commit_composer.replace_all("feat: subject", 0);
    state.shell.commit_message = state.shell.commit_composer.text().to_owned();

    // Plain Enter inserts a newline into the multi-line commit composer.
    assert!(handle_platform_input(&mut state, &key_event(0x0D, true, 0)));
    assert_eq!(state.shell.commit_composer.text(), "feat: subject\n");
    assert!(!state.controller.borrow().is_git_committing());

    // Ctrl+Enter submits CommitSelected cleanly without inserting a newline.
    handle_platform_input(&mut state, &key_event(0x11, true, 0));
    assert!(handle_platform_input(
        &mut state,
        &key_event(0x0D, true, MOD_CONTROL)
    ));
    handle_platform_input(&mut state, &key_event(0x0D, false, MOD_CONTROL));
    handle_platform_input(&mut state, &key_event(0x11, false, 0));

    assert_eq!(state.shell.commit_composer.text(), "feat: subject\n");
    assert!(
        state.controller.borrow().is_git_committing(),
        "Ctrl+Enter must start a real commit; notice={:?}",
        state.shell.notice
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && state.controller.borrow().is_git_committing() {
        let _ = state.controller.borrow_mut().poll_commit_completion();
        std::thread::sleep(Duration::from_millis(5));
    }
    let log = Command::new("git")
        .current_dir(&repo.0)
        .args(["log", "-1", "--pretty=%s"])
        .output()
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "feat: subject");
}

#[test]
fn header_more_and_stash_list_popover_keep_stash_ops_reachable() {
    let project_src = include_str!("../../project.rs");
    assert!(
        project_src.contains("CommitE2Msg::ToggleMoreMenu"),
        "Commit header overflow button must bind ToggleMoreMenu"
    );
    let menus_src = include_str!("menus.rs");
    for expected in [
        "OpenStashListMenu",
        "CopyFilePath",
        "ShowFileHistory",
        "StashFile",
    ] {
        assert!(menus_src.contains(expected), "menus.rs missing {expected}");
    }

    let repo = TempDir::new("stash-popover");
    init_repo(&repo.0, "a.txt", "v1\n");
    repo.write("a.txt", "v2\n");
    let mut state = make_state(&repo.0);

    // Save stash and open More -> StashList.
    reduce_commit_e2(&mut state, CommitE2Msg::StashSave).unwrap_or_else(|e| panic!("{e}"));
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleMoreMenu).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.commit_drawers.active_menu, CommitMenuKind::More);
    assert_eq!(state.shell.commit_drawers.stash_items.len(), 1);
    reduce_commit_e2(&mut state, CommitE2Msg::OpenStashListMenu).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        state.shell.commit_drawers.active_menu,
        CommitMenuKind::StashList
    );

    // Diff, Apply, DropPrompt, DropCancel, DropConfirm round-trip cleanly.
    reduce_commit_e2(&mut state, CommitE2Msg::StashDiff(0)).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.commit_drawers.stash_diff_preview.is_some());
    reduce_commit_e2(&mut state, CommitE2Msg::CloseStashDiffPreview)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.commit_drawers.stash_diff_preview.is_none());

    reduce_commit_e2(&mut state, CommitE2Msg::StashApply(0)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(std::fs::read_to_string(repo.0.join("a.txt")).unwrap_or_default(), "v2\n");
    assert_eq!(state.shell.commit_drawers.stash_items.len(), 1);

    reduce_commit_e2(&mut state, CommitE2Msg::StashDropPrompt(0)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.commit_drawers.pending_drop_stash, Some(0));
    reduce_commit_e2(&mut state, CommitE2Msg::StashDropCancel).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.commit_drawers.pending_drop_stash, None);
    reduce_commit_e2(&mut state, CommitE2Msg::StashDropConfirm(0)).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.commit_drawers.stash_items.is_empty());
}

#[test]
fn file_row_copy_path_show_history_and_single_file_stash_work() {
    let repo = TempDir::new("file-menu");
    init_repo(&repo.0, "one.txt", "one\n");
    repo.write("two.txt", "two\n");
    git(&repo.0, &["add", "two.txt"]);
    git(&repo.0, &["commit", "--quiet", "-m", "add two"]);
    repo.write("one.txt", "one dirty\n");
    repo.write("two.txt", "two dirty\n");

    let mut state = make_state(&repo.0);
    let one_id = state.paths.borrow_mut().intern("one.txt");
    let two_id = state.paths.borrow_mut().intern("two.txt");

    // Copy Path strips verbatim prefixes and queues SetClipboardText.
    reduce_commit_e2(&mut state, CommitE2Msg::CopyFilePath(one_id)).unwrap_or_else(|e| panic!("{e}"));
    let copied = state.pending_commands.iter().find_map(|cmd| match cmd {
        PlatformCommand::SetClipboardText { text } => Some(text.as_str()),
        _ => None,
    });
    let copied = copied.unwrap_or_else(|| panic!("expected SetClipboardText"));
    assert!(copied.ends_with("one.txt"), "copied={copied}");
    assert!(!copied.contains(r"\\?\") && !copied.contains("//?/"), "verbatim prefix leaked: {copied}");

    // Show History loads history for the right-clicked file (`two.txt`).
    reduce_commit_e2(&mut state, CommitE2Msg::ShowFileHistory(two_id))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        state.shell.commit_drawers.active_menu,
        CommitMenuKind::FileHistory {
            path: "two.txt".to_owned()
        }
    );
    assert!(
        state
            .shell
            .commit_drawers
            .file_history_entries
            .iter()
            .any(|line| line.contains("add two"))
    );

    // Single-file Stash stashes only `one.txt`, leaving `two.txt` dirty.
    reduce_commit_e2(&mut state, CommitE2Msg::StashFile(one_id)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(std::fs::read_to_string(repo.0.join("one.txt")).unwrap_or_default(), "one\n");
    assert_eq!(
        std::fs::read_to_string(repo.0.join("two.txt")).unwrap_or_default(),
        "two dirty\n"
    );
}

#[test]
fn pre_commit_checks_format_staged_files_and_skip_partial_and_binary() {
    let opts = PreCommitOptions {
        trim_trailing_ws: true,
        ensure_final_newline: true,
    };
    assert_eq!(
        format_text_for_commit("hello   \nworld\t", opts),
        "hello\nworld\n"
    );
    assert_eq!(
        format_text_for_commit("win  \r\nline\t", opts),
        "win\r\nline\r\n"
    );

    let repo = TempDir::new("pre-commit");
    init_repo(&repo.0, "clean.rs", "fn main() {}\n");
    repo.write("dirty.rs", "fn dirty() {  \n    let x = 1;\t\n}   ");
    repo.write("bin.dat", "");
    std::fs::write(repo.0.join("bin.dat"), [0_u8, 1, 2, b' ', b' '])
        .unwrap_or_else(|e| panic!("{e}"));
    git(&repo.0, &["add", "dirty.rs", "bin.dat"]);

    let summary = apply_pre_commit_checks(&repo.0, opts).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(summary.checked_files, 1);
    assert_eq!(summary.modified_files, 1);
    assert_eq!(summary.skipped_files, 1);
    assert_eq!(
        std::fs::read_to_string(repo.0.join("dirty.rs")).unwrap_or_default(),
        "fn dirty() {\n    let x = 1;\n}\n"
    );

    // Ensure menu toggles and Run Now action are wired.
    let mut state = make_state(&repo.0);
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleChecksMenu).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        state.shell.commit_drawers.active_menu,
        CommitMenuKind::PreCommitChecks
    );
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleReformatChecks)
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleEnsureFinalNewline)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.commit_composer.reformat_changed);
    assert!(state.shell.commit_composer.ensure_final_newline);
    reduce_commit_e2(&mut state, CommitE2Msg::RunPreCommitChecksNow)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.notice.is_some());
}

#[test]
fn secondary_sub_repo_row_context_menu_switches_repo_and_opens_row_menu() {
    let ws = TempDir::new("secondary-ctx-menu");
    let alpha = ws.0.join("repo-alpha");
    let beta = ws.0.join("repo-beta");
    init_repo(&alpha, "alpha.rs", "fn alpha() {}\n");
    init_repo(&beta, "beta.rs", "fn beta() {}\n");
    std::fs::write(alpha.join("alpha.rs"), "fn alpha() { 1; }\n").unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(beta.join("beta.rs"), "fn beta() { 2; }\n").unwrap_or_else(|e| panic!("{e}"));

    let mut state = make_state(&ws.0);
    let repos = discover_workspace_repos(&ws.0, DEFAULT_REPO_SCAN_DEPTH);
    state
        .controller
        .borrow_mut()
        .apply_discovered_repos(repos, Some(0), None, None);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && state.controller.borrow().git_multi_status_rev() == 0 {
        let _ = state.controller.borrow_mut().poll_async_services();
        std::thread::sleep(Duration::from_millis(5));
    }

    let beta_id = state.paths.borrow_mut().intern("beta.rs");
    let packed = pack_repo_path(1, beta_id);
    assert_eq!(
        CommitE2Msg::decode(CommitE2Msg::SwitchAndOpenRowContextMenu(packed).encode()),
        CommitE2Msg::SwitchAndOpenRowContextMenu(packed)
    );
    state.shell.diff_options_open = true;
    reduce_commit_e2(&mut state, CommitE2Msg::SwitchAndOpenRowContextMenu(packed))
        .unwrap_or_else(|e| panic!("open secondary row menu failed: {e}"));
    assert_eq!(state.shell.w6.git_multi.active_index, Some(1));
    assert!(!state.shell.diff_options_open);
    assert_eq!(
        state.shell.commit_drawers.active_menu,
        CommitMenuKind::Row {
            path: "beta.rs".to_owned()
        }
    );
    let active_root = super::actions_ops::active_repo_root(&state).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(active_root.file_name().and_then(|n| n.to_str()), Some("repo-beta"));
}
