// @author kongweiguang

//! Isolation regression tests for the topmost overlay wheel and Esc dispatcher.

use std::cell::RefCell;
use std::fs;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_lsp::{CompletionEditItem, TextEdit, Utf8Position, Utf8Range};
use kpui::platform::PlatformEvent;
use kpui::prelude::{Point, Px, WindowId};

use super::{TopmostOverlay, resolve_topmost, try_handle_topmost_overlay};
use crate::workbench_app::KodeWorkbench;
use crate::workbench_app::input::{dismiss_overlays, handle_platform_event};
use crate::workbench_app::lsp::real_ops::{CodeActionEntry, WorkspaceSymbolEntry};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::quick_open::QuickOpenMode;
use crate::workbench_app::shell_state::{ActiveInput, PanelId, PopupKind};

static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(1);

const VK_BACK: u32 = 0x08;
const VK_ESCAPE: u32 = 0x1B;

fn temp_workspace(label: &str, lines: usize) -> std::path::PathBuf {
    let seq = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "kode-w5-overlay-{label}-{}-{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    let mut body = String::new();
    for i in 0..lines {
        body.push_str(&format!("let line_{i:03}: usize = {i};\n"));
    }
    fs::write(dir.join("main.rs"), body).unwrap_or_else(|e| panic!("write: {e}"));
    dir
}

/// Builds a live headless state with a 200-line Editor and a 200-row Explorer.
fn state_with_200_lines_and_rows(label: &str) -> (WorkbenchState, std::path::PathBuf) {
    let dir = temp_workspace(label, 200);
    let git_dir = dir.join("repo");
    fs::create_dir_all(&git_dir).unwrap_or_else(|e| panic!("mkdir repo: {e}"));
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .current_dir(&git_dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(status.status.success(), "git {args:?} failed");
    };
    git(&["init"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    fs::write(git_dir.join("main.rs"), "fn main() {}\n")
        .unwrap_or_else(|e| panic!("write repo main.rs: {e}"));
    git(&["add", "main.rs"]);
    git(&["commit", "-m", "init"]);
    for idx in 0..6 {
        git(&["branch", &format!("feature/{idx}")]);
    }
    // Point the fixture's Git worktree at the created 7-branch repo.
    let repo_git = git_dir.join(".git");
    fs::rename(&repo_git, dir.join(".git")).unwrap_or_else(|e| panic!("move fixture .git: {e}"));
    let rows_dir = dir.join("src");
    fs::create_dir_all(&rows_dir).unwrap_or_else(|e| panic!("mkdir src: {e}"));
    for i in 0..200 {
        fs::write(rows_dir.join(format!("row_{i:03}.txt")), "x")
            .unwrap_or_else(|e| panic!("write row: {e}"));
    }
    let mut controller =
        KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("controller init failed: {e}"));
    controller
        .open_file("main.rs")
        .unwrap_or_else(|e| panic!("open main.rs: {e}"));
    controller.set_wake_handle(crate::fixture::host::AsyncWakeHandle::default());
    controller
        .expand_directory("src")
        .unwrap_or_else(|e| panic!("expand src: {e}"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while controller.explorer_total_rows("") < 200 && std::time::Instant::now() < deadline {
        let _ = controller.poll_async_services();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);
    state.shell.viewport_width = 1280.0;
    state.shell.viewport_height = 820.0;
    state.shell.active_input = ActiveInput::Editor;
    (state, dir)
}

fn wheel(delta_y: f32) -> PlatformEvent {
    PlatformEvent::PointerWheel {
        window: WindowId::INVALID,
        delta: Point::new(Px(0.0), Px(delta_y)),
    }
}

fn key(vk: u32) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: vk,
        pressed: true,
        modifiers: 0,
    }
}

/// Dispatches a wheel event through the full platform handler and asserts zero leakage.
fn assert_wheel_isolated(state: &mut WorkbenchState, delta_y: f32) {
    let editor_before = state.controller.borrow().active_view_state().scroll_line;
    let explorer_before = state.shell.w6.scroll.explorer;
    handle_platform_event(state, &wheel(delta_y));
    assert_eq!(
        state.controller.borrow().active_view_state().scroll_line,
        editor_before,
        "Editor scroll_line leaked through topmost overlay"
    );
    assert_eq!(
        state.shell.w6.scroll.explorer, explorer_before,
        "Explorer scroll leaked through topmost overlay"
    );
}

fn baseline_wheel_moves_underlying_panes(state: &mut WorkbenchState) {
    let editor_before = state.controller.borrow().active_view_state().scroll_line;
    assert!(
        state.controller.borrow().active_line_count() >= 200,
        "Editor must contain 200 lines in the baseline fixture"
    );
    assert_eq!(state.shell.w6.scroll.explorer, 0);
    assert!(
        state.controller.borrow().explorer_total_rows("") >= 200,
        "Explorer must contain 200 rows in the baseline fixture (got {})",
        state.controller.borrow().explorer_total_rows("")
    );
    state.shell.w6.scroll.explorer = 0;
    let _ = crate::workbench_app::input::explorer_view::reconcile(state);

    state.shell.w6.last_scroll_region =
        Some(crate::workbench_app::shell_state::ScrollRegion::Editor);
    handle_platform_event(state, &wheel(-120.0));
    assert!(
        state.controller.borrow().active_view_state().scroll_line > editor_before,
        "Editor must be scrollable in the baseline fixture"
    );
    // Startup hydration already anchored Explorer at a non-zero scroll offset; keep it fixed.
    let explorer_before = state.shell.w6.scroll.explorer;
    state.shell.w6.last_scroll_region = Some(
        crate::workbench_app::shell_state::ScrollRegion::LeftDock(PanelId::Project),
    );
    let editor_after_editor_wheel = state.controller.borrow().active_view_state().scroll_line;
    handle_platform_event(state, &wheel(-120.0));
    assert!(
        state.shell.w6.scroll.explorer > explorer_before,
        "Explorer must be scrollable in the baseline fixture"
    );
    assert_eq!(
        state.controller.borrow().active_view_state().scroll_line,
        editor_after_editor_wheel,
        "Explorer wheel must not move the Editor"
    );
    handle_platform_event(state, &wheel(120.0));
    assert_eq!(state.shell.w6.scroll.explorer, explorer_before);
    state.shell.w6.last_scroll_region =
        Some(crate::workbench_app::shell_state::ScrollRegion::Editor);
    handle_platform_event(state, &wheel(120.0));
    assert_eq!(
        state.controller.borrow().active_view_state().scroll_line,
        editor_before
    );
    // Restore the Editor scroll region so overlay isolation tests start from a known pane.
    state.shell.w6.last_scroll_region = Some(
        crate::workbench_app::shell_state::ScrollRegion::LeftDock(PanelId::Project),
    );
}

#[test]
fn settings_pane_wheel_isolated_and_esc_cancels_only_settings() {
    let (mut state, dir) = state_with_200_lines_and_rows("settings");
    baseline_wheel_moves_underlying_panes(&mut state);
    state.shell.viewport_width = 480.0;
    state.shell.viewport_height = 360.0;
    crate::workbench_app::messages::settings_h3::settings_draft::open(&mut state);
    state.shell.open_popup = Some(PopupKind::Menu);
    assert_eq!(resolve_topmost(&state), Some(TopmostOverlay::Settings));

    state.shell.w6.last_pointer_pos = Some(Point::new(Px(320.0), Px(200.0)));
    assert_wheel_isolated(&mut state, -120.0);
    assert_eq!(state.shell.w6.settings_body_scroll, 3);
    assert_eq!(state.shell.w6.settings_tree_scroll, 0);

    state.shell.w6.last_pointer_pos = Some(Point::new(Px(100.0), Px(200.0)));
    assert_wheel_isolated(&mut state, -120.0);
    assert_eq!(state.shell.w6.settings_tree_scroll, 3);
    assert_eq!(state.shell.w6.settings_body_scroll, 3);

    state.shell.w6.last_pointer_pos = Some(Point::new(Px(0.0), Px(0.0)));
    assert_wheel_isolated(&mut state, -120.0);
    assert_eq!(state.shell.w6.settings_body_scroll, 3);
    assert_eq!(state.shell.w6.settings_tree_scroll, 3);
    state.shell.w6.last_pointer_pos = None;
    assert_wheel_isolated(&mut state, -120.0);
    assert_eq!(state.shell.w6.settings_body_scroll, 6);

    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert!(!state.shell.settings_open);
    assert_eq!(
        state.shell.open_popup,
        Some(PopupKind::Menu),
        "Esc must dismiss only Settings"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn branch_and_project_popups_scroll_without_leaking_and_esc_dismisses_one() {
    let (mut state, dir) = state_with_200_lines_and_rows("branch-project");
    baseline_wheel_moves_underlying_panes(&mut state);
    {
        let mut controller = state.controller.borrow_mut();
        for idx in 0..12 {
            controller
                .explorer_ops_mut()
                .recent_mut()
                .record_open(format!("/repos/project-{idx}"), idx + 1)
                .unwrap_or_else(|e| panic!("record recent: {e}"));
        }
    }
    state.shell.open_popup = Some(PopupKind::Branch);
    assert_wheel_isolated(&mut state, -120.0);
    assert_eq!(state.shell.w6.branch_popup_scroll, 3);
    assert_eq!(state.shell.w6.branch_scroll_offset, 3);

    state.shell.open_popup = Some(PopupKind::Project);
    assert_wheel_isolated(&mut state, -120.0);
    assert_eq!(state.shell.w6.project_popup_scroll, 3);
    assert_eq!(state.shell.w6.branch_popup_scroll, 3);

    state.shell.open_popup = Some(PopupKind::Menu);
    assert_wheel_isolated(&mut state, -120.0);
    for kind in [PopupKind::ExplorerMore, PopupKind::TabOverflow] {
        state.shell.open_popup = Some(kind);
        assert_wheel_isolated(&mut state, -120.0);
    }

    state.shell.open_popup = Some(PopupKind::Project);
    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert_eq!(state.shell.open_popup, None);
    assert_eq!(state.shell.w6.project_popup_scroll, 0);
    assert_eq!(state.shell.w6.branch_popup_scroll, 3);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Exhaustive LSP popup isolation assertions"
)]
fn quick_open_and_lsp_pickers_scroll_without_leaking() {
    let (mut state, dir) = state_with_200_lines_and_rows("pickers");
    baseline_wheel_moves_underlying_panes(&mut state);
    let _ = state.controller.borrow_mut().poll_lsp_intel();
    crate::workbench_app::messages::search_quick_open::open_quick_open(
        &mut state,
        QuickOpenMode::Commands,
    );
    assert!(state.shell.w6.quick_open.items.len() > 5);
    let selected_before = state.shell.w6.quick_open.selected;
    assert_wheel_isolated(&mut state, -120.0);
    assert_eq!(state.shell.w6.quick_open.selected, selected_before + 3);
    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert!(!state.shell.w6.quick_open.open);

    let locations = vec![
        kode_lsp::NavLocation::new("main.rs", 1, 1),
        kode_lsp::NavLocation::new("main.rs", 2, 1),
    ];
    state.lsp_bridge.open_navigation_picker(
        "Find References".to_owned(),
        locations,
        vec!["a".to_owned(), "b".to_owned()],
        kode_lsp::NavLocation::new("main.rs", 1, 1),
        None,
    );
    assert_eq!(resolve_topmost(&state), Some(TopmostOverlay::LspPeek));
    assert_wheel_isolated(&mut state, -120.0);
    assert_eq!(state.shell.w6.lsp_picker_scroll, 1);
    assert_eq!(state.lsp_bridge.peek().selected, 1);
    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert!(!state.lsp_bridge.peek().open);

    let completion_items = vec![
        CompletionEditItem::with_primary_edit(
            "alpha",
            TextEdit::new(
                Utf8Range::new(Utf8Position::new(0, 0), Utf8Position::new(0, 0))
                    .unwrap_or_else(|e| panic!("range: {e:?}")),
                "alpha",
            ),
        ),
        CompletionEditItem::with_primary_edit(
            "beta",
            TextEdit::new(
                Utf8Range::new(Utf8Position::new(0, 0), Utf8Position::new(0, 0))
                    .unwrap_or_else(|e| panic!("range: {e:?}")),
                "beta",
            ),
        ),
    ];
    state.lsp_bridge.request_completion(completion_items);
    assert_wheel_isolated(&mut state, -120.0);
    assert_eq!(state.lsp_bridge.completion().selected_index(), 1);
    state.lsp_bridge.intel_mut().open_code_actions(vec![
        CodeActionEntry {
            title: "Fix A".to_owned(),
            kind: None,
            plan: None,
        },
        CodeActionEntry {
            title: "Fix B".to_owned(),
            kind: None,
            plan: None,
        },
    ]);
    assert_wheel_isolated(&mut state, -120.0);
    assert_eq!(state.lsp_bridge.intel().code_actions.selected, 1);
    state.lsp_bridge.intel_mut().open_workspace_symbols(
        "alpha".to_owned(),
        vec![
            WorkspaceSymbolEntry {
                name: "a".to_owned(),
                kind_label: "fn",
                path: "main.rs".to_owned(),
                line: 1,
                col: 1,
            },
            WorkspaceSymbolEntry {
                name: "b".to_owned(),
                kind_label: "fn",
                path: "main.rs".to_owned(),
                line: 2,
                col: 1,
            },
        ],
    );
    assert_wheel_isolated(&mut state, -120.0);
    assert_eq!(state.lsp_bridge.intel().workspace_symbols.selected, 1);
    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert!(!state.lsp_bridge.intel().workspace_symbols.open);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn blocking_modals_consume_wheel_and_single_esc_layer() {
    let (mut state, dir) = state_with_200_lines_and_rows("modals");
    baseline_wheel_moves_underlying_panes(&mut state);

    state.shell.open_popup = Some(PopupKind::Menu);
    state.shell.settings_open = true;
    state.shell.plugin_gui.consent_dialog_open = true;
    assert_eq!(resolve_topmost(&state), Some(TopmostOverlay::PluginConsent));
    assert_wheel_isolated(&mut state, -120.0);
    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert!(!state.shell.plugin_gui.consent_dialog_open);
    assert!(state.shell.settings_open);
    assert_eq!(state.shell.open_popup, Some(PopupKind::Menu));

    state.shell.new_entry_prompt = Some(crate::workbench_app::shell_state::NewEntryPrompt {
        is_dir: false,
        base_dir: String::new(),
        input: "draft.txt".to_owned(),
        error: None,
    });
    assert_wheel_isolated(&mut state, -120.0);
    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert!(state.shell.new_entry_prompt.is_none());
    assert!(state.shell.settings_open);
    assert_eq!(state.shell.open_popup, Some(PopupKind::Menu));

    {
        let mut controller = state.controller.borrow_mut();
        controller
            .insert_text_at_cursor("unsaved")
            .unwrap_or_else(|e| panic!("insert: {e}"));
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn git_log_refs_filter_receives_text_backspace_and_esc() {
    let (mut state, dir) = state_with_200_lines_and_rows("refs-filter");
    state.shell.w6.git_log_refs_filter_focused = true;
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: "feat".to_owned(),
            from_ime: false,
        }
    ));
    assert_eq!(state.shell.w6.git_log_refs_filter, "feat");
    assert!(handle_platform_event(&mut state, &key(VK_BACK)));
    assert_eq!(state.shell.w6.git_log_refs_filter, "fea");
    assert!(handle_platform_event(&mut state, &key(VK_ESCAPE)));
    assert!(!state.shell.w6.git_log_refs_filter_focused);
    assert!(state.shell.w6.git_log_refs_filter.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn branch_popup_wheel_stops_at_both_scroll_boundaries_without_leaking() {
    let (mut state, dir) = state_with_200_lines_and_rows("branch-wheel-bounds");
    baseline_wheel_moves_underlying_panes(&mut state);
    state.shell.open_popup = Some(PopupKind::Branch);

    for _ in 0..64 {
        assert_wheel_isolated(&mut state, -120.0);
    }
    let bottom = state.shell.w6.branch_popup_scroll;
    assert!(
        bottom > 0,
        "branch popup must reach a non-zero bottom boundary"
    );
    for _ in 0..8 {
        assert_wheel_isolated(&mut state, -120.0);
    }
    assert_eq!(
        state.shell.w6.branch_popup_scroll, bottom,
        "wheel must clamp at the last branch"
    );

    for _ in 0..64 {
        assert_wheel_isolated(&mut state, 120.0);
    }
    assert_eq!(
        state.shell.w6.branch_popup_scroll, 0,
        "wheel must clamp at the first branch"
    );
    for _ in 0..8 {
        assert_wheel_isolated(&mut state, 120.0);
    }
    assert_eq!(state.shell.w6.branch_popup_scroll, 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dismissal_strictly_peels_one_layer_at_a_time() {
    let (mut state, dir) = state_with_200_lines_and_rows("esc-stack");
    state.shell.open_popup = Some(PopupKind::Project);
    state.shell.w6.quick_open.open = true;
    assert_eq!(resolve_topmost(&state), Some(TopmostOverlay::QuickOpen));
    assert!(dismiss_overlays(&mut state));
    assert!(!state.shell.w6.quick_open.open);
    assert_eq!(state.shell.open_popup, Some(PopupKind::Project));
    assert!(dismiss_overlays(&mut state));
    assert_eq!(state.shell.open_popup, None);
    crate::workbench_app::messages::settings_h3::settings_draft::open(&mut state);
    state.shell.open_popup = Some(PopupKind::Project);
    assert_eq!(resolve_topmost(&state), Some(TopmostOverlay::Settings));
    assert!(dismiss_overlays(&mut state));
    assert!(!state.shell.settings_open);
    assert_eq!(state.shell.open_popup, Some(PopupKind::Project));
    assert!(dismiss_overlays(&mut state));
    assert_eq!(state.shell.open_popup, None);
    assert!(!dismiss_overlays(&mut state));
    assert_eq!(try_handle_topmost_overlay(&mut state, &wheel(-120.0)), None);
    let _ = fs::remove_dir_all(&dir);
}
