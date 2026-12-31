// @author kongweiguang
#![deny(unsafe_code)]

//! Consolidated Commit capability tests: multi-repo targeting & 1-click actions,
//! `Ctrl+Enter` vs `Enter`, More/Stash popover, file row actions, pre-commit checks,
//! and secondary sub-repo row context menus.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use kode_git::{DEFAULT_REPO_SCAN_DEPTH, StageCheckState, discover_workspace_repos};
use kpui::platform::{PlatformCommand, PlatformEvent};
use kpui::prelude::WindowId;

use super::actions::{CommitE2Msg, reduce_commit_e2};
use super::menus::CommitMenuKind;
use super::multi_repo_actions::{pack_repo_path, unpack_repo_path};
use crate::test_support::{TempWorkspace, run_git};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::git_commit::pre_commit::{
    PreCommitOptions, apply_pre_commit_checks, format_text_for_commit,
};
use crate::workbench_app::input::routing::handle_platform_input;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

const MOD_CONTROL: u16 = 2;

fn init_repo(dir: &Path, file: &str, body: &str) {
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    run_git(dir, &["init", "--quiet", "-b", "main"]);
    run_git(dir, &["config", "user.name", "kongweiguang"]);
    run_git(dir, &["config", "user.email", "240524885@qq.com"]);
    run_git(dir, &["config", "core.autocrlf", "false"]);
    std::fs::write(dir.join(file), body).unwrap_or_else(|e| panic!("write: {e}"));
    run_git(dir, &["add", file]);
    run_git(dir, &["commit", "--quiet", "-m", "initial commit"]);
}

fn make_state(root: &Path) -> WorkbenchState {
    let wb = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("wb: {e}"));
    WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::new(1, NonZeroU32::MIN))
}

fn key_event(vk: u32, pressed: bool, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput { window: WindowId::new(1, NonZeroU32::MIN), virtual_key: vk, pressed, modifiers }
}

fn wait_multi_rev(state: &WorkbenchState) {
    let dl = Instant::now() + Duration::from_secs(10);
    while Instant::now() < dl && state.controller.borrow().git_multi_status_rev() == 0 {
        let _ = state.controller.borrow_mut().poll_async_services();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn commit_caps_codec_and_multi_repo_targeting_and_secondary_ctx_menu() {
    let packed = pack_repo_path(7, 123_456);
    assert_eq!(unpack_repo_path(packed), (7, 123_456));
    for msg in [
        CommitE2Msg::SwitchAndOpenDiff(packed),
        CommitE2Msg::SwitchAndToggleStageFile(packed),
        CommitE2Msg::SwitchAndToggleStageRepo(5),
        CommitE2Msg::SwitchAndOpenRowContextMenu(packed),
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

    let ws = TempWorkspace::new("multi-repo-caps");
    let (alpha, beta) = (ws.path().join("repo-alpha"), ws.path().join("repo-beta"));
    init_repo(&alpha, "alpha.rs", "fn alpha() {}\n");
    init_repo(&beta, "beta.rs", "fn beta() {}\n");
    std::fs::write(alpha.join("alpha.rs"), "fn alpha() { 1; }\n").unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(beta.join("beta.rs"), "fn beta() { 2; }\n").unwrap_or_else(|e| panic!("{e}"));

    let mut state = make_state(ws.path());
    let repos = discover_workspace_repos(ws.path(), DEFAULT_REPO_SCAN_DEPTH);
    assert_eq!(repos.len(), 2);
    state.controller.borrow_mut().apply_discovered_repos(repos, Some(0), None, None);
    wait_multi_rev(&state);

    assert_eq!(super::actions_ops::active_repo_root(&state).unwrap_or_else(|e| panic!("{e}")).file_name().and_then(|n| n.to_str()), Some("repo-alpha"));
    let beta_id = state.paths.borrow_mut().intern("beta.rs");
    reduce_commit_e2(&mut state, CommitE2Msg::SwitchAndToggleStageFile(pack_repo_path(1, beta_id))).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.w6.git_multi.active_index, Some(1));
    assert_eq!(state.shell.w6.git_multi.commit_groups.iter().find(|g| g.repo_index == 1).unwrap_or_else(|| panic!("beta group")).entries.iter().find(|e| e.path() == "beta.rs").unwrap_or_else(|| panic!("beta.rs")).stage_state(), StageCheckState::FullyStaged);

    let alpha_id = state.paths.borrow_mut().intern("alpha.rs");
    reduce_commit_e2(&mut state, CommitE2Msg::SwitchAndOpenDiff(pack_repo_path(0, alpha_id))).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((state.shell.w6.git_multi.active_index, state.shell.commit_drawers.tree_nav.selected_path()), (Some(0), Some("alpha.rs")));
    reduce_commit_e2(&mut state, CommitE2Msg::OpenSelectedSource).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.controller.borrow().active_relative_path().ends_with("repo-alpha/alpha.rs"));

    state.shell.diff_options_open = true;
    reduce_commit_e2(&mut state, CommitE2Msg::SwitchAndOpenRowContextMenu(pack_repo_path(1, beta_id))).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.git_multi.active_index == Some(1) && !state.shell.diff_options_open && state.shell.commit_drawers.active_menu == CommitMenuKind::Row { path: "beta.rs".to_owned() });
    assert_eq!(super::actions_ops::active_repo_root(&state).unwrap_or_else(|e| panic!("{e}")).file_name().and_then(|n| n.to_str()), Some("repo-beta"));

    reduce_commit_e2(&mut state, CommitE2Msg::SwitchAndOpenDiff(pack_repo_path(0, alpha_id))).unwrap_or_else(|e| panic!("{e}"));
    reduce_commit_e2(&mut state, CommitE2Msg::StashSave).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.commit_drawers.stash_items.len(), 1);
    assert_eq!(std::fs::read_to_string(alpha.join("alpha.rs")).unwrap_or_default(), "fn alpha() {}\n");
}

#[test]
fn enter_inserts_newline_and_ctrl_enter_submits_commit() {
    let ws = TempWorkspace::new("ctrl-enter");
    init_repo(ws.path(), "main.rs", "fn main() {}\n");
    ws.write("main.rs", "fn main() { let x = 1; }\n");
    run_git(ws.path(), &["add", "main.rs"]);
    let mut state = make_state(ws.path());
    state.shell.activate_panel(PanelId::Commit);
    state.shell.active_input = ActiveInput::Commit;
    state.shell.commit_composer.replace_all("feat: subject", 0);
    state.shell.commit_message = "feat: subject".to_owned();

    assert!(handle_platform_input(&mut state, &key_event(0x0D, true, 0)));
    assert!(state.shell.commit_composer.text() == "feat: subject\n" && !state.controller.borrow().is_git_committing());
    handle_platform_input(&mut state, &key_event(0x11, true, 0));
    assert!(handle_platform_input(&mut state, &key_event(0x0D, true, MOD_CONTROL)));
    handle_platform_input(&mut state, &key_event(0x0D, false, MOD_CONTROL));
    handle_platform_input(&mut state, &key_event(0x11, false, 0));
    assert!(state.controller.borrow().is_git_committing());
    let dl = Instant::now() + Duration::from_secs(10);
    while Instant::now() < dl && state.controller.borrow().is_git_committing() {
        let _ = state.controller.borrow_mut().poll_commit_completion();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(run_git(ws.path(), &["log", "-1", "--pretty=%s"]).trim(), "feat: subject");
}

#[test]
fn header_more_stash_popover_row_actions_and_pre_commit_checks() {
    assert!(include_str!("../../project.rs").contains("CommitE2Msg::ToggleMoreMenu"));
    let menus_src = include_str!("menus.rs");
    for expected in ["OpenStashListMenu", "CopyFilePath", "ShowFileHistory", "StashFile"] {
        assert!(menus_src.contains(expected));
    }
    let ws = TempWorkspace::new("stash-and-checks");
    init_repo(ws.path(), "one.txt", "one\n");
    ws.write("two.txt", "two\n");
    run_git(ws.path(), &["add", "two.txt"]);
    run_git(ws.path(), &["commit", "--quiet", "-m", "add two"]);
    ws.write("one.txt", "one dirty\n");
    ws.write("two.txt", "two dirty\n");

    let mut state = make_state(ws.path());
    let one_id = state.paths.borrow_mut().intern("one.txt");
    let two_id = state.paths.borrow_mut().intern("two.txt");
    reduce_commit_e2(&mut state, CommitE2Msg::CopyFilePath(one_id)).unwrap_or_else(|e| panic!("{e}"));
    let copied = state.pending_commands.iter().find_map(|c| match c { PlatformCommand::SetClipboardText { text } => Some(text.as_str()), _ => None }).unwrap_or_else(|| panic!("expected clipboard"));
    assert!(copied.ends_with("one.txt") && !copied.contains(r"\\?\") && !copied.contains("//?/"));
    reduce_commit_e2(&mut state, CommitE2Msg::ShowFileHistory(two_id)).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.commit_drawers.active_menu == CommitMenuKind::FileHistory { path: "two.txt".to_owned() } && state.shell.commit_drawers.file_history_entries.iter().any(|l| l.contains("add two")));
    reduce_commit_e2(&mut state, CommitE2Msg::StashFile(one_id)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((std::fs::read_to_string(ws.path().join("one.txt")).unwrap_or_default().as_str(), std::fs::read_to_string(ws.path().join("two.txt")).unwrap_or_default().as_str()), ("one\n", "two dirty\n"));

    reduce_commit_e2(&mut state, CommitE2Msg::ToggleMoreMenu).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.commit_drawers.active_menu, CommitMenuKind::More);
    reduce_commit_e2(&mut state, CommitE2Msg::OpenStashListMenu).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.commit_drawers.active_menu, CommitMenuKind::StashList);
    reduce_commit_e2(&mut state, CommitE2Msg::StashDiff(0)).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.commit_drawers.stash_diff_preview.is_some());
    reduce_commit_e2(&mut state, CommitE2Msg::CloseStashDiffPreview).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.commit_drawers.stash_diff_preview.is_none());
    reduce_commit_e2(&mut state, CommitE2Msg::StashApply(0)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.commit_drawers.stash_items.len(), 1);
    reduce_commit_e2(&mut state, CommitE2Msg::StashDropPrompt(0)).unwrap_or_else(|e| panic!("{e}"));
    reduce_commit_e2(&mut state, CommitE2Msg::StashDropCancel).unwrap_or_else(|e| panic!("{e}"));
    reduce_commit_e2(&mut state, CommitE2Msg::StashDropConfirm(0)).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.commit_drawers.stash_items.is_empty());

    let opts = PreCommitOptions { trim_trailing_ws: true, ensure_final_newline: true };
    assert_eq!(format_text_for_commit("hello   \nworld\t", opts), "hello\nworld\n");
    assert_eq!(format_text_for_commit("win  \r\nline\t", opts), "win\r\nline\r\n");
    ws.write("dirty.rs", "fn dirty() {  \n    let x = 1;\t\n}   ");
    std::fs::write(ws.path().join("bin.dat"), [0_u8, 1, 2, b' ', b' ']).unwrap_or_else(|e| panic!("{e}"));
    run_git(ws.path(), &["add", "dirty.rs", "bin.dat"]);
    let summary = apply_pre_commit_checks(ws.path(), opts).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((summary.checked_files, summary.modified_files, summary.skipped_files), (1, 1, 1));
    assert_eq!(std::fs::read_to_string(ws.path().join("dirty.rs")).unwrap_or_default(), "fn dirty() {\n    let x = 1;\n}\n");
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleChecksMenu).unwrap_or_else(|e| panic!("{e}"));
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleReformatChecks).unwrap_or_else(|e| panic!("{e}"));
    reduce_commit_e2(&mut state, CommitE2Msg::ToggleEnsureFinalNewline).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.commit_composer.reformat_changed && state.shell.commit_composer.ensure_final_newline);
    reduce_commit_e2(&mut state, CommitE2Msg::RunPreCommitChecksNow).unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.notice.is_some());
}
