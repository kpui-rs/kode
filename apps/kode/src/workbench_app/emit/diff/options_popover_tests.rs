// @author kongweiguang
#![cfg(test)]
#![deny(unsafe_code)]

//! Tests covering the interactive Diff `⚙` Options popover, a11y menu items, and dismissal paths.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kode_git::{DiffCompareMode, DiffViewLayout};
use kpui::prelude::{HeadlessHost, Px, SemanticRole, Size, WindowId};

use super::options_popover::fold_summary;
use super::{DIFF_CMD_TOGGLE_ALL_FOLDS, DIFF_CMD_TOGGLE_OPTIONS, DIFF_CMD_TOGGLE_WORD_WRAP};
use crate::fixture::{WorkbenchSession, create_workbench_runtime_with_settings};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::input::routing::handle_escape;
use crate::workbench_app::messages::impact::{ImpactSnapshot, diff_impact_snapshots};
use crate::workbench_app::messages::{Command, G3Command, WorkbenchMsg, WorkbenchState};
use crate::workbench_app::regions::RegionMask;
use crate::workbench_app::shell_state::SettingsState;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn temp_diff_session(label: &str) -> (std::path::PathBuf, WorkbenchSession<HeadlessHost>) {
    let dir = std::env::temp_dir().join(format!(
        "kode-w22-diff-opts-{label}-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let run_git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(out.status.success(), "git {args:?} failed");
    };
    let original: String = (0..40).map(|i| format!("let line_{i} = {i};\n")).collect();
    fs::write(dir.join("main.rs"), &original).unwrap_or_else(|e| panic!("write: {e}"));
    run_git(&["init"]);
    run_git(&["config", "user.email", "test@example.com"]);
    run_git(&["config", "user.name", "Test"]);
    run_git(&["add", "main.rs"]);
    run_git(&["commit", "-m", "init"]);
    let edited = original.replace("let line_1 = 1;", "let line_1 = 999;");
    fs::write(dir.join("main.rs"), &edited).unwrap_or_else(|e| panic!("edit: {e}"));
    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        c.git_log_mut()
            .open_diff_path("main.rs", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff: {e}"));
        c.sync_diff_active();
    }
    (dir, session)
}

fn collect_editor_a11y(session: &WorkbenchSession<HeadlessHost>) -> Vec<(SemanticRole, String)> {
    let scope = session.scopes.editor;
    let slots = session.runtime.kernel().committed_scope_slots(scope).unwrap_or(&[]);
    (0..slots.len())
        .filter_map(|i| {
            session
                .runtime
                .kernel()
                .committed_a11y(scope, i as u32)
                .map(|(role, name)| (role, name.to_owned()))
        })
        .collect()
}

#[test]
fn diff_options_popover_emits_menu_items() {
    let (dir, mut session) = temp_diff_session("popover-menu");
    assert_eq!(Command::decode(DIFF_CMD_TOGGLE_OPTIONS), WorkbenchMsg::G3(G3Command::DiffToggleOptions));
    assert_eq!(Command::decode(DIFF_CMD_TOGGLE_ALL_FOLDS), WorkbenchMsg::G3(G3Command::DiffToggleAllFolds));
    assert_eq!(Command::decode(DIFF_CMD_TOGGLE_WORD_WRAP), WorkbenchMsg::G3(G3Command::DiffToggleWordWrap));

    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("frame closed: {e}"));
    let opts_label = tr("git-diff-options-a11y");
    let closed_nodes = collect_editor_a11y(&session);
    assert!(closed_nodes.iter().any(|(r, l)| *r == SemanticRole::Button && l == &opts_label));
    assert!(!closed_nodes.iter().any(|(r, l)| *r == SemanticRole::Menu && l == &opts_label));

    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffToggleOptions))
        .unwrap_or_else(|e| panic!("open options: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("frame open: {e}"));
    let open_nodes = collect_editor_a11y(&session);
    assert!(open_nodes.iter().any(|(r, l)| *r == SemanticRole::Menu && l == &opts_label));
    for key in [
        "git-diff-opt-side-by-side",
        "git-diff-opt-unified",
        "git-diff-opt-top-bottom",
        "git-diff-opt-ignore-ws",
        "git-diff-opt-soft-wrap",
    ] {
        let lbl = tr(key);
        assert!(
            open_nodes.iter().any(|(r, name)| *r == SemanticRole::MenuItem && name == &lbl),
            "missing Diff Options menu item: {key} ({lbl})"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn diff_options_commands_toggle_and_dismiss_cleanly() {
    let (dir, mut session) = temp_diff_session("toggle-dismiss");
    for msg in [
        WorkbenchMsg::G3(G3Command::DiffToggleOptions),
        WorkbenchMsg::G3(G3Command::DiffLayoutUnified),
    ] {
        session.dispatch_message(msg).unwrap_or_else(|e| panic!("dispatch: {e}"));
    }
    assert_eq!(session.controller.borrow().git_log().diff_layout(), DiffViewLayout::Unified);
    for msg in [
        WorkbenchMsg::G3(G3Command::DiffLayoutTopBottom),
        WorkbenchMsg::G3(G3Command::DiffToggleIgnoreWhitespace),
        WorkbenchMsg::G3(G3Command::DiffToggleWordWrap),
    ] {
        session.dispatch_message(msg).unwrap_or_else(|e| panic!("dispatch: {e}"));
    }
    assert_eq!(session.controller.borrow().git_log().diff_layout(), DiffViewLayout::TopBottom);
    let proj = session
        .controller
        .borrow()
        .git_log()
        .diff_projection()
        .unwrap_or_else(|| panic!("missing projection"));
    assert!(proj.ignore_whitespace && proj.word_wrap);

    let (has_folds, initially_collapsed) = fold_summary(&proj.rows);
    if has_folds {
        assert!(initially_collapsed);
        session.dispatch_message(WorkbenchMsg::G3(G3Command::DiffToggleAllFolds)).unwrap_or_else(|e| panic!("{e}"));
        let expanded = session.controller.borrow().git_log().diff_projection().unwrap_or_else(|| panic!("proj"));
        assert!(!fold_summary(&expanded.rows).1);
        session.dispatch_message(WorkbenchMsg::G3(G3Command::DiffToggleAllFolds)).unwrap_or_else(|e| panic!("{e}"));
        let recollapsed = session.controller.borrow().git_log().diff_projection().unwrap_or_else(|| panic!("proj"));
        assert!(fold_summary(&recollapsed.rows).1);
    }

    let mut state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
    let closed_snap = ImpactSnapshot::capture(&state);
    state.shell.diff_options_open = true;
    let open_snap = ImpactSnapshot::capture(&state);
    assert!(diff_impact_snapshots(&closed_snap, &open_snap).contains(RegionMask::EDITOR));
    assert!(handle_escape(&mut state));
    assert!(!state.shell.diff_options_open);

    session.dispatch_message(WorkbenchMsg::G3(G3Command::DiffClose)).unwrap_or_else(|e| panic!("{e}"));
    assert!(!session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.diff_options_open);
    let _ = fs::remove_dir_all(&dir);
}
