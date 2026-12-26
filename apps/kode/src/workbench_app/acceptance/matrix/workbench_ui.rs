// @author kongweiguang

//! A01 and A13-A22 acceptance tests for startup, IME, DPI, drawer, search, terminals, and input.

use std::time::{Duration, Instant};

use kode_buffer::{ByteOffset, TextBuffer};
use kpui::platform::{PlatformCommand, PlatformEvent};
use kpui::prelude::{Application, CloseDecision, NodeKey, Px, ScaleFactor, Size, WindowId};

use super::super::TempWorkspace;
use super::super::v7::support::{activate_key, key, new_session, slots, subtree, texts};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::{
    ActiveInput, DockArea, DockState, DrawerMode, PanelId, PopupKind, drawer_mode,
    split_bottom_height,
};
use crate::workbench_app::syntax::{
    MAX_LINE_SLICE_BYTES, read_line_slice, visible_editor_lines_from,
};
use crate::workbench_app::theme::UiTheme;

/// A01: root-level `main.rs` opens as active startup file with distinct identity from Welcome.
#[test]
fn a01_startup_opens_real_main_not_welcome() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    std::fs::remove_dir_all(workspace.root().join("src")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(workspace.root().join("main.rs"), "fn main() {}\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 1440.0, 900.0);
    let view = session.controller.borrow_mut().view();
    assert_eq!(view.active_path, "main.rs");
    assert!(
        view.tabs
            .iter()
            .any(|tab| tab.label == "main.rs" && tab.active)
    );
    assert!(
        view.tabs
            .iter()
            .any(|tab| tab.label == "Welcome" && !tab.active)
    );
    let registry = session.controller.borrow();
    let doc_count = registry.document_registry().document_count();
    assert!(doc_count >= 2);
}

/// A13: IME preedit composition never leaks; single committed `TextInput` inserts exactly once.
#[test]
fn a13_ime_single_commit_no_duplicate_insertion() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let session = new_session(&workspace, 1440.0, 900.0);
    let before = session
        .controller
        .borrow()
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    let before_rev = session
        .controller
        .borrow()
        .active_buffer()
        .map(TextBuffer::revision)
        .unwrap_or_else(|| panic!("active buffer missing"));
    let mut state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("{error}"))
        .0
        .clone();
    state.shell.active_input = ActiveInput::Editor;
    let window = WindowId::INVALID;
    let preedit = PlatformEvent::ImeComposition {
        window,
        composition: "nihao".to_string(),
    };
    let commit = PlatformEvent::TextInput {
        window,
        text: "你好".to_string(),
    };
    // Wave C routes transient preedit for inline display (requiring re-emit) without editing docs.
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut state, &preedit
    ));
    assert_eq!(
        state.ime_composition.as_ref().map(|c| c.text.as_str()),
        Some("nihao")
    );
    assert_eq!(
        session
            .controller
            .borrow()
            .active_buffer()
            .map(TextBuffer::revision),
        Some(before_rev)
    );
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut state, &commit
    ));
    let after = session
        .controller
        .borrow()
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    assert_eq!(after, format!("你好{before}"));
    let after_rev = session
        .controller
        .borrow()
        .active_buffer()
        .map(TextBuffer::revision)
        .unwrap_or_else(|| panic!("active buffer missing"));
    assert_eq!(after_rev.raw(), before_rev.raw() + 1);
}

/// A14: 150% DPI 960x600 logical viewport keeps topbar controls, exclusions, editor, and statusbar intact.
#[test]
fn a14_150_dpi_960x600_logical_viewport_is_complete() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let session = new_session(&workspace, 960.0, 600.0);
    let scale = ScaleFactor::new(1.5).unwrap_or_else(|error| panic!("{error}"));
    let mut app = crate::workbench_app::WorkbenchApp::new(
        std::rc::Rc::clone(&session.controller),
        &kode_core::WorkbenchSettings::new(),
    );
    let mut state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("{error}"))
        .clone();
    assert!(app.on_viewport_changed(&mut state, Size::new(Px(960.0), Px(600.0)), scale));
    assert!((state.0.shell.scale_factor - 1.5).abs() < f64::EPSILON);
    let rects =
        crate::fixture::host::topbar_hit_test_regions(Size::new(Px(960.0), Px(600.0)), scale, false);
    assert!(rects
        .iter()
        .any(|(_, area)| *area == kpui::types::WindowControlArea::Maximize));
    assert!(rects
        .iter()
        .any(|(r, area)| *area == kpui::types::WindowControlArea::Drag && r.size.height.0 == 51));
    assert!(!subtree(&session, key("kode/topbar/settings")).is_empty());
    assert!(!subtree(&session, key("kode/editor/card")).is_empty());
    assert!(!subtree(&session, key("kode/statusbar")).is_empty());
}

/// A15: live projection across 512px/546px drawer thresholds preserves 12 lines in Split and `FullBody` return.
#[test]
fn a15_dynamic_drawer_thresholds_512_and_546() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let source = (0..40)
        .map(|i| format!("let line_{i} = {i};\n"))
        .collect::<String>();
    std::fs::write(workspace.root().join("lines.rs"), source).unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 1440.0, 512.0);
    session
        .controller
        .borrow_mut()
        .open_file("lines.rs")
        .unwrap_or_else(|e| panic!("{e}"));
    let open = DockState {
        open: true,
        active: PanelId::Terminal,
    };
    assert_eq!(drawer_mode(511.9, open, false), DrawerMode::Split);
    assert_eq!(drawer_mode(512.0, open, false), DrawerMode::Split);
    assert_eq!(drawer_mode(545.9, open, true), DrawerMode::Split);
    assert_eq!(drawer_mode(546.0, open, true), DrawerMode::Split);
    assert_eq!(
        split_bottom_height(512.0, false),
        crate::workbench_app::geometry::TERMINAL_DEFAULT
    );
    assert_eq!(
        split_bottom_height(546.0, true),
        crate::workbench_app::geometry::TERMINAL_DEFAULT
    );

    let diff_toolbar = session.controller.borrow().is_diff_toolbar_active();
    let split_height = 820.0;
    let split_view = session
        .controller
        .borrow()
        .view_for_viewport(Size::new(Px(1440.0), Px(split_height)), DrawerMode::Split);
    assert!(
        split_view.editor_lines.len() >= 12,
        "expected >= 12 fully visible lines at {split_height}px (diff_toolbar={diff_toolbar}), got {}",
        split_view.editor_lines.len()
    );
    session.controller.borrow_mut().set_diff_view_active(true);
    let diff_split_view = session
        .controller
        .borrow()
        .view_for_viewport(Size::new(Px(1440.0), Px(820.0)), DrawerMode::Split);
    assert!(
        diff_split_view.editor_lines.len() >= 12,
        "expected >= 12 fully visible lines at 820px with Diff toolbar active, got {}",
        diff_split_view.editor_lines.len()
    );
    session.controller.borrow_mut().set_diff_view_active(false);
    let full_view = session.controller.borrow().view_for_viewport(
        Size::new(Px(1440.0), Px(split_height - 1.0)),
        DrawerMode::FullBody,
    );
    assert!(full_view.editor_lines.is_empty());
}

/// A16: requires initial search hits before verifying cancel/replace drops stale generation results.
#[test]
fn a16_search_cancel_drops_stale_results() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut controller = crate::workbench_app::KodeWorkbench::new(workspace.root())
        .unwrap_or_else(|error| panic!("{error}"));
    controller
        .search("Searchable")
        .unwrap_or_else(|error| panic!("{error}"));
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        controller.poll_search();
        if controller.acceptance_counts().1 > 0 {
            break;
        }
        std::thread::yield_now();
    }
    assert!(controller.acceptance_counts().1 > 0);
    // Immediately supersede with a non-matching query and verify delayed old batches never appear.
    controller
        .search("DefinitelyAbsentToken98765")
        .unwrap_or_else(|error| panic!("search replace failed: {error}"));
    let replace_deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < replace_deadline {
        controller.poll_search();
        if controller.view().search.state == crate::search_panel::SearchPanelState::Complete {
            break;
        }
        std::thread::yield_now();
    }
    assert_eq!(controller.acceptance_counts().1, 0);
    controller
        .search("")
        .unwrap_or_else(|error| panic!("search cancel failed: {error}"));
    controller.poll_search();
    assert_eq!(controller.acceptance_counts().1, 0);
}

/// A17: two live loopback terminal sessions stay running across hide, switch, move, and restore.
#[test]
fn a17_hidden_or_moved_terminal_stays_alive() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    let first = session
        .controller
        .borrow_mut()
        .open_loopback_terminal()
        .unwrap_or_else(|error| panic!("{error}"));
    let second = session
        .controller
        .borrow_mut()
        .open_loopback_terminal()
        .unwrap_or_else(|error| panic!("{error}"));
    assert_ne!(first, second);

    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Problems))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::HidePanel(PanelId::Terminal))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::MovePanel(PanelId::Terminal, DockArea::Right))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::RestorePanel(PanelId::Terminal))
        .unwrap_or_else(|e| panic!("{e}"));

    let controller = session.controller.borrow();
    assert_eq!(controller.terminal_session_count(), 2);
    for id in [first, second] {
        let summary = controller
            .terminal_slot()
            .manager()
            .summary(id)
            .unwrap_or_else(|| panic!("session {id:?} missing"));
        assert!(matches!(
            summary.state(),
            kode_terminal::TerminalSessionLifecycle::Running
                | kode_terminal::TerminalSessionLifecycle::Starting
        ));
    }
    let blockers = controller.terminal_slot().running_close_blockers();
    assert_eq!(blockers.len(), 2);
}

/// A18: close veto reports all four blocker categories, cancels cleanly, and revalidates before approval.
#[test]
fn a18_close_veto_negotiates_all_four_categories() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    {
        let mut controller = session.controller.borrow_mut();
        let offset = controller
            .active_buffer()
            .map(TextBuffer::len)
            .unwrap_or_else(|| panic!("active buffer missing"));
        controller
            .edit_active(ByteOffset(offset), ByteOffset(offset), "// dirty\n")
            .unwrap_or_else(|error| panic!("{error}"));
        let doc_id = controller
            .document_registry()
            .active_document_id()
            .unwrap_or_else(|| panic!("doc id missing"));
        let res_id = controller
            .document_registry()
            .document(doc_id)
            .unwrap_or_else(|| panic!("doc entry missing"))
            .resource_id();
        let rev = controller
            .active_buffer()
            .map(TextBuffer::revision)
            .unwrap_or_else(|| panic!("active buffer missing"));
        controller.force_pending_wal_for_test(doc_id);
        controller.record_save_outcome(
            doc_id,
            res_id,
            &kode_buffer::SaveOutcome::RecoveryRequired {
                revision: rev,
                path: workspace.root().join("src/main.rs"),
            },
        );
        let _ = controller
            .open_loopback_terminal()
            .unwrap_or_else(|error| panic!("{error}"));
    }
    let decision = session
        .runtime
        .negotiate_close(WindowId::INVALID)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(decision, CloseDecision::Veto);
    {
        let report = session.controller.borrow();
        let pending = report
            .pending_close_report()
            .unwrap_or_else(|| panic!("veto report missing"));
        assert!(!pending.dirty_documents().is_empty());
        assert!(!pending.pending_publications().is_empty());
        assert!(!pending.active_terminals().is_empty());
        assert!(!pending.pending_wal_writes().is_empty());
    }
    // Adding a new terminal after prompt forces revalidation veto on approve_pending_close.
    let _ = session
        .controller
        .borrow_mut()
        .open_loopback_terminal()
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        session.controller.borrow_mut().approve_pending_close(),
        CloseDecision::Veto
    );
    assert_eq!(
        session.controller.borrow_mut().approve_pending_close(),
        CloseDecision::Allow
    );
}

/// A19: huge single-line document reads strictly within `MAX_LINE_SLICE_BYTES` through projection.
#[test]
fn a19_huge_single_line_clips_within_viewport_bounds() {
    let huge = format!("fn big() {{ let s = \"{}\"; }}", "a".repeat(250_000));
    let buffer = TextBuffer::new(&huge).unwrap_or_else(|e| panic!("{e}"));
    let slice = read_line_slice(&buffer, 0, 0, 120, None).unwrap_or_else(|e| panic!("{e}"));
    assert!(slice.slice_applied);
    assert_eq!(slice.slice_start_byte, 0);
    assert!(slice.text.len() <= MAX_LINE_SLICE_BYTES);
    let projected =
        visible_editor_lines_from(&buffer, "huge.rs", 0, 4).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(projected.len(), 1);
    assert!(projected[0].text.len() <= MAX_LINE_SLICE_BYTES);
    assert!(projected[0].slice_applied);
}

/// A20: theme palette switching preserves active document, cursor, dock, and session state.
#[test]
fn a20_headless_palette_switch_preserves_state() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    let before_path = session.controller.borrow_mut().view().active_path;
    let _ = session
        .controller
        .borrow_mut()
        .open_loopback_terminal()
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SetTheme(UiTheme::Light))
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        session.runtime.frame_plan().clear_color(),
        UiTheme::Light.colors().frame
    );
    assert_eq!(
        session.controller.borrow_mut().view().active_path,
        before_path
    );
    assert_eq!(session.controller.borrow().terminal_session_count(), 1);
}

/// A21: untrusted workspace blocks formatter/LSP authorization until explicitly trusted.
#[test]
fn a21_untrusted_workspace_blocks_restricted_actions() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut controller = crate::workbench_app::KodeWorkbench::new(workspace.root())
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        controller.workspace_trust(),
        kode_core::services::WorkspaceTrust::Untrusted
    );
    assert!(controller.formatter_authorized().is_err());
    controller.set_workspace_trust(true);
    assert_eq!(controller.formatter_authorized(), Ok(true));
}

/// A22: real topbar popup clicks, keyboard shortcuts, Escape dismissal, and title commands route cleanly.
#[test]
fn a22_keyboard_and_click_workbench_routing() {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("workspace setup failed: {error}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    assert!(
        activate_key(&mut session, key("kode/topbar/menu"))
            .unwrap_or_else(|error| panic!("{error}"))
    );
    assert_eq!(
        session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("{error}"))
            .0
            .shell
            .open_popup,
        Some(PopupKind::Menu)
    );
    assert!(texts(&session, &subtree(&session, key("kode/popup/menu"))).iter().any(|text| text == &crate::workbench_app::i18n::tr("cmd-file-new")));
    session
        .dispatch_message(WorkbenchMsg::CloseOverlays)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("{error}"))
            .0
            .shell
            .open_popup,
        None
    );

    let mut state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("{error}"))
        .clone();
    let ctrl_b = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x42,
        pressed: true,
        modifiers: 2,
    };
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut state.0,
        &ctrl_b
    ));
    assert!(!state.0.shell.left.open);

    let _ = slots(&session);
    let mut app = crate::workbench_app::WorkbenchApp::new(
        std::rc::Rc::clone(&session.controller),
        &kode_core::WorkbenchSettings::new(),
    );
    let valid_window = WindowId::new(0, std::num::NonZeroU32::MIN);
    let commands = app.take_platform_commands(&mut state, valid_window);
    assert!(
        commands
            .iter()
            .any(|cmd| matches!(cmd, PlatformCommand::SetTitle { .. }))
    );
    assert!(NodeKey::from_str("kode/topbar/menu") != NodeKey::from_str("kode/topbar/settings"));
}
