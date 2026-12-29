// @author kongweiguang

//! Round 3 regression tests for WP-U1b data integrity, input ownership, layout, and Explorer races.

use std::fs;
use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use kode_buffer::ByteOffset;
use kode_core::services::ViewId;
use kpui::platform::PlatformEvent;
use kpui::prelude::{CloseDecision, Px, Size, WindowId};

use super::super::TempWorkspace;
use super::super::v7::support::new_session;
use crate::workbench_app::controller::CommittedPaneHeights;
use crate::workbench_app::emit::{clip_line_window, editor_columns_for, visible_tab_window};
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::model::TabView;
use crate::workbench_app::shell_state::{ActiveInput, DrawerMode, PanelId, SideDockVisibility};

fn valid_window() -> WindowId {
    WindowId::new(0, NonZeroU32::MIN)
}

/// P0-01: `DiscardAndApproveClose` fails closed without destroying the registry when a stream lock is held.
#[test]
fn r3_p0_01_discard_and_close_persists_wal_barrier() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let doc_path = workspace.root().join("discard_me.txt");
    fs::write(&doc_path, b"original-content").unwrap_or_else(|e| panic!("{e}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    let (file_doc_id, untitled_doc_id) = {
        let mut controller = session.controller.borrow_mut();
        let file_doc = controller
            .open_file("discard_me.txt")
            .unwrap_or_else(|e| panic!("{e}"))
            .document_id();
        controller
            .edit_active(ByteOffset(0), ByteOffset(8), "discarded")
            .unwrap_or_else(|e| panic!("{e}"));
        controller
            .active_buffer()
            .unwrap_or_else(|| panic!("active buffer missing"))
            .flush_recovery()
            .unwrap_or_else(|e| panic!("{e}"));
        controller.new_untitled().unwrap_or_else(|e| panic!("{e}"));
        controller
            .edit_active(ByteOffset(0), ByteOffset(0), "scratch")
            .unwrap_or_else(|e| panic!("{e}"));
        let untitled_doc = controller
            .document_registry()
            .active_document_id()
            .unwrap_or_else(|| panic!("untitled doc missing"));
        (file_doc, untitled_doc)
    };
    assert_eq!(
        session
            .runtime
            .negotiate_close(valid_window())
            .unwrap_or_else(|e| panic!("{e}")),
        CloseDecision::Veto
    );
    // Adding a new terminal after prompt must force revalidation veto without discarding WAL.
    let _ = session
        .controller
        .borrow_mut()
        .open_loopback_terminal()
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::DiscardAndApproveClose)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        session.controller.borrow().pending_close_report().is_some(),
        "new blocker must keep close veto active"
    );

    // With TextBuffer::discard_recovery holding its own live stream lock, approved discard
    // writes a durable barrier, clears pending close, and emits the close effect cleanly.
    let _ = session.runtime.take_pending_effects();
    session
        .dispatch_message(WorkbenchMsg::DiscardAndApproveClose)
        .unwrap_or_else(|e| panic!("{e}"));
    {
        let controller = session.controller.borrow();
        assert!(controller.pending_close_report().is_none());
        assert_eq!(
            controller
                .document_registry()
                .document(untitled_doc_id)
                .and_then(|entry| entry.buffer().read_text().ok())
                .as_deref(),
            Some("scratch")
        );
    }
    assert!(
        session
            .runtime
            .take_pending_effects()
            .iter()
            .any(|effect| effect.tag() == crate::workbench_app::messages::WINDOW_CLOSE_EFFECT)
    );
    drop(session);
    let reopened = kode_buffer::TextBuffer::open_recovering(
        &doc_path,
        kode_buffer::DocumentId::new(file_doc_id.raw()),
    )
    .unwrap_or_else(|e| panic!("reopen after discard failed: {e}"));
    assert_eq!(
        reopened.read_text().unwrap_or_else(|e| panic!("{e}")),
        "original-content"
    );
}

/// P0-02: `End` followed by typing `X` on a 300,000-byte line appends at byte 300,000.
#[test]
fn r3_p0_02_end_on_300kb_line_appends_at_exact_end() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let source = "a".repeat(300_000);
    fs::write(workspace.root().join("wide.txt"), &source).unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 1440.0, 900.0);
    let mut controller = session.controller.borrow_mut();
    controller
        .open_file("wide.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    controller.set_cursor_column_edge(true);
    assert_eq!(controller.active_view_state().offset, 300_000);
    controller
        .insert_text_at_cursor("X")
        .unwrap_or_else(|e| panic!("{e}"));
    let buf = controller
        .active_buffer()
        .unwrap_or_else(|| panic!("active buffer missing"));
    assert_eq!(buf.len(), 300_001);
    let tail = buf
        .read_range(ByteOffset(299_998), ByteOffset(300_001))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(&tail, b"aaX");
}

/// P1-01: confirming `new_entry_prompt` with paired Enter + `\r` leaks zero newlines into the file.
#[test]
fn r3_p1_01_prompt_enter_does_not_leak_newline_into_opened_file() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    session
        .dispatch_message(WorkbenchMsg::NewFile)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .clone();
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::TextInput {
            window: valid_window(),
            text: "fresh.txt".to_string(),
            from_ime: false,
        }
    ));
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput {
            window: valid_window(),
            virtual_key: 0x0D,
            pressed: true,
            modifiers: 0,
        }
    ));
    assert!(!handle_platform_event(
        &mut state,
        &PlatformEvent::TextInput {
            window: valid_window(),
            text: "\r".to_string(),
            from_ime: false,
        }
    ));
    let content = session
        .controller
        .borrow()
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    assert_eq!(content, "");
}

/// P1-02: Editor remains active at 720x450 in Kode v5 because `FullBody` auto-hide is retired.
#[test]
fn r3_p1_02_hidden_editor_and_search_ignore_keystrokes() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 720.0, 450.0);
    let before = session
        .controller
        .borrow()
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    let mut state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .clone();
    state.shell.viewport_width = 720.0;
    state.shell.viewport_height = 450.0;
    state.shell.bottom.open = true;
    state.shell.bottom.active = PanelId::Git;
    state.shell.active_input = ActiveInput::Editor;
    // With FullBody auto-hide retired, Editor stays visible and accepts input at 720x450.
    let z = PlatformEvent::TextInput { window: valid_window(), text: "Z".to_string(), from_ime: false };
    assert!(handle_platform_event(&mut state, &z));
    let cur = session.controller.borrow().active_buffer().and_then(|b| b.read_text().ok()).unwrap_or_default();
    assert_ne!(cur, before);

    // At 480x360 both side docks are effectively hidden so Search cannot absorb typing.
    state.shell.viewport_width = 480.0;
    state.shell.viewport_height = 360.0;
    state.shell.bottom.open = false;
    state.shell.left.open = true;
    state.shell.left.active = PanelId::Search;
    state.shell.active_input = ActiveInput::Search;
    assert!(!handle_platform_event(
        &mut state,
        &PlatformEvent::TextInput {
            window: valid_window(),
            text: "hidden".to_string(),
            from_ime: false,
        },
    ));
    assert!(!handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput {
            window: valid_window(),
            virtual_key: 0x08,
            pressed: true,
            modifiers: 0,
        },
    ));
    assert!(state.shell.search_query.is_empty());
    let after_search = session
        .controller
        .borrow()
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    assert_eq!(after_search, cur);
}

/// P1-03: pending close dialog beats `new_entry_prompt` on Enter and Escape.
#[test]
fn r3_p1_03_close_dialog_precedence_over_new_entry_prompt() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    session
        .controller
        .borrow_mut()
        .edit_active(ByteOffset(0), ByteOffset(0), "x")
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::NewFile)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .clone();
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::TextInput {
            window: valid_window(),
            text: "should_not_exist.txt".to_string(),
            from_ime: false,
        }
    ));
    assert_eq!(
        session.controller.borrow_mut().resolve_close(false),
        CloseDecision::Veto
    );
    assert!(!handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput {
            window: valid_window(),
            virtual_key: 0x0D,
            pressed: true,
            modifiers: 0,
        }
    ));
    assert!(!workspace.root().join("should_not_exist.txt").exists());
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput {
            window: valid_window(),
            virtual_key: 0x1B,
            pressed: true,
            modifiers: 0,
        }
    ));
    assert!(session.controller.borrow().pending_close_report().is_none());
    assert!(state.shell.new_entry_prompt.is_some());
}

/// P1-04: 10,000-char ASCII and 100-emoji lines keep `End` + `X` visible inside the viewport.
#[test]
fn r3_p1_04_horizontal_scroll_10k_ascii_and_100_emoji() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let ascii = "a".repeat(10_000);
    let emojis = "😀".repeat(100);
    fs::write(workspace.root().join("ascii10k.txt"), &ascii).unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join("emoji100.txt"), &emojis).unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 960.0, 600.0);
    let cols = editor_columns_for(
        960.0,
        SideDockVisibility {
            left: true,
            right: false,
        },
    );
    let mut controller = session.controller.borrow_mut();
    controller.set_viewport_metrics(20, cols);

    controller
        .open_file("ascii10k.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    controller.set_cursor_column_edge(true);
    controller
        .insert_text_at_cursor("X")
        .unwrap_or_else(|e| panic!("{e}"));
    let view = controller.view_for_viewport(Size::new(Px(960.0), Px(600.0)), DrawerMode::Hidden);
    assert!(view.editor_lines[0].text.ends_with('X'));
    assert!(view.editor_lines[0].cursor_in_slice.is_some());

    controller
        .open_file("emoji100.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    controller.set_cursor_column_edge(true);
    controller
        .insert_text_at_cursor("X")
        .unwrap_or_else(|e| panic!("{e}"));
    let emoji_state = controller.active_view_state();
    let emoji_view =
        controller.view_for_viewport(Size::new(Px(960.0), Px(600.0)), DrawerMode::Hidden);
    let (visible, _) = clip_line_window(
        &emoji_view.editor_lines[0].text,
        &emoji_view.editor_lines[0].spans,
        emoji_state.scroll_col,
        cols,
    );
    assert!(!visible.is_empty());
    assert!(visible.ends_with('X'));
}

/// P1-05: CRLF is one editing unit and horizontal/vertical movement respects grapheme boundaries.
#[test]
fn r3_p1_05_crlf_and_grapheme_cursor_boundaries() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join("crlf.txt"), "a\r\nb\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join("emoji.txt"), "a👨‍👩‍👧b\nxyzw\n").unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 1440.0, 900.0);
    let mut controller = session.controller.borrow_mut();

    controller
        .open_file("crlf.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    controller.move_cursor(1, 0);
    assert_eq!(controller.active_view_state().offset, 3);
    assert!(
        controller
            .backspace_at_cursor()
            .unwrap_or_else(|e| panic!("{e}"))
    );
    let crlf_after = controller
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    assert_eq!(crlf_after, "ab\n");

    controller
        .open_file("emoji.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    controller.move_cursor(0, 1);
    let after_a = controller.active_view_state().offset;
    assert_eq!(after_a, 1);
    controller.move_cursor(0, 1);
    let after_family = controller.active_view_state().offset;
    assert_eq!(after_family, 1 + "👨‍👩‍👧".len() as u64);
    // Moving down keeps logical grapheme col 2 (not raw UTF-8 byte offset).
    controller.move_cursor(1, 0);
    let line2_start = "a👨‍👩‍👧b\n".len() as u64;
    assert_eq!(controller.active_view_state().offset, line2_start + 2);
}

/// P1-06: editing a shared buffer transforms inactive split views attached to the same document.
#[test]
fn r3_p1_06_split_view_cursor_transform() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join("shared.txt"), "x".repeat(200))
        .unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 1440.0, 900.0);
    let mut controller = session.controller.borrow_mut();
    let view_a = controller
        .open_file("shared.txt")
        .unwrap_or_else(|e| panic!("{e}"))
        .view_id();
    for _ in 0..100 {
        controller.move_cursor(0, 1);
    }
    assert_eq!(controller.active_view_state().offset, 100);
    controller.split_active().unwrap_or_else(|e| panic!("{e}"));
    let prefix = "01234567890123456789";
    controller
        .edit_active(ByteOffset(0), ByteOffset(0), prefix)
        .unwrap_or_else(|e| panic!("{e}"));
    controller
        .activate_view(view_a)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(controller.active_view_state().offset, 120);
}

/// P1-07 & P1-08 & P1-09: shared line budget, real Diff flag, bounded tab rail, and huge Git defer.
#[test]
fn r3_p1_07_08_09_budget_tabs_and_huge_git_defer() {
    assert_eq!(
        CommittedPaneHeights::default().editor_visible_lines(600.0, DrawerMode::Split, false),
        15
    );

    let tabs: Vec<TabView> = (0..6)
        .map(|i| TabView {
            view_id: ViewId::new(i + 1),
            label: format!("file_{i}.rs"),
            path: format!("src/file_{i}.rs"),
            active: i == 5,
            dirty: false,
            markdown: false,
        })
        .collect();
    let (range, hidden) = visible_tab_window(&tabs, 328.0, 4);
    assert!(hidden > 0);
    assert!(range.contains(&5));

    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let huge = "x".repeat(2 * 1024 * 1024);
    fs::write(workspace.root().join("huge.txt"), &huge).unwrap_or_else(|e| panic!("{e}"));
    let mut controller = crate::workbench_app::KodeWorkbench::new(workspace.root())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!controller.is_diff_toolbar_active());
    controller
        .open_file("huge.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    controller.refresh_git_for_test();
    let warning = controller.last_git_warning().unwrap_or_default();
    assert!(
        warning.contains("deferred") || warning.contains("unavailable"),
        "expected deferred Git diff warning, got: {warning}"
    );
    controller.set_diff_view_active(true);
    assert!(controller.is_diff_toolbar_active());
}

/// P1-11: rapid ignore toggle on then off never leaves ignored entries visible after settling.
#[test]
fn r3_p1_11_explorer_generation_rejects_stale_ignored_toggle() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join(".gitignore"), "secret_gen/\n")
        .unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(workspace.root().join("secret_gen")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join("secret_gen/x.rs"), "fn x() {}\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut controller = crate::workbench_app::KodeWorkbench::new(workspace.root())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        controller
            .toggle_ignored_files()
            .unwrap_or_else(|e| panic!("{e}"))
    );
    assert!(
        !controller
            .toggle_ignored_files()
            .unwrap_or_else(|e| panic!("{e}"))
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        controller.poll_services();
        std::thread::yield_now();
    }
    assert!(
        !controller
            .view()
            .explorer_rows
            .iter()
            .any(|row| row.path == "secret_gen")
    );
}
