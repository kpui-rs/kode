// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 33 tests for the 9-item grouped terminal context menu and inline tab rename.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kode_core::WorkbenchSettings;
use kode_terminal::driver::TerminalTransport;
use kode_terminal::{GridDelta, TermCell, TerminalConfirmClose, TerminalRevision, TerminalSnapshotMeta};
use kpui::platform::{PlatformCommand, PlatformEvent};
use kpui::prelude::{
    AppRuntime, AppSetup, Application, HeadlessHost, NodeKey, Px, Size, SlotWriter, ValueState,
    WindowId,
};
use kpui::types::ScopeId;

use super::super::TerminalSlot;
use super::super::layout_state::SplitAxis;
use crate::workbench_app::emit::overlays::terminal_menu::TerminalContextAction;
use crate::workbench_app::input::routing::handle_platform_input;
use crate::workbench_app::messages::terminal_g1::{
    RAW_ACTION_BASE, RAW_OPEN_MENU_FOR_SESSION_BASE, RAW_RENAME_SESSION_BASE, RAW_TOGGLE_MENU,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::regions::{REGION_BOTTOM, REGION_OVERLAY, RegionEmitCounters, RegionScopes};
use crate::workbench_app::shell_state::{ActiveInput, PanelId};
use crate::workbench_app::{KodeWorkbench, WorkbenchApp};

struct TermMenuTestApp {
    inner: WorkbenchApp,
}

impl Application for TermMenuTestApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        let mut state = <WorkbenchApp as Application>::initial_state(&self.inner);
        state.0.shell.bottom.open = true;
        state.0.shell.bottom.active = PanelId::Terminal;
        state.0.shell.active_input = ActiveInput::Terminal;
        state
    }

    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        <WorkbenchApp as Application>::register(&mut self.inner, setup)
    }

    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        <WorkbenchApp as Application>::emit(&self.inner, state, routes, scope, writer);
    }

    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        <WorkbenchApp as Application>::reducer()
    }
}

fn action_raw(action: TerminalContextAction) -> u64 {
    let idx = TerminalContextAction::ALL
        .iter()
        .position(|(a, _)| *a == action)
        .unwrap_or_else(|| panic!("missing menu action {action:?}"));
    RAW_ACTION_BASE + idx as u64
}

fn mount_terminal_runtime(
    label: &str,
) -> (
    AppRuntime<TermMenuTestApp, HeadlessHost>,
    Rc<RefCell<KodeWorkbench>>,
    ScopeId,
    ScopeId,
    PathBuf,
) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w33-{label}-{}-{nonce}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("controller init: {e}")),
    ));
    {
        let mut c = controller.borrow_mut();
        let slot = c.terminal_slot_mut();
        slot.set_confirm_close(TerminalConfirmClose::Never);
        slot.open(TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("open loopback: {e}"));
    }
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let scopes_cell = Rc::new(Cell::new(None));
    let app = TermMenuTestApp {
        inner: WorkbenchApp::new(Rc::clone(&controller), &WorkbenchSettings::new())
            .with_host_context(viewport, Rc::new(Cell::new(viewport)), WindowId::INVALID)
            .with_regions(
                Rc::clone(&scopes_cell),
                Arc::new(RegionEmitCounters::default()),
            ),
    };
    let mut runtime = AppRuntime::new(app, HeadlessHost::new(viewport))
        .unwrap_or_else(|e| panic!("runtime init: {e}"));
    let bottom = runtime.create_scope().unwrap_or_else(|e| panic!("bottom scope: {e}"));
    let overlay = runtime.create_scope().unwrap_or_else(|e| panic!("overlay scope: {e}"));
    runtime.bind_region(REGION_BOTTOM, bottom).unwrap_or_else(|e| panic!("bind bottom: {e}"));
    runtime.bind_region(REGION_OVERLAY, overlay).unwrap_or_else(|e| panic!("bind overlay: {e}"));
    let dummy = ScopeId::INVALID;
    scopes_cell.set(Some(RegionScopes {
        root: dummy,
        topbar: dummy,
        left: dummy,
        editor: dummy,
        bottom,
        right: dummy,
        status: dummy,
        overlay,
    }));
    runtime.set_palette(crate::workbench_app::theme::palette_for_preset(
        crate::theme::KodeThemeId::default(),
    ));
    runtime.dispatch_message(WorkbenchMsg::Noop).unwrap_or_else(|e| panic!("noop: {e}"));
    runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
    (runtime, controller, bottom, overlay, dir)
}

fn seed_rows(slot: &mut TerminalSlot, id: kode_terminal::TerminalSessionId, scrollback: u32, lines: &[&str]) {
    let cols = lines.iter().map(|s| s.len()).max().unwrap_or(8).max(8) as u16;
    let rows = lines.len().max(1) as u16;
    let mut delta = GridDelta::new(
        TerminalRevision::INITIAL,
        TerminalSnapshotMeta::new(TerminalRevision::new(1), cols, rows)
            .with_scrollback_lines(scrollback)
            .with_cursor(3, rows.saturating_sub(1)),
    )
    .with_full_repaint(true);
    for (r, line) in lines.iter().enumerate() {
        let mut cells = vec![TermCell::BLANK; usize::from(cols)];
        for (c, ch) in line.chars().enumerate() {
            cells[c] = TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0);
        }
        assert!(delta.push_dirty_row(r as u16, &cells));
    }
    assert!(slot.apply_mirror_delta_for_test(id, true, &delta));
}

#[test]
fn grouped_menu_renders_all_nine_items_four_dividers_and_disables_copy_when_empty() {
    let (mut runtime, controller, _bottom, overlay, dir) = mount_terminal_runtime("menu-render");
    let sid = kode_terminal::TerminalSessionId::new(
        controller.borrow().terminal_slot().active_session_raw().unwrap_or(1),
    );
    seed_rows(controller.borrow_mut().terminal_slot_mut(), sid, 0, &["hello world", "second line"]);

    // Open menu with empty selection: Copy row must be emitted with no click action.
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_TOGGLE_MENU)).unwrap_or_else(|e| panic!("{e}"));
    runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let slots = runtime.kernel().committed_scope_slots(overlay).unwrap_or_else(|| panic!("overlay slots"));
    let root = NodeKey::from_str("kode/overlay/terminal_menu");
    assert!(slots.iter().any(|s| s.key == root));
    for idx in 0..9_u64 {
        assert!(slots.iter().any(|s| s.key == root.child(100 + idx)), "missing row {idx}");
    }
    // Group dividers precede Find(2), SplitRight(3), RenameSession(5), and CloseSession(8).
    for div_idx in [2_u64, 3, 5, 8] {
        assert!(slots.iter().any(|s| s.key == root.child(50 + div_idx)), "missing divider {div_idx}");
    }
    let copy_slot = slots.iter().position(|s| s.key == root.child(100)).unwrap_or(0);
    assert!(
        runtime.kernel().committed_action_binding(overlay, copy_slot, 0).is_none(),
        "Copy must be disabled (no click binding) when selection is empty"
    );
    assert_ne!(
        slots[copy_slot].flags & kpui::kernel::SlotFlags::DISABLED,
        0,
        "Copy must set SlotFlags::DISABLED for UIA/keyboard navigation when selection is empty"
    );
    let paste_slot = slots.iter().position(|s| s.key == root.child(101)).unwrap_or(0);
    assert!(
        runtime.kernel().committed_action_binding(overlay, paste_slot, 0).is_some(),
        "Paste must remain clickable even when selection is empty"
    );
    assert_eq!(
        slots[paste_slot].flags & kpui::kernel::SlotFlags::DISABLED,
        0,
        "Paste must not be disabled when selection is empty"
    );

    // Close menu, select text, reopen: Copy must now be enabled with a click binding.
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_TOGGLE_MENU)).unwrap_or_else(|e| panic!("{e}"));
    assert!(controller.borrow_mut().terminal_slot_mut().select_all_active());
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_TOGGLE_MENU)).unwrap_or_else(|e| panic!("{e}"));
    runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let slots_sel = runtime.kernel().committed_scope_slots(overlay).unwrap_or_else(|| panic!("overlay slots"));
    let copy_slot_sel = slots_sel.iter().position(|s| s.key == root.child(100)).unwrap_or(0);
    assert!(
        runtime.kernel().committed_action_binding(overlay, copy_slot_sel, 0).is_some(),
        "Copy must be enabled when selection is non-empty"
    );
    assert_eq!(
        slots_sel[copy_slot_sel].flags & kpui::kernel::SlotFlags::DISABLED,
        0,
        "Copy must clear SlotFlags::DISABLED when selection is non-empty"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn menu_actions_copy_paste_find_clear_buffer_and_close_execute_and_dismiss() {
    let (mut runtime, controller, _bottom, _overlay, dir) = mount_terminal_runtime("menu-actions");
    let sid = kode_terminal::TerminalSessionId::new(
        controller.borrow().terminal_slot().active_session_raw().unwrap_or(1),
    );
    seed_rows(controller.borrow_mut().terminal_slot_mut(), sid, 0, &["alpha", "beta"]);

    // Copy with empty selection closes menu and emits no clipboard write.
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_TOGGLE_MENU)).unwrap_or_else(|e| panic!("{e}"));
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(action_raw(TerminalContextAction::Copy))).unwrap_or_else(|e| panic!("{e}"));
    assert!(!controller.borrow().terminal_slot().is_menu_open());
    assert!(runtime.state().unwrap_or_else(|e| panic!("{e}")).0.pending_commands.is_empty());

    // Copy with active selection emits SetClipboardText and closes menu immediately.
    assert!(controller.borrow_mut().terminal_slot_mut().select_all_active());
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_TOGGLE_MENU)).unwrap_or_else(|e| panic!("{e}"));
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(action_raw(TerminalContextAction::Copy))).unwrap_or_else(|e| panic!("{e}"));
    assert!(!controller.borrow().terminal_slot().is_menu_open());
    let copied = runtime.state().unwrap_or_else(|e| panic!("{e}")).0.pending_commands.iter().any(|cmd| {
        matches!(cmd, PlatformCommand::SetClipboardText { text } if text.contains("alpha"))
    });
    assert!(copied, "expected SetClipboardText command");

    // Paste emits RequestClipboardText and closes menu immediately.
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_TOGGLE_MENU)).unwrap_or_else(|e| panic!("{e}"));
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(action_raw(TerminalContextAction::Paste))).unwrap_or_else(|e| panic!("{e}"));
    assert!(!controller.borrow().terminal_slot().is_menu_open());
    assert!(runtime.state().unwrap_or_else(|e| panic!("{e}")).0.pending_commands.iter().any(|cmd| {
        matches!(cmd, PlatformCommand::RequestClipboardText { .. })
    }));

    // Find pre-fills selected text, opens find bar, and closes menu.
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_TOGGLE_MENU)).unwrap_or_else(|e| panic!("{e}"));
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(action_raw(TerminalContextAction::Find))).unwrap_or_else(|e| panic!("{e}"));
    assert!(!controller.borrow().terminal_slot().is_menu_open());
    assert!(controller.borrow().terminal_slot().is_find_open());
    assert!(controller.borrow().terminal_slot().screen_view(4).find_query.contains("alpha"));

    // Clear Buffer clears BOTH scrollback and visible buffer rows and resets cursor to (0, 0).
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_TOGGLE_MENU)).unwrap_or_else(|e| panic!("{e}"));
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(action_raw(TerminalContextAction::ClearBuffer))).unwrap_or_else(|e| panic!("{e}"));
    assert!(!controller.borrow().terminal_slot().is_menu_open());
    {
        let c = controller.borrow();
        let mirror = c.terminal_slot().active_mirror().unwrap_or_else(|| panic!("missing mirror"));
        assert_eq!(mirror.scrollback_len(), 0);
        assert_eq!((mirror.cursor_row(), mirror.cursor_col()), (0, 0));
        assert!(mirror.screen_lines().iter().all(String::is_empty));
        assert!(!c.terminal_slot().has_any_selection());
    }

    // Close Session removes the sole tab cleanly.
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_TOGGLE_MENU)).unwrap_or_else(|e| panic!("{e}"));
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(action_raw(TerminalContextAction::CloseSession))).unwrap_or_else(|e| panic!("{e}"));
    assert!(!controller.borrow().terminal_slot().is_menu_open());
    assert_eq!(controller.borrow().terminal_slot().open_count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_menu_actions_rename_escape_and_no_pty_leak_on_single_and_split() {
    let (mut runtime, controller, bottom, _overlay, dir) = mount_terminal_runtime("split-rename");
    let first = kode_terminal::TerminalSessionId::new(
        controller.borrow().terminal_slot().active_session_raw().unwrap_or(1),
    );
    // Split Right (Vertical) and Split Down (Horizontal) via direct slot loopback helpers.
    let second = controller
        .borrow_mut()
        .terminal_slot_mut()
        .split_active_with_transport(SplitAxis::Vertical, TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("split right failed: {e}"));
    assert_eq!(controller.borrow().terminal_slot().split_axis_active(), Some(SplitAxis::Vertical));

    // Secondary-clicking inactive leaf focuses it and opens the context menu immediately.
    runtime
        .dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_OPEN_MENU_FOR_SESSION_BASE + first.raw()))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(controller.borrow().terminal_slot().is_menu_open());
    assert_eq!(controller.borrow().terminal_slot().active_session_raw(), Some(first.raw()));

    // Escape dismisses open context menu without leaking to PTY.
    let mut state = runtime.state().unwrap_or_else(|e| panic!("{e}")).0.clone();
    assert!(handle_platform_input(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x1B,
            pressed: true,
            modifiers: 0,
        },
    ));
    assert!(!controller.borrow().terminal_slot().is_menu_open());

    // Start inline tab rename via context menu Rename Session...
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_TOGGLE_MENU)).unwrap_or_else(|e| panic!("{e}"));
    runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(action_raw(TerminalContextAction::RenameSession))).unwrap_or_else(|e| panic!("{e}"));
    assert!(!controller.borrow().terminal_slot().is_menu_open());
    runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    // Recessed rename_input node must be emitted inside the renaming tab chip.
    let bottom_slots = runtime.kernel().committed_scope_slots(bottom).unwrap_or_else(|| panic!("bottom slots"));
    let rename_node = NodeKey::from_str("kode/bottom").child(2).child(6).child(100 + first.raw()).child(1);
    assert!(bottom_slots.iter().any(|s| s.key == rename_node));

    // Type "API", Backspace, Ctrl+A, type "Worker", Enter -> commits without leaking bytes to PTY!
    for ch in ["A", "P", "I"] {
        assert!(handle_platform_input(
            &mut state,
            &PlatformEvent::TextInput { window: WindowId::INVALID, text: ch.to_string(), from_ime: false },
        ));
    }
    assert!(handle_platform_input(
        &mut state,
        &PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x08, pressed: true, modifiers: 0 },
    ));
    assert_eq!(controller.borrow().terminal_slot().rename_state().map(|r| r.draft.as_str()), Some("AP"));
    // Control chords (Ctrl+C) and control chars must be swallowed during rename.
    assert!(handle_platform_input(
        &mut state,
        &PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x43, pressed: true, modifiers: 2 },
    ));
    assert!(handle_platform_input(
        &mut state,
        &PlatformEvent::TextInput { window: WindowId::INVALID, text: "\x03".to_string(), from_ime: false },
    ));
    assert!(handle_platform_input(
        &mut state,
        &PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x41, pressed: true, modifiers: 2 },
    ));
    assert!(handle_platform_input(
        &mut state,
        &PlatformEvent::TextInput { window: WindowId::INVALID, text: "Worker".to_string(), from_ime: false },
    ));
    assert!(handle_platform_input(
        &mut state,
        &PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x0D, pressed: true, modifiers: 0 },
    ));
    assert!(controller.borrow().terminal_slot().rename_state().is_none());
    let first_label = controller.borrow().terminal_slot().sessions_summary().into_iter().find(|(id, _, _)| *id == first).map(|(_, l, _)| l);
    assert_eq!(first_label.as_deref(), Some("Worker"));

    // Verify zero typed bytes leaked to the loopback PTY echo stream.
    let deadline = Instant::now() + Duration::from_millis(80);
    while Instant::now() < deadline {
        let _ = controller.borrow_mut().terminal_slot_mut().poll_deltas();
        std::thread::sleep(Duration::from_millis(5));
    }
    let lines = controller.borrow().terminal_slot().active_mirror().map(|m| m.screen_lines().join("")).unwrap_or_default();
    assert!(!lines.contains("API") && !lines.contains("Worker"), "rename keystrokes leaked to PTY: {lines:?}");

    // Restart preserves custom title and split tree leaf placement.
    verify_restart_escape_and_split_close(&mut runtime, &controller, &mut state, first, second);
    let _ = std::fs::remove_dir_all(&dir);
}

fn verify_restart_escape_and_split_close(
    runtime: &mut AppRuntime<TermMenuTestApp, HeadlessHost>,
    controller: &Rc<RefCell<KodeWorkbench>>,
    state: &mut WorkbenchState,
    first: kode_terminal::TerminalSessionId,
    second: kode_terminal::TerminalSessionId,
) {
    let restarted = controller
        .borrow_mut()
        .terminal_slot_mut()
        .restart_session_with_transport(first, TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("restart failed: {e}"));
    let restarted_label = controller
        .borrow()
        .terminal_slot()
        .sessions_summary()
        .into_iter()
        .find(|(id, _, _)| *id == restarted)
        .map(|(_, l, _)| l);
    assert_eq!(restarted_label.as_deref(), Some("Worker"));

    // Double-click route on second split tab -> type -> Escape cancels restoring prior title.
    let prior_second = controller
        .borrow()
        .terminal_slot()
        .sessions_summary()
        .into_iter()
        .find(|(id, _, _)| *id == second)
        .map(|(_, l, _)| l);
    runtime
        .dispatch_message(WorkbenchMsg::TerminalG1Action(
            RAW_RENAME_SESSION_BASE + second.raw(),
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(handle_platform_input(
        state,
        &PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: "TempName".to_string(),
            from_ime: false,
        },
    ));
    assert!(handle_platform_input(
        state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x1B,
            pressed: true,
            modifiers: 0,
        },
    ));
    let after_second = controller
        .borrow()
        .terminal_slot()
        .sessions_summary()
        .into_iter()
        .find(|(id, _, _)| *id == second)
        .map(|(_, l, _)| l);
    assert_eq!(after_second, prior_second);

    // Split Down and Close Session promote the surviving leaf cleanly.
    let _third = controller
        .borrow_mut()
        .terminal_slot_mut()
        .split_active_with_transport(SplitAxis::Horizontal, TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("split down failed: {e}"));
    let before_close = controller.borrow().terminal_slot().open_count();
    runtime
        .dispatch_message(WorkbenchMsg::TerminalG1Action(action_raw(
            TerminalContextAction::CloseSession,
        )))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        controller.borrow().terminal_slot().open_count(),
        before_close - 1
    );
}

#[test]
fn terminal_menu_context_action_menu_routes_split_right_and_split_down_dispatch() {
    // Verifies SplitRight and SplitDown menu dispatch routes invoke the right axes without crashing.
    let (mut runtime, controller, _bottom, _overlay, dir) = mount_terminal_runtime("menu-splits");
    assert_eq!(controller.borrow().terminal_slot().open_count(), 1);
    let _ = runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(action_raw(TerminalContextAction::SplitRight)));
    assert!(!controller.borrow().terminal_slot().is_menu_open());
    let _ = runtime.dispatch_message(WorkbenchMsg::TerminalG1Action(action_raw(TerminalContextAction::SplitDown)));
    assert!(!controller.borrow().terminal_slot().is_menu_open());
    assert_eq!(controller.borrow().terminal_slot().open_count(), 3);
    while controller.borrow_mut().terminal_slot_mut().close_active() {}
    let _ = std::fs::remove_dir_all(&dir);
}
