// @author kongweiguang

//! Targeted regression tests covering WP-U1b audit findings P0-01..P2-04.

use std::fs;
use std::time::{Duration, Instant};

use kpui::platform::PlatformEvent;
use kpui::prelude::{CloseDecision, Px, Size, WindowId};

use super::super::TempWorkspace;
use super::super::v7::support::{key, new_session, subtree};
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::{
    ActiveInput, DockArea, DrawerMode, PanelId, effective_side_docks,
};

/// P0-01: typing `"abc"` sequentially into a >2 MiB document produces `"abc"`, never `"cba"`.
#[test]
fn p0_01_typing_into_2mib_document_preserves_order() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let large = format!("{}\n", "x".repeat(2 * 1024 * 1024 + 64));
    fs::write(workspace.root().join("big.txt"), &large).unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 1440.0, 900.0);
    session
        .controller
        .borrow_mut()
        .open_file("big.txt")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .clone();
    state.shell.active_input = ActiveInput::Editor;
    for ch in ["a", "b", "c"] {
        let ev = PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: ch.to_string(),
            from_ime: false,
        };
        assert!(handle_platform_event(&mut state, &ev));
    }
    let controller = session.controller.borrow();
    let buffer = controller
        .active_buffer()
        .unwrap_or_else(|| panic!("active buffer missing"));
    let prefix = buffer
        .read_range(kode_buffer::ByteOffset(0), kode_buffer::ByteOffset(6))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(&prefix, b"abcxxx");
}

/// P1-02: collapsing Search or switching tabs restores Editor focus cleanly.
#[test]
fn p1_02_hidden_search_never_steals_typing_focus() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    session
        .dispatch_message(WorkbenchMsg::FocusSearch)
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Search))
        .unwrap_or_else(|e| panic!("{e}"));
    let mut state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .clone();
    assert_eq!(state.shell.active_input, ActiveInput::Editor);
    let ev = PlatformEvent::TextInput {
        window: WindowId::INVALID,
        text: "你好".to_string(),
        from_ime: true,
    };
    assert!(handle_platform_event(&mut state, &ev));
    assert!(state.shell.search_query.is_empty());
}

/// P1-03: Settings modal blocks Backspace/typing, Ctrl+, suppresses leaked ',', and exact mods gate Save.
#[test]
fn p1_03_modal_gating_exact_modifiers_and_ctrl_comma_suppression() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 1440.0, 900.0);
    let initial_text = session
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
    // Ctrl+, opens Settings and suppresses the trailing ',' TextInput.
    let ctrl_comma = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0xBC,
        pressed: true,
        modifiers: 2,
    };
    let leaked_comma = PlatformEvent::TextInput {
        window: WindowId::INVALID,
        text: ",".to_string(),
        from_ime: false,
    };
    assert!(handle_platform_event(&mut state, &ctrl_comma));
    assert!(state.shell.settings_open);
    assert!(handle_platform_event(&mut state, &leaked_comma));
    // While Settings is open, Backspace and text must not touch Editor.
    let back = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x08,
        pressed: true,
        modifiers: 0,
    };
    assert!(!handle_platform_event(&mut state, &back));
    assert!(!handle_platform_event(
        &mut state,
        &PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: "Z".to_string(),
            from_ime: false,
        }
    ));
    let after = session
        .controller
        .borrow()
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    assert_eq!(after, initial_text);

    // Close Settings, then verify an unbound modified S chord does not match plain Ctrl+S.
    // (`Ctrl+Shift+S` is bound to Save All across dirty file-backed tabs.)
    state.shell.settings_open = false;
    let ctrl_shift_alt_s = key_event(0x53, 7);
    assert!(!handle_platform_event(&mut state, &ctrl_shift_alt_s));
    assert_paired_key_and_char_inputs(&mut state, &session, &initial_text);
}

fn key_event(virtual_key: u32, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key,
        pressed: true,
        modifiers,
    }
}

fn char_event(text: &str) -> PlatformEvent {
    PlatformEvent::TextInput {
        window: WindowId::INVALID,
        text: text.to_string(),
        from_ime: false,
    }
}

/// Pairs every physical editing key with its Win32 `TranslateMessage` control char (`WM_CHAR`).
fn assert_paired_key_and_char_inputs(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    session: &super::super::v7::support::Session,
    initial_text: &str,
) {
    assert!(handle_platform_event(state, &key_event(0x0D, 0)));
    assert!(!handle_platform_event(state, &char_event("\r")));
    assert!(handle_platform_event(state, &key_event(0x09, 0)));
    assert!(!handle_platform_event(state, &char_event("\t")));
    assert!(handle_platform_event(state, &key_event(0x08, 0)));
    assert!(!handle_platform_event(state, &char_event("\x08")));
    assert!(handle_platform_event(state, &key_event(0x4A, 2)));
    assert!(handle_platform_event(state, &char_event("\n")));
    let edited = session
        .controller
        .borrow()
        .active_buffer()
        .and_then(|b| b.read_text().ok())
        .unwrap_or_default();
    assert_eq!(edited, format!("\n   {initial_text}"));
}

/// P1-04 & P1-05: per-view scroll never leaks and wide-line End+X stays horizontally visible at 960px.
#[test]
fn p1_04_05_per_view_scroll_and_wide_line_visibility_at_960px() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let long_doc = (0..120)
        .map(|i| format!("let line_{i:03} = \"{}\";\n", "a".repeat(100)))
        .collect::<String>();
    fs::write(workspace.root().join("long.rs"), long_doc).unwrap_or_else(|e| panic!("{e}"));
    let short_doc = "fn s() {}\nlet b = 1;\nlet c = 2;\n";
    fs::write(workspace.root().join("short.rs"), short_doc).unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 960.0, 600.0);
    let long_view = session
        .controller
        .borrow_mut()
        .open_file("long.rs")
        .unwrap_or_else(|e| panic!("{e}"))
        .view_id();
    let short_view = session
        .controller
        .borrow_mut()
        .open_file("short.rs")
        .unwrap_or_else(|e| panic!("{e}"))
        .view_id();

    session
        .controller
        .borrow_mut()
        .activate_view(long_view)
        .unwrap_or_else(|e| panic!("{e}"));
    let cols = crate::workbench_app::emit::editor_columns_for(
        960.0,
        crate::workbench_app::shell_state::SideDockVisibility {
            left: true,
            right: false,
        },
    );
    session
        .controller
        .borrow_mut()
        .set_viewport_metrics(22, cols);
    assert!(session.controller.borrow_mut().scroll_active_vertical(80));
    session.controller.borrow_mut().set_cursor_column_edge(true);
    session
        .controller
        .borrow_mut()
        .insert_text_at_cursor("X")
        .unwrap_or_else(|e| panic!("{e}"));
    let long_state = session.controller.borrow().active_view_state();
    assert!(long_state.scroll_col > 0);
    let long_proj = session
        .controller
        .borrow()
        .view_for_viewport(Size::new(Px(960.0), Px(600.0)), DrawerMode::Hidden);
    let first_len = long_proj.editor_lines[0].text.chars().count();
    assert!(long_state.scroll_col < first_len);

    // Switching to short.rs restores scroll_line == 0 and shows its actual content.
    session
        .controller
        .borrow_mut()
        .activate_view(short_view)
        .unwrap_or_else(|e| panic!("{e}"));
    let short_proj = session
        .controller
        .borrow()
        .view_for_viewport(Size::new(Px(960.0), Px(600.0)), DrawerMode::Hidden);
    assert_eq!(short_proj.editor_scroll_line, 0);
    assert_eq!(short_proj.editor_lines[0].text, "fn s() {}");
}

/// P1-07: narrow 480x360 auto-collapses inline side docks so editor and topbar never crush.
#[test]
fn p1_07_narrow_480x360_collapses_side_docks() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 480.0, 360.0);
    assert_eq!(
        effective_side_docks(
            480.0,
            crate::workbench_app::shell_state::SideDockVisibility {
                left: true,
                right: false,
            },
        ),
        crate::workbench_app::shell_state::SideDockVisibility {
            left: false,
            right: false,
        }
    );
    assert!(subtree(&session, key("kode/dock/left")).is_empty());
    assert!(!subtree(&session, key("kode/editor/card")).is_empty());
    assert!(!subtree(&session, key("kode/topbar/settings")).is_empty());
}

/// P1-09 & P1-10: terminal-only close approves cleanly without calling unrelated save.
#[test]
fn p1_09_10_terminal_only_close_skips_save() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    let welcome = session
        .controller
        .borrow()
        .document_registry()
        .views_for_document(
            session
                .controller
                .borrow()
                .document_registry()
                .document_for_key(&kode_core::services::ResourceKey::Welcome)
                .unwrap_or_else(|| panic!("welcome missing"))
                .document_id(),
        )[0];
    session
        .controller
        .borrow_mut()
        .activate_view(welcome)
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .controller
        .borrow_mut()
        .open_loopback_terminal()
        .unwrap_or_else(|e| panic!("{e}"));
    let valid_window = WindowId::new(0, std::num::NonZeroU32::MIN);
    assert_eq!(
        session
            .runtime
            .negotiate_close(valid_window)
            .unwrap_or_else(|e| panic!("{e}")),
        CloseDecision::Veto
    );
    let _ = session.runtime.take_pending_effects();
    session
        .dispatch_message(WorkbenchMsg::SaveAndApproveClose)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(session.controller.borrow().pending_close_report().is_none());
    let effects = session.runtime.take_pending_effects();
    assert!(
        effects
            .iter()
            .any(|effect| effect.tag() == crate::workbench_app::messages::WINDOW_CLOSE_EFFECT)
    );
}

/// P1-11 & P1-13: real ignore toggle reloads gitignored dir and locate reveals nested file.
#[test]
fn p1_11_13_ignore_toggle_and_progressive_locate() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join(".gitignore"), "generated/\n")
        .unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(workspace.root().join("generated")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join("generated/out.rs"), "fn g() {}\n")
        .unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(workspace.root().join("deep/sub")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join("deep/sub/leaf.rs"), "fn l() {}\n")
        .unwrap_or_else(|e| panic!("{e}"));

    let mut controller = crate::workbench_app::KodeWorkbench::new(workspace.root())
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = controller
        .toggle_ignored_files()
        .unwrap_or_else(|e| panic!("{e}"));
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        controller.poll_services();
        if controller
            .view()
            .explorer_rows
            .iter()
            .any(|r| r.path == "generated")
        {
            break;
        }
        std::thread::yield_now();
    }
    assert!(
        controller
            .view()
            .explorer_rows
            .iter()
            .any(|r| r.path == "generated")
    );

    // Open and locate nested file whose ancestors have never been expanded.
    controller
        .open_file("deep/sub/leaf.rs")
        .unwrap_or_else(|e| panic!("{e}"));
    controller
        .locate_active_file()
        .unwrap_or_else(|e| panic!("{e}"));
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        controller.poll_services();
        if controller
            .view()
            .explorer_rows
            .iter()
            .any(|r| r.path == "deep/sub/leaf.rs" && r.selected)
        {
            break;
        }
        std::thread::yield_now();
    }
    assert!(
        controller
            .view()
            .explorer_rows
            .iter()
            .any(|r| r.path == "deep/sub/leaf.rs" && r.selected)
    );
}

/// P1-12, P2-01, P2-02: notices persist until dismissed, `OpenCommit` is idempotent, prompt cancels cleanly.
#[test]
fn p1_12_p2_01_02_notices_idempotent_open_commit_and_prompt() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    session
        .dispatch_message(WorkbenchMsg::CommitStub)
        .unwrap_or_else(|e| panic!("{e}"));
    // Opening Notifications must NOT clear the active notice.
    session
        .dispatch_message(WorkbenchMsg::MovePanel(
            PanelId::Notifications,
            DockArea::Right,
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .notice
            .is_some()
    );
    session
        .dispatch_message(WorkbenchMsg::DismissNotice)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .notice
            .is_none()
    );

    // OpenCommit is idempotent (calling twice leaves Commit open).
    session
        .dispatch_message(WorkbenchMsg::OpenCommit)
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::OpenCommit)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .is_active(PanelId::Commit)
    );

    // NewFile opens naming prompt without mutating filesystem; Cancel leaves root untouched.
    session
        .dispatch_message(WorkbenchMsg::NewFile)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .new_entry_prompt
            .is_some()
    );
    assert!(!workspace.root().join("untitled-1.txt").exists());
    session
        .dispatch_message(WorkbenchMsg::CancelNewEntry)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .new_entry_prompt
            .is_none()
    );
}
