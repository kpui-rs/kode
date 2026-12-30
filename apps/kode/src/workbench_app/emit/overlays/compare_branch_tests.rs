// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end tests for Wave 40 `Compare with Branch…`, context-menu wiring, and picker focus.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_git::DiffCompareMode;
use kpui::platform::PlatformEvent;
use kpui::prelude::WindowId;

use super::super::context_menu::EditorContextAction;
use super::{open_for_active_file, open_for_path, short_branch_label};
use crate::explorer::ops::ExplorerMenuAction;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::quick_open::QuickOpenAction;
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::ActiveInput;

static SEQ: AtomicU64 = AtomicU64::new(1);

struct TempRepo(PathBuf);

impl TempRepo {
    fn new(label: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w40-compare-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let repo = Self(dir);
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.name", "Tester"]);
        repo.git(&["config", "user.email", "tester@example.com"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn git(&self, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.0)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn write(&self, rel: &str, text: &str) {
        let full = self.0.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
        }
        fs::write(full, text.as_bytes()).unwrap_or_else(|e| panic!("write: {e}"));
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn key_press(state: &mut WorkbenchState, vk: u32) {
    let _ = handle_platform_event(
        state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: vk,
            pressed: true,
            modifiers: 0,
        },
    );
}

fn type_text(state: &mut WorkbenchState, text: &str) {
    let _ = handle_platform_event(
        state,
        &PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: text.to_owned(),
            from_ime: false,
        },
    );
}

#[test]
fn compare_with_branch_wiring_and_short_label() {
    assert_eq!(short_branch_label("refs/heads/feature/demo"), "feature/demo");
    assert_eq!(short_branch_label("refs/remotes/origin/main"), "origin/main");
    assert_eq!(EditorContextAction::decode(9), EditorContextAction::CompareWithBranch);
    assert_eq!(EditorContextAction::decode(10), EditorContextAction::CompareBranchDismiss);
    assert_eq!(EditorContextAction::decode(10_003), EditorContextAction::CompareBranchSelect(3));
    assert_eq!(
        EditorContextAction::PluginItem(2).encode(),
        102,
        "plugin item encoding must remain unchanged"
    );
    assert!(
        crate::explorer::ops::EXPLORER_CONTEXT_MENU
            .iter()
            .any(|d| d.action == ExplorerMenuAction::CompareWithBranch)
    );
    let cmds = crate::workbench_app::quick_open::commands_catalog::resolved_commands();
    let entry = cmds.iter().find(|c| c.id == "git.compare_branch");
    assert_eq!(entry.map(|c| c.action), Some(QuickOpenAction::GitCompareWithBranch));
}

#[test]
fn compare_with_branch_filters_selects_and_opens_readonly_sbs_diff_against_worktree() {
    let repo = TempRepo::new("sbs");
    repo.write("src/app.rs", "fn main() {\n    let v = 1;\n}\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", "main base"]);
    repo.git(&["checkout", "-b", "feature/alt"]);
    repo.write("src/app.rs", "fn main() {\n    let v = 42;\n}\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", "alt change"]);
    repo.git(&["checkout", "main"]);
    // Dirty worktree differs from both branches.
    repo.write("src/app.rs", "fn main() {\n    let v = 99;\n}\n");

    let mut wb = KodeWorkbench::new(&repo.0).unwrap_or_else(|e| panic!("open wb: {e}"));
    wb.open_file("src/app.rs").unwrap_or_else(|e| panic!("open file: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    state.shell.active_input = ActiveInput::Terminal;

    // Open picker from active file -> filter "alt" -> first Esc clears filter, second closes & restores focus.
    open_for_active_file(&mut state);
    assert!(state.shell.w6.compare_branch.open);
    type_text(&mut state, "alt");
    assert_eq!(state.shell.w6.compare_branch.query, "alt");
    key_press(&mut state, 0x1B);
    assert!(state.shell.w6.compare_branch.query.is_empty());
    assert!(state.shell.w6.compare_branch.open);
    key_press(&mut state, 0x1B);
    assert!(!state.shell.w6.compare_branch.open);
    assert_eq!(state.shell.active_input, ActiveInput::Terminal);

    // Reopen via Explorer path, filter "alt", press Enter -> opens read-only RefVsWorktree diff.
    open_for_path(&mut state, "src/app.rs");
    type_text(&mut state, "alt");
    key_press(&mut state, 0x0D);
    assert!(!state.shell.w6.compare_branch.open);
    assert_eq!(state.shell.active_input, ActiveInput::Terminal);

    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert!(toasts.iter().any(|t| t.severity == ToastSeverity::Info));

    let c = state.controller.borrow();
    let (_, mode) = c
        .git_log()
        .active_diff_target()
        .unwrap_or_else(|| panic!("expected active diff"));
    assert_eq!(
        mode,
        DiffCompareMode::RefVsWorktree {
            git_ref: "refs/heads/feature/alt".to_owned(),
        }
    );
    let proj = c
        .git_log()
        .diff_projection()
        .unwrap_or_else(|| panic!("expected diff projection"));
    assert_eq!(proj.left_badge, "feature/alt");
    assert!(!proj.allows_stage);
    assert!(!proj.allows_revert);
    assert_eq!(proj.hunk_count, 1);
    let has_42 = proj.rows.iter().any(|r| format!("{r:?}").contains("let v = 42;"));
    let has_99 = proj.rows.iter().any(|r| format!("{r:?}").contains("let v = 99;"));
    assert!(has_42 && has_99, "expected branch (42) vs worktree (99) lines");
}

#[test]
fn compare_with_branch_impact_snapshot_invalidates_overlay_on_open_filter_nav_and_dismiss() {
    use crate::workbench_app::messages::impact::ImpactSnapshot;

    let repo = TempRepo::new("impact");
    repo.write("src/app.rs", "fn main() {}\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", "base"]);
    repo.git(&["branch", "feature/one"]);
    repo.git(&["branch", "feature/two"]);

    let wb = KodeWorkbench::new(&repo.0).unwrap_or_else(|e| panic!("open wb: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);

    let s_closed = ImpactSnapshot::capture(&state);
    assert_eq!(state.shell.w6.compare_branch.impact_hash(), 0);

    open_for_path(&mut state, "src/app.rs");
    let s_open = ImpactSnapshot::capture(&state);
    assert_ne!(s_closed.overlay_sig, s_open.overlay_sig, "open must change overlay_sig");

    type_text(&mut state, "feature/");
    let s_typed = ImpactSnapshot::capture(&state);
    assert_ne!(s_open.overlay_sig, s_typed.overlay_sig, "typing must change overlay_sig");

    key_press(&mut state, 0x28); // Down
    let s_nav = ImpactSnapshot::capture(&state);
    assert_ne!(s_typed.overlay_sig, s_nav.overlay_sig, "Down must change overlay_sig");

    key_press(&mut state, 0x1B); // Esc 1 clears filter query
    let s_cleared = ImpactSnapshot::capture(&state);
    assert_ne!(s_nav.overlay_sig, s_cleared.overlay_sig, "Esc clear must change overlay_sig");

    key_press(&mut state, 0x1B); // Esc 2 dismisses picker
    let s_dismissed = ImpactSnapshot::capture(&state);
    assert_eq!(state.shell.w6.compare_branch.impact_hash(), 0);
    assert_ne!(
        s_cleared.overlay_sig, s_dismissed.overlay_sig,
        "Esc dismiss must change overlay_sig"
    );
}
