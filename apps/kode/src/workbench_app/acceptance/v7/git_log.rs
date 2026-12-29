// @author kongweiguang

//! End-to-end UI acceptance for the 1:1 3-mode Diff viewer and 3-pane bottom Git Log.

use std::path::Path;
use std::process::Command;

use kode_git::DiffCompareMode;

use super::TempWorkspace;
use super::support::{icon_sources, key, new_session, slots, subtree, texts};
use crate::icons::KodeIcon;
use crate::workbench_app::messages::{G3Command, WorkbenchMsg};
use crate::workbench_app::shell_state::{DrawerMode, PanelId};

fn run_git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("git {:?} failed: {e}", args));
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

fn init_fixture_repo(dir: &Path) {
    let has_git = dir.join(".git").exists();
    if !has_git {
        run_git(dir, &["init", "-b", "main"]);
        run_git(dir, &["config", "user.name", "Kode UI"]);
        run_git(dir, &["config", "user.email", "ui@kode.local"]);
        run_git(dir, &["config", "core.autocrlf", "false"]);
        run_git(dir, &["add", "-A"]);
        run_git(dir, &["commit", "-m", "initial fixture commit"]);
    } else {
        run_git(dir, &["config", "user.name", "Kode UI"]);
        run_git(dir, &["config", "user.email", "ui@kode.local"]);
        run_git(dir, &["config", "core.autocrlf", "false"]);
    }
    let mut lines = String::new();
    for i in 1..=28 {
        lines.push_str(&format!("fn row_{i}() {{}}\n"));
    }
    std::fs::write(dir.join("src/diff_sample.rs"), &lines)
        .unwrap_or_else(|e| panic!("write failed: {e}"));
    run_git(dir, &["add", "src/diff_sample.rs"]);
    run_git(dir, &["commit", "-m", "add diff_sample.rs"]);
    let updated = lines.replace("fn row_14() {}", "fn row_14_updated() {}");
    std::fs::write(dir.join("src/diff_sample.rs"), updated)
        .unwrap_or_else(|e| panic!("write updated failed: {e}"));
}

#[test]
fn git_log_bottom_panel_renders_three_panes_and_eight_icon_rail() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    init_fixture_repo(workspace.root());
    let mut session = new_session(&workspace, 1440.0, 900.0);
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Git))
        .unwrap_or_else(|error| panic!("Git panel open failed: {error}"));
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::GitLogRefresh))
        .unwrap_or_else(|error| panic!("Git log refresh failed: {error}"));

    let root = subtree(&session, key("kode/git_log/root"));
    assert!(!root.is_empty(), "3-pane Git Log root must be emitted");

    let rail = subtree(&session, key("kode/git_log/root").child(1));
    let rail_buttons = rail
        .iter()
        .filter(|slot| slot.binding != kpui::prelude::Slot::NONE_INDEX)
        .count();
    assert_eq!(
        rail_buttons, 10,
        "far-left 34px Winc vertical rail must render exactly 10 action buttons, found {rail_buttons}"
    );

    let all_text = texts(&session, &root);
    let refs_tpl = crate::workbench_app::i18n::tr_args(
        "git-log-refs-heading",
        &[("count", kode_core::i18n::ArgValue::Str("__N__"))],
    );
    let refs_prefix = refs_tpl.split("__N__").next().unwrap_or("");
    assert!(all_text.iter().any(|t| t.starts_with(refs_prefix)));
    assert!(!all_text.iter().any(|t| t == ".*"), "non-Winc .* chip must be removed");
    assert!(!all_text.iter().any(|t| t == "Cc"), "non-Winc Cc chip must be removed");
    assert!(!all_text.iter().any(|t| t.contains("HEAD (Current Branch)")), "HEAD section must be removed");
    assert!(all_text.iter().any(|t| t.contains("add diff_sample.rs")));
    assert!(
        all_text.iter().any(|t| t.contains("file changed") || t.contains("files changed")),
        "details pane must render Winc changed-files header"
    );
    assert!(
        all_text.iter().any(|t| t == "Click")
            && all_text.iter().any(|t| t == "Diff")
            && all_text.iter().any(|t| t == "R-Click")
            && all_text.iter().any(|t| t == "Menu")
            && all_text.iter().any(|t| t == "Tab")
            && all_text.iter().any(|t| t == "Files"),
        "details pane must render concise pinned 24px shortcut footer"
    );

    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::GitLogToggleDetails))
        .unwrap_or_else(|error| panic!("GitLogToggleDetails failed: {error}"));
    assert!(subtree(&session, key("kode/git_log/root").child(7)).is_empty());
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::GitLogToggleDetails))
        .unwrap_or_else(|error| panic!("GitLogToggleDetails restore failed: {error}"));

    session
        .dispatch_message(WorkbenchMsg::GitConsole)
        .unwrap_or_else(|error| panic!("Git console tab switch failed: {error}"));
    let console = subtree(&session, key("kode/git_console/root"));
    assert!(!console.is_empty());
    let console_text = texts(&session, &console);
    let console_header = crate::workbench_app::i18n::tr("git-log-console-header");
    assert!(console_text.iter().any(|t| t.contains(&console_header)));
    assert!(
        console_text.iter().any(|t| t.contains("git log")),
        "console tab must record audit entries"
    );
}

#[test]
fn diff_viewer_triggers_546_drawer_threshold_below_boundary() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    init_fixture_repo(workspace.root());
    let mut session = new_session(&workspace, 1440.0, 540.0);
    {
        let mut controller = session.controller.borrow_mut();
        controller
            .git_log_mut()
            .open_diff_path("src/diff_sample.rs", DiffCompareMode::HeadVsWorktree)
            .unwrap_or_else(|error| panic!("open diff failed: {error}"));
        controller.sync_diff_active();
        assert!(controller.is_diff_toolbar_active());
    }
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Git))
        .unwrap_or_else(|error| panic!("Git open failed: {error}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("frame sync failed: {error}"));
    let mode = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state read failed: {error}"))
        .0
        .shell
        .drawer_mode_with_diff(540.0, true);
    assert_eq!(mode, DrawerMode::Split);
}

fn assert_diff_toolbar_icons(session: &super::support::Session, toolbar: &[kpui::prelude::Slot]) {
    let toolbar_sources = icon_sources(session, toolbar);
    for required in [
        KodeIcon::ArrowUp,
        KodeIcon::ArrowDown,
        KodeIcon::ArrowLeft,
        KodeIcon::ArrowRight,
        KodeIcon::Close,
        KodeIcon::DiffSideBySide,
        KodeIcon::DiffTopBottom,
        KodeIcon::DiffUnified,
        KodeIcon::IgnoreWhitespace,
    ] {
        assert!(
            toolbar_sources.contains(&required.source()),
            "missing icon source {required:?}"
        );
    }
}

#[test]
fn diff_viewer_has_icon_only_toolbar_and_rejects_head_worktree_stage() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    init_fixture_repo(workspace.root());
    let mut session = new_session(&workspace, 1440.0, 900.0);
    {
        let mut controller = session.controller.borrow_mut();
        controller
            .git_log_mut()
            .open_diff_path("src/diff_sample.rs", DiffCompareMode::HeadVsWorktree)
            .unwrap_or_else(|error| panic!("open diff failed: {error}"));
        controller.sync_diff_active();
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|error| panic!("frame sync failed: {error}"));

    let toolbar = subtree(&session, key("kode/diff/toolbar"));
    assert_diff_toolbar_icons(&session, &toolbar);
    let toolbar_text = texts(&session, &toolbar);
    let mode_wt = crate::workbench_app::i18n::tr("git-diff-mode-worktree");
    let readonly = crate::workbench_app::i18n::tr("git-diff-readonly");
    assert!(toolbar_text.iter().any(|t| t == "HEAD"));
    assert!(toolbar_text.iter().any(|t| t == &mode_wt));
    assert!(toolbar_text.iter().any(|t| t == &readonly));
    assert!(
        !toolbar_text
            .iter()
            .any(|t| t == "左右" || t == "上下" || t == "统一")
    );

    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffStageActiveHunk))
        .unwrap_or_else(|error| panic!("dispatch failed: {error}"));
    let notice = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state read failed: {error}"))
        .0
        .shell
        .notice
        .clone()
        .unwrap_or_default();
    assert!(
        notice.contains("forbidden"),
        "expected stage rejection notice, got: {notice}"
    );
    for cmd in [
        G3Command::DiffLayoutTopBottom,
        G3Command::DiffLayoutUnified,
        G3Command::DiffLayoutSideBySide,
        G3Command::DiffToggleIgnoreWhitespace,
    ] {
        session
            .dispatch_message(WorkbenchMsg::G3(cmd))
            .unwrap_or_else(|error| panic!("layout cmd {cmd:?} failed: {error}"));
    }
    assert!(!slots(&session).is_empty());
    session
        .dispatch_message(WorkbenchMsg::G3(G3Command::DiffClose))
        .unwrap_or_else(|error| panic!("close diff failed: {error}"));
    assert!(!session.controller.borrow().is_diff_toolbar_active());
}
