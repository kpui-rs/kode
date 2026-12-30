// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 37 tests covering multi-repo `Show File History`, inline blame cache, and branch/tag modals.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_git::GitLogFilter;
use kpui::host::HeadlessHost;
use kpui::prelude::{Px, SemanticRole, Size, WindowId};

use crate::workbench_app::emit::bottom::git_log::log_models::TagPromptState;
use crate::workbench_app::emit::overlays::context_menu::EditorContextAction;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::quick_open::QuickOpenAction;
use crate::workbench_app::quick_open::commands_catalog::resolved_commands;
use crate::workbench_app::services::notification_classify::classify_legacy_notice;
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(1);

fn init_git_repo(dir: &Path, file: &str, body: &str) {
    fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir {}: {e}", dir.display()));
    let full = dir.join(file);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
    }
    fs::write(&full, body).unwrap_or_else(|e| panic!("write: {e}"));
    for args in [
        vec!["init", "-b", "main"],
        vec!["config", "user.email", "t@example.com"],
        vec!["config", "user.name", "Tester"],
        vec!["add", "."],
        vec!["commit", "--quiet", "-m", "initial commit"],
    ] {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git: {e}"));
        assert!(
            out.status.success(),
            "git failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn w37_file_history_resolves_deepest_subrepo_and_clears_stale_filters() {
    let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);
    let ws = std::env::temp_dir().join(format!("kode-w37-multirepo-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&ws);
    let repo_a = ws.join("repo-a");
    let repo_b = ws.join("repo-b");
    init_git_repo(&repo_a, "src/lib.rs", "pub fn a() {}\n");
    init_git_repo(&repo_b, "src/app.rs", "pub fn b() {}\n");

    let mut log = crate::workbench_app::controller::GitLogController::new(repo_a.clone());
    log.e4.workspace_root = ws.clone();
    log.e4.discovered_repos = vec![
        ("repo-a".to_owned(), repo_a),
        ("repo-b".to_owned(), repo_b.clone()),
    ];
    log.reset_paginator_filter(GitLogFilter {
        branch: Some("feature".to_owned()),
        author: Some("Someone".to_owned()),
        ..GitLogFilter::default()
    });

    let shown = log
        .open_file_history_for_path(&ws, "repo-b/src/app.rs")
        .unwrap_or_else(|e| panic!("open_file_history_for_path: {e}"));
    assert_eq!(shown, "src/app.rs");
    assert_eq!(log.e4.repo_filter_root.as_deref(), Some(repo_b.as_path()));
    assert_eq!(log.e4.selected_repo_section, Some((1, kode_git::GitRefKind::Head)));
    assert_eq!(log.active_filter().path.as_deref(), Some("src/app.rs"));
    assert_eq!(log.active_filter().branch, None);
    assert_eq!(log.active_filter().author, None);

    assert!(log.open_file_history_for_path(&ws, "/outside-dir/foo.rs").is_err());
    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn w37_file_history_wiring_explorer_editor_and_palette() {
    let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);
    let ws = std::env::temp_dir().join(format!("kode-w37-hist-ui-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&ws);
    init_git_repo(&ws, "src/demo.rs", "pub fn demo() {}\n");

    assert_eq!(EditorContextAction::decode(8), EditorContextAction::ShowFileHistory);
    let cmd = resolved_commands().iter().find(|c| c.id == "git.file_history");
    assert_eq!(cmd.map(|c| c.action), Some(QuickOpenAction::GitShowFileHistory));

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::default(),
        host,
        &ws,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    let file_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .paths
        .borrow_mut()
        .intern("src/demo.rs");
    session
        .dispatch_message(WorkbenchMsg::OpenExplorerMenu(file_id))
        .unwrap_or_else(|e| panic!("open explorer menu: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ExplorerMenuAction(
            crate::explorer::ops::ExplorerMenuAction::ShowFileHistory as u64,
        ))
        .unwrap_or_else(|e| panic!("show file history: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        assert!(st.0.shell.bottom.open);
        assert_eq!(st.0.shell.bottom.active, PanelId::Git);
        assert!(st.0.shell.git_filter_bar_open);
        assert_eq!(
            st.0.controller.borrow().git_log().active_filter().path.as_deref(),
            Some("src/demo.rs")
        );
    }
    drop(session);
    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn w37_branch_tag_creation_notices_classify_as_success() {
    assert_eq!(
        classify_legacy_notice("Created branch feat/w37"),
        ToastSeverity::Success
    );
    assert_eq!(
        classify_legacy_notice("Created and switched to branch feat/w37"),
        ToastSeverity::Success
    );
    assert_eq!(
        classify_legacy_notice("Created tag v1.0.0 at abc1234"),
        ToastSeverity::Success
    );
    assert_eq!(
        classify_legacy_notice("Creating tag v1.0.0 at abc1234…"),
        ToastSeverity::Info
    );
    assert_eq!(
        classify_legacy_notice("已创建分支 feat/w37"),
        ToastSeverity::Success
    );
    assert_eq!(
        classify_legacy_notice("已在 abc1234 创建标签 v1.0.0"),
        ToastSeverity::Success
    );
    assert_eq!(
        classify_legacy_notice("正在 abc1234 创建标签 v1.0.0…"),
        ToastSeverity::Info
    );
}

fn collect_overlay_roles(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
) -> Vec<(SemanticRole, String)> {
    let overlay = session.scopes.overlay;
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(overlay)
        .unwrap_or(&[]);
    slots
        .iter()
        .enumerate()
        .filter_map(|(idx, _)| {
            session
                .runtime
                .kernel()
                .committed_a11y(overlay, idx as u32)
                .map(|(r, n)| (r, n.to_owned()))
        })
        .collect()
}

#[test]
fn w37_branch_tag_modal_a11y_and_focus() {
    let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);
    let ws = std::env::temp_dir().join(format!("kode-w37-tag-modal-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&ws);
    init_git_repo(&ws, "demo.rs", "fn main() {}\n");

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::default(),
        host,
        &ws,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    {
        let mut wb = session.controller.borrow_mut();
        wb.git_log_mut().w9.tag_prompt = Some(TagPromptState {
            target_oid: "abc1234567890".to_owned(),
            short_oid: "abc1234".to_owned(),
            repo_root: ws.clone(),
            repo_gen: wb.git_log().repo_gen(),
            input: String::new(),
            error: Some("bad ref".to_owned()),
        });
    }
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild: {e}"));
    let roles = collect_overlay_roles(&session);
    assert!(
        roles.iter().any(|(r, n)| *r == SemanticRole::Dialog && n.contains("abc1234")),
        "roles={roles:?}"
    );
    assert!(
        roles.iter().any(|(r, _)| *r == SemanticRole::TextBox),
        "roles={roles:?}"
    );
    let create_lbl = crate::workbench_app::i18n::tr("git-w22-tag-prompt-create");
    assert!(
        roles.iter().any(|(r, n)| *r == SemanticRole::Button && n == &create_lbl),
        "roles={roles:?}"
    );

    // Dismiss New Tag modal before testing New Branch shortcut.
    session.controller.borrow_mut().git_log_mut().cancel_tag_prompt();
    let mut state = crate::workbench_app::messages::WorkbenchState::new(
        std::rc::Rc::clone(&session.controller),
        WindowId::INVALID,
    );
    state.shell.activate_panel(PanelId::Git);
    state.shell.panel_focus = Some(PanelId::Git);
    state.shell.w6.explorer_tree_focused = false;
    state.shell.new_branch_name = "stale".to_owned();
    {
        let mut wb = state.controller.borrow_mut();
        wb.git_log_mut().refresh().unwrap_or_else(|e| panic!("{e}"));
        let head_h = wb.git_log().git_log_projection().commits[0].handle;
        wb.git_log_mut().select_commit(head_h).unwrap_or_else(|e| panic!("{e}"));
    }
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut state,
        &kpui::platform::PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x4E,
            pressed: true,
            modifiers: 2 | 4, // MOD_CONTROL | MOD_ALT
        },
    ));
    assert!(state.shell.new_branch_open);
    assert_eq!(state.shell.active_input, ActiveInput::NewBranch);
    assert!(state.shell.new_branch_name.is_empty());
    drop(session);
    let _ = fs::remove_dir_all(&ws);
}
