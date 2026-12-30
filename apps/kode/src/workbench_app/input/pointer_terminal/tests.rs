// @author kongweiguang
#![deny(unsafe_code)]

//! Tests for terminal `Ctrl+Click` link jumps, `Ctrl+Hover` underline/cursor feedback,
//! and `Ctrl+Shift+T` / `Ctrl+Shift+W` tab shortcuts.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kode_terminal::driver::TerminalTransport;
use kode_terminal::{GridDelta, TermCell, TerminalRevision, TerminalSnapshotMeta};
use kpui::host::HeadlessHost;
use kpui::platform::PlatformCommand;
use kpui::prelude::{CursorIcon, Px, Size};
use kpui::types::WindowId;

use super::hover::apply_hover_state;
use super::{ResolvedLinkAction, handle_terminal_chord, terminal_col_to_byte};
use crate::fixture::create_workbench_runtime;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};
use crate::workbench_app::terminal::links::HoveredTerminalLink;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

const MOD_SHIFT: u16 = 1;
const MOD_CONTROL: u16 = 2;
const VK_C: u32 = 0x43;
const VK_D: u32 = 0x44;
const VK_T: u32 = 0x54;
const VK_W: u32 = 0x57;

fn temp_dir(label: &str) -> PathBuf {
    let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-w35-term-{label}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

fn seed_terminal_line(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    line: &str,
) -> kode_terminal::TerminalSessionId {
    let mut c = session.controller.borrow_mut();
    let id = c
        .terminal_slot_mut()
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open terminal: {e}"));
    let mut delta = GridDelta::new(
        TerminalRevision::INITIAL,
        TerminalSnapshotMeta::new(TerminalRevision::new(1), line.len().max(1) as u16, 8),
    )
    .with_full_repaint(true);
    let cells: Vec<TermCell> = line
        .chars()
        .map(|ch| TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0))
        .collect();
    assert!(delta.push_dirty_row(0, &cells));
    assert!(c.terminal_slot_mut().apply_mirror_delta_for_test(id, true, &delta));
    id
}

fn verify_ctrl_click_opens_newly_opened_file_at_line_3_col_1(label: &str, eol: &str) {
    let dir = temp_dir(label);
    let content =
        format!("pub fn a() {{}}{eol}pub fn b() {{}}{eol}pub fn target_line_3() {{}}{eol}");
    fs::write(dir.join("src/lib.rs"), content).unwrap_or_else(|e| panic!("write lib.rs: {e}"));
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut session =
        create_workbench_runtime(&WorkbenchSettings::default(), host, &dir, WindowId::INVALID)
            .unwrap_or_else(|e| panic!("runtime init: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
        .unwrap_or_else(|e| panic!("toggle terminal: {e}"));
    seed_terminal_line(&session, "src/lib.rs:3:1");

    let byte_off = terminal_col_to_byte("src/lib.rs:3:1", 4);
    assert_eq!(byte_off, 4);
    let link = session
        .controller
        .borrow()
        .terminal_slot()
        .resolve_link_at(0, byte_off, 8);
    assert_eq!(
        link,
        Some(ResolvedLinkAction::OpenFile {
            relative_path: "src/lib.rs".to_string(),
            line: 3,
            col: 1,
        })
    );
    if let Some(ResolvedLinkAction::OpenFile {
        relative_path,
        line,
        col,
    }) = link
    {
        assert!(
            session
                .controller
                .borrow_mut()
                .open_file_at(&relative_path, line, col)
                .is_ok()
        );
    }
    let (ln, col_byte) = session
        .controller
        .borrow()
        .active_cursor_line_and_slice_byte()
        .unwrap_or_else(|| panic!("expected active cursor"));
    assert_eq!((ln, col_byte), (3, 0));
    drop(session);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn terminal_link_opens_lf_and_crlf_files_at_exact_line_and_col() {
    verify_ctrl_click_opens_newly_opened_file_at_line_3_col_1("lf", "\n");
    verify_ctrl_click_opens_newly_opened_file_at_line_3_col_1("crlf", "\r\n");
}

#[test]
fn terminal_link_resolves_arrow_msvc_and_windows_paths_and_ignores_missing_files() {
    let dir = temp_dir("formats");
    fs::write(dir.join("src/lib.rs"), "line1\nline2\nline3_target\n")
        .unwrap_or_else(|e| panic!("write lib.rs: {e}"));
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut session =
        create_workbench_runtime(&WorkbenchSettings::default(), host, &dir, WindowId::INVALID)
            .unwrap_or_else(|e| panic!("runtime init: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
        .unwrap_or_else(|e| panic!("toggle terminal: {e}"));

    let abs_win = dir.join("src").join("lib.rs");
    let cases = [
        ("--> src/lib.rs:3:4".to_string(), "src/lib.rs", 3, 4),
        ("src/lib.rs(3,2)".to_string(), "src/lib.rs", 3, 2),
        (format!("{}:2:5", abs_win.display()), "src/lib.rs", 2, 5),
    ];
    for (idx, (line, expected_path, expected_line, expected_col)) in cases.iter().enumerate() {
        let id = seed_terminal_line(&session, line);
        let byte_off = line.find("lib.rs").unwrap_or(0) + 2;
        let action = session
            .controller
            .borrow()
            .terminal_slot()
            .resolve_link_at_session(id, 0, byte_off, 8);
        assert_eq!(
            action,
            Some(ResolvedLinkAction::OpenFile {
                relative_path: (*expected_path).to_string(),
                line: *expected_line,
                col: *expected_col,
            }),
            "case {idx} failed for {line:?}"
        );
    }

    // Missing file must safely resolve to None without creating any tab.
    let missing_id = seed_terminal_line(&session, "src/does_not_exist.rs:10:2");
    assert_eq!(
        session
            .controller
            .borrow()
            .terminal_slot()
            .resolve_link_at_session(missing_id, 0, 6, 8),
        None
    );
    assert_eq!(
        session
            .controller
            .borrow()
            .terminal_slot()
            .detect_hover_link_at_session(missing_id, 0, 6, 8),
        None
    );

    drop(session);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn terminal_ctrl_hover_toggles_underline_and_pointer_cursor() {
    let dir = temp_dir("hover");
    fs::write(dir.join("src/lib.rs"), "fn one() {}\nfn two() {}\n")
        .unwrap_or_else(|e| panic!("write lib.rs: {e}"));
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut session =
        create_workbench_runtime(&WorkbenchSettings::default(), host, &dir, WindowId::INVALID)
            .unwrap_or_else(|e| panic!("runtime init: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
        .unwrap_or_else(|e| panic!("toggle terminal: {e}"));
    let line = "--> src/lib.rs:2:1";
    let id = seed_terminal_line(&session, line);

    let detected = session
        .controller
        .borrow()
        .terminal_slot()
        .detect_hover_link_at_session(id, 0, 6, 8)
        .unwrap_or_else(|| panic!("expected hover link"));
    assert_eq!(
        detected,
        HoveredTerminalLink {
            session_id: id,
            abs_row: 0,
            start_byte: 4,
            end_byte: line.len(),
        }
    );

    let mut state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .clone();
    assert!(apply_hover_state(&mut state, Some(detected)));
    assert!(matches!(
        state.pending_commands.last(),
        Some(PlatformCommand::SetCursor {
            cursor: CursorIcon::Pointer,
            ..
        })
    ));
    // Re-applying identical span is a no-op and emits no duplicate cursor command.
    let cmd_len = state.pending_commands.len();
    assert!(!apply_hover_state(&mut state, Some(detected)));
    assert_eq!(state.pending_commands.len(), cmd_len);

    // Clearing restores the default cursor immediately.
    assert!(apply_hover_state(&mut state, None));
    assert!(matches!(
        state.pending_commands.last(),
        Some(PlatformCommand::SetCursor {
            cursor: CursorIcon::Default,
            ..
        })
    ));

    // Confirm clearing resets hover state cleanly without leaking stale underlines.
    let _ = apply_hover_state(&mut state, Some(detected));
    assert!(apply_hover_state(&mut state, None));
    assert_eq!(
        state
            .controller
            .borrow()
            .terminal_slot()
            .screen_view(8)
            .hovered_link,
        None
    );

    drop(session);
    let _ = fs::remove_dir_all(&dir);
}

fn wait_open_count(state: &crate::workbench_app::messages::WorkbenchState, target: usize) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while state.controller.borrow().terminal_slot().open_count() > target
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(state.controller.borrow().terminal_slot().open_count(), target);
}

#[test]
fn terminal_ctrl_shift_t_and_w_manage_tabs_without_breaking_ctrl_c_or_d() {
    let dir = temp_dir("shortcuts");
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut session =
        create_workbench_runtime(&WorkbenchSettings::default(), host, &dir, WindowId::INVALID)
            .unwrap_or_else(|e| panic!("runtime init: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
        .unwrap_or_else(|e| panic!("toggle terminal: {e}"));
    let mut state = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.clone();
    state.shell.active_input = ActiveInput::Terminal;

    let first_id = state
        .controller
        .borrow()
        .terminal_slot()
        .active_session_raw()
        .unwrap_or_else(|| panic!("expected default terminal session"));
    assert_eq!(state.controller.borrow().terminal_slot().open_count(), 1);

    // Ctrl+C and Ctrl+D still pass through to the active PTY.
    assert_eq!(handle_terminal_chord(&mut state, VK_C, MOD_CONTROL), Some(true));
    assert_eq!(handle_terminal_chord(&mut state, VK_D, MOD_CONTROL), Some(true));
    assert_eq!(state.controller.borrow().terminal_slot().open_count(), 1);

    // Ctrl+Shift+T opens a second terminal tab.
    assert_eq!(handle_terminal_chord(&mut state, VK_T, MOD_CONTROL | MOD_SHIFT), Some(true));
    assert_eq!(state.controller.borrow().terminal_slot().open_count(), 2);
    assert_eq!(state.shell.active_input, ActiveInput::Terminal);

    // Ctrl+Shift+W respects confirm_close policy (Always defers via modal; Never closes immediately).
    state
        .controller
        .borrow_mut()
        .terminal_slot_mut()
        .set_confirm_close(kode_terminal::TerminalConfirmClose::Always);
    assert_eq!(handle_terminal_chord(&mut state, VK_W, MOD_CONTROL | MOD_SHIFT), Some(true));
    assert!(state.controller.borrow().terminal_slot().pending_close().is_some());
    assert!(state.controller.borrow_mut().terminal_slot_mut().cancel_pending_close());
    assert_eq!(state.controller.borrow().terminal_slot().open_count(), 2);

    // With confirm_close set to Never, Ctrl+Shift+W switches back immediately and drains async teardown.
    state
        .controller
        .borrow_mut()
        .terminal_slot_mut()
        .set_confirm_close(kode_terminal::TerminalConfirmClose::Never);
    assert_eq!(handle_terminal_chord(&mut state, VK_W, MOD_CONTROL | MOD_SHIFT), Some(true));
    assert_eq!(state.controller.borrow().terminal_slot().active_session_raw(), Some(first_id));
    wait_open_count(&state, 1);

    // Closing the final tab restores focus to the editor immediately.
    assert_eq!(handle_terminal_chord(&mut state, VK_W, MOD_CONTROL | MOD_SHIFT), Some(true));
    assert_eq!(state.shell.active_input, ActiveInput::Editor);
    wait_open_count(&state, 0);

    drop(state);
    drop(session);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn split_pane_ctrl_click_opens_demo_rs_and_skeleton_preserves_workspace_root() {
    use crate::workbench_app::terminal::layout_state::SplitAxis;

    let dir = temp_dir("split-links");
    fs::write(dir.join("demo.rs"), "pub fn shared_token() -> i32 { 1 }\n")
        .unwrap_or_else(|e| panic!("write demo.rs: {e}"));
    // Start via new_skeleton (matching production async startup where finish_init is skipped).
    let mut wb = crate::workbench_app::KodeWorkbench::new_skeleton(&dir)
        .unwrap_or_else(|e| panic!("skeleton init: {e}"));
    let shells = wb.terminal_slot().available_shells();
    assert!(!shells.is_empty());
    // Ensure default session records workspace_root even under skeleton startup.
    let first = wb
        .terminal_slot_mut()
        .open_in(TerminalTransport::LoopbackForTests, Some(&dir), 0)
        .unwrap_or_else(|e| panic!("open first: {e}"));
    let _ = wb.terminal_slot_mut().ensure_default_session_in(&shells[0].command, Some(&dir), 0);
    let second = wb
        .terminal_slot_mut()
        .split_active_with_transport(SplitAxis::Vertical, TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("split vertical: {e}"));

    let line = "--> demo.rs:1:1";
    for (id, is_active) in [(first, false), (second, true)] {
        let mut delta = GridDelta::new(
            TerminalRevision::INITIAL,
            TerminalSnapshotMeta::new(TerminalRevision::new(1), line.len() as u16, 8),
        )
        .with_full_repaint(true);
        let cells: Vec<TermCell> = line
            .chars()
            .map(|ch| TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0))
            .collect();
        assert!(delta.push_dirty_row(0, &cells));
        assert!(wb.terminal_slot_mut().apply_mirror_delta_for_test(id, is_active, &delta));
    }

    // Both split panes must inherit the workspace root and resolve `demo.rs:1:1`.
    for target in [first, second] {
        let action = wb
            .terminal_slot()
            .resolve_link_at_session(target, 0, 6, 8);
        assert_eq!(
            action,
            Some(ResolvedLinkAction::OpenFile {
                relative_path: "demo.rs".to_string(),
                line: 1,
                col: 1,
            })
        );
    }

    // Verify Split Down also resolves cleanly and opens demo.rs at line 1, col 1.
    let third = wb
        .terminal_slot_mut()
        .split_active_with_transport(SplitAxis::Horizontal, TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("split horizontal: {e}"));
    let mut delta3 = GridDelta::new(
        TerminalRevision::INITIAL,
        TerminalSnapshotMeta::new(TerminalRevision::new(1), line.len() as u16, 8),
    )
    .with_full_repaint(true);
    let cells3: Vec<TermCell> = line
        .chars()
        .map(|ch| TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0))
        .collect();
    assert!(delta3.push_dirty_row(0, &cells3));
    assert!(wb.terminal_slot_mut().apply_mirror_delta_for_test(third, true, &delta3));
    if let Some(ResolvedLinkAction::OpenFile {
        relative_path,
        line: ln,
        col,
    }) = wb.terminal_slot().resolve_link_at_session(third, 0, 6, 8)
    {
        wb.open_file_at(&relative_path, ln, col)
            .unwrap_or_else(|e| panic!("open demo.rs: {e}"));
    } else {
        panic!("expected OpenFile for horizontal split pane");
    }
    assert_eq!(wb.active_cursor_line_and_slice_byte(), Some((1, 0)));

    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn terminal_alt_arrows_switch_split_panes_and_pass_through_when_unsplit() {
    use crate::workbench_app::terminal::layout_state::SplitAxis;

    const MOD_ALT: u16 = 4;
    const VK_LEFT: u32 = 0x25;
    const VK_RIGHT: u32 = 0x27;

    let dir = temp_dir("alt-focus");
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut session =
        create_workbench_runtime(&WorkbenchSettings::default(), host, &dir, WindowId::INVALID)
            .unwrap_or_else(|e| panic!("runtime init: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
        .unwrap_or_else(|e| panic!("toggle terminal: {e}"));
    let mut state = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.clone();
    state.shell.active_input = ActiveInput::Terminal;

    // Single pane: Alt+Left/Right are unhandled so normal tab/history bindings still work.
    assert_eq!(handle_terminal_chord(&mut state, VK_LEFT, MOD_ALT), None);
    assert_eq!(handle_terminal_chord(&mut state, VK_RIGHT, MOD_ALT), None);

    // Split right: Alt+Left/Right cycle focus between the two live panes.
    let (pane_a, pane_b) = {
        let mut c = state.controller.borrow_mut();
        let slot = c.terminal_slot_mut();
        let a = slot
            .active_session_raw()
            .map(kode_terminal::TerminalSessionId::new)
            .unwrap_or_else(|| panic!("expected active pane"));
        let b = slot
            .split_active_with_transport(SplitAxis::Vertical, TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("split pane: {e}"));
        (a, b)
    };
    assert_eq!(state.controller.borrow().terminal_slot().active_session_raw(), Some(pane_b.raw()));
    assert_eq!(handle_terminal_chord(&mut state, VK_LEFT, MOD_ALT), Some(true));
    assert_eq!(state.controller.borrow().terminal_slot().active_session_raw(), Some(pane_a.raw()));
    assert_eq!(handle_terminal_chord(&mut state, VK_RIGHT, MOD_ALT), Some(true));
    assert_eq!(state.controller.borrow().terminal_slot().active_session_raw(), Some(pane_b.raw()));

    // Closing one split pane returns to single full-width pane with immediate focus on sibling.
    {
        let mut c = state.controller.borrow_mut();
        c.terminal_slot_mut()
            .set_confirm_close(kode_terminal::TerminalConfirmClose::Never);
    }
    assert_eq!(handle_terminal_chord(&mut state, VK_W, MOD_CONTROL | MOD_SHIFT), Some(true));
    assert_eq!(state.controller.borrow().terminal_slot().active_session_raw(), Some(pane_a.raw()));
    assert!(state.controller.borrow().terminal_slot().screen_view(8).split_panes.is_empty());
    assert_eq!(state.shell.active_input, ActiveInput::Terminal);

    drop(state);
    drop(session);
    let _ = fs::remove_dir_all(&dir);
}
