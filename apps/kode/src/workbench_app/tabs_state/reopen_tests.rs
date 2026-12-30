// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for `Ctrl+Shift+T` closed-tab capture, LIFO reopen, skipping, and palette dispatch.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use kpui::dock::DockTree;
use kpui::types::WindowId;

use super::ClosedTabRecord;
use super::reopen::{close_view_and_record, reopen_closed_tab};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::input::keymap::{FocusScope, ResolvedKeyAction, resolve_chord};
use crate::workbench_app::input::routing::route_global_key;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::search_quick_open::apply_quick_open_accept;
use crate::workbench_app::picker::KeymapPreset;
use crate::workbench_app::picker::key_recorder::RecordedBinding;
use crate::workbench_app::quick_open::QuickOpenAccept;
use crate::workbench_app::quick_open::commands_catalog::{QuickOpenAction, resolved_commands};

const MOD_SHIFT: u16 = 1;
const MOD_CONTROL: u16 = 2;
const VK_T: u32 = 0x54;

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "kode-reopen-tab-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn new_state(dir: &std::path::Path) -> WorkbenchState {
    let wb = KodeWorkbench::new(dir).unwrap_or_else(|e| panic!("open ws: {e}"));
    WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID)
}

fn write_numbered_file(dir: &std::path::Path, name: &str, prefix: &str, lines: usize) {
    let mut body = String::new();
    for i in 1..=lines {
        body.push_str(&format!("{prefix}_line_{i}\n"));
    }
    std::fs::write(dir.join(name), body).expect("write numbered file");
}

#[test]
fn lifo_multi_tab_close_and_reopen_restores_cursor_scroll_and_focus() {
    let dir = temp_dir("lifo");
    write_numbered_file(&dir, "a.rs", "alpha", 60);
    write_numbered_file(&dir, "b.rs", "beta", 60);
    write_numbered_file(&dir, "c.rs", "gamma", 60);

    let mut state = new_state(&dir);
    let vid_a = {
        let mut c = state.controller.borrow_mut();
        let a = c.open_file_at("a.rs", 12, 4).unwrap_or_else(|e| panic!("{e}"));
        c.restore_lsp_scroll_line(8);
        a.view_id()
    };
    let vid_b = {
        let mut c = state.controller.borrow_mut();
        let b = c.open_file_at("b.rs", 25, 3).unwrap_or_else(|e| panic!("{e}"));
        c.restore_lsp_scroll_line(15);
        b.view_id()
    };
    let _vid_c = {
        let mut c = state.controller.borrow_mut();
        c.open_file_at("c.rs", 1, 1).unwrap_or_else(|e| panic!("{e}"))
    };

    // Close a.rs (active) then b.rs (active) so b.rs is on top of the LIFO stack.
    {
        let mut c = state.controller.borrow_mut();
        c.activate_view(vid_a).unwrap_or_else(|e| panic!("{e}"));
        c.restore_lsp_scroll_line(8);
    }
    close_view_and_record(&mut state, vid_a, None).unwrap_or_else(|e| panic!("{e}"));
    {
        let mut c = state.controller.borrow_mut();
        c.activate_view(vid_b).unwrap_or_else(|e| panic!("{e}"));
        c.restore_lsp_scroll_line(15);
    }
    close_view_and_record(&mut state, vid_b, None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.w6.tabs_ui.closed_tabs.len(), 2);

    // First Ctrl+Shift+T restores b.rs and focuses it with saved cursor & scroll line.
    assert!(route_global_key(&mut state, VK_T, MOD_CONTROL | MOD_SHIFT, 0));
    {
        let c = state.controller.borrow();
        assert_eq!(c.active_display_path().as_deref(), Some("b.rs"));
        assert_eq!(c.active_nav_location().map(|(_, l, _)| l), Some(25));
        assert_eq!(c.active_view_state().scroll_line, 15);
    }

    // Second Ctrl+Shift+T restores a.rs and focuses it with saved cursor & scroll line.
    assert!(route_global_key(&mut state, VK_T, MOD_CONTROL | MOD_SHIFT, 0));
    {
        let c = state.controller.borrow();
        assert_eq!(c.active_display_path().as_deref(), Some("a.rs"));
        assert_eq!(c.active_nav_location().map(|(_, l, _)| l), Some(12));
        assert_eq!(c.active_view_state().scroll_line, 8);
    }
    assert!(state.shell.w6.tabs_ui.closed_tabs.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn empty_stack_reopen_is_noop() {
    let dir = temp_dir("empty");
    write_numbered_file(&dir, "keep.rs", "keep", 5);
    let mut state = new_state(&dir);
    state
        .controller
        .borrow_mut()
        .open_file("keep.rs")
        .unwrap_or_else(|e| panic!("{e}"));

    assert!(!reopen_closed_tab(&mut state));
    assert!(!route_global_key(&mut state, VK_T, MOD_CONTROL | MOD_SHIFT, 0));
    assert_eq!(
        state.controller.borrow().active_display_path().as_deref(),
        Some("keep.rs")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn already_open_and_deleted_entries_are_skipped_gracefully() {
    let dir = temp_dir("skip");
    write_numbered_file(&dir, "fallback.rs", "fb", 10);
    write_numbered_file(&dir, "already.rs", "al", 10);
    write_numbered_file(&dir, "gone.rs", "gn", 10);

    let mut state = new_state(&dir);
    let root_id = DockTree::new().root();
    // Keep already.rs open, delete gone.rs, push fallback -> already -> gone (LIFO top).
    state
        .controller
        .borrow_mut()
        .open_file("already.rs")
        .unwrap_or_else(|e| panic!("{e}"));
    std::fs::remove_file(dir.join("gone.rs")).expect("remove gone.rs");

    for name in ["fallback.rs", "already.rs", "gone.rs"] {
        state.shell.w6.tabs_ui.closed_tabs.push(ClosedTabRecord {
            path: PathBuf::from(name),
            cursor: (4, 1),
            scroll_y: 0.0,
            pane_id: root_id,
            tab_index: 0,
        });
    }

    assert!(reopen_closed_tab(&mut state));
    assert_eq!(
        state.controller.borrow().active_display_path().as_deref(),
        Some("fallback.rs")
    );
    assert_eq!(
        state.controller.borrow().active_nav_location().map(|(_, l, _)| l),
        Some(4)
    );
    assert!(state.shell.w6.tabs_ui.closed_tabs.is_empty());

    // Exhausted stack with another deleted record returns false cleanly.
    state.shell.w6.tabs_ui.closed_tabs.push(ClosedTabRecord {
        path: PathBuf::from("gone.rs"),
        cursor: (1, 1),
        scroll_y: 0.0,
        pane_id: root_id,
        tab_index: 0,
    });
    assert!(!reopen_closed_tab(&mut state));
    assert!(state.shell.w6.tabs_ui.closed_tabs.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn command_palette_registers_and_dispatches_reopen_closed_tab() {
    let dir = temp_dir("palette");
    write_numbered_file(&dir, "p.rs", "pal", 10);
    let mut state = new_state(&dir);

    let cmd = resolved_commands()
        .iter()
        .find(|c| c.id == "file.reopen_closed_tab")
        .unwrap_or_else(|| panic!("missing file.reopen_closed_tab command"));
    assert_eq!(cmd.shortcut, "Ctrl+Shift+T");
    assert_eq!(cmd.action, QuickOpenAction::ReopenClosedTab);
    assert_eq!(
        crate::workbench_app::i18n::tr_in(kode_core::i18n::LocaleId::EnUs, cmd.title_key),
        "Reopen Closed Tab"
    );
    assert_eq!(
        crate::workbench_app::i18n::tr_in(kode_core::i18n::LocaleId::ZhCn, cmd.title_key),
        "重新打开已关闭的标签页"
    );

    let vid = state
        .controller
        .borrow_mut()
        .open_file("p.rs")
        .unwrap_or_else(|e| panic!("{e}"))
        .view_id();
    close_view_and_record(&mut state, vid, None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.shell.w6.tabs_ui.closed_tabs.len(), 1);

    apply_quick_open_accept(
        &mut state,
        QuickOpenAccept::RunCommand {
            id: cmd.id,
            action: cmd.action,
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        state.controller.borrow().active_display_path().as_deref(),
        Some("p.rs")
    );
    assert!(state.shell.w6.tabs_ui.closed_tabs.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn keymap_resolution_respects_presets_eclipse_and_user_overrides() {
    assert_eq!(
        resolve_chord(KeymapPreset::IntelliJIdea, &[], FocusScope::Editor, "Ctrl+Shift+T"),
        Some(ResolvedKeyAction::ReopenClosedTab)
    );
    assert_eq!(
        resolve_chord(KeymapPreset::VsCode, &[], FocusScope::Editor, "Ctrl+Shift+T"),
        Some(ResolvedKeyAction::ReopenClosedTab)
    );
    // Eclipse keeps its existing Ctrl+Shift+T -> workspace symbol binding without conflict.
    assert_eq!(
        resolve_chord(KeymapPreset::Eclipse, &[], FocusScope::Editor, "Ctrl+Shift+T"),
        Some(ResolvedKeyAction::WorkspaceSymbol)
    );
    let overrides = vec![RecordedBinding {
        action_id: "file.reopen_closed_tab".to_owned(),
        chord: "Ctrl+Alt+T".to_owned(),
        when: String::new(),
    }];
    assert_eq!(
        resolve_chord(
            KeymapPreset::IntelliJIdea,
            &overrides,
            FocusScope::Editor,
            "Ctrl+Alt+T"
        ),
        Some(ResolvedKeyAction::ReopenClosedTab)
    );
    assert_eq!(
        resolve_chord(
            KeymapPreset::IntelliJIdea,
            &overrides,
            FocusScope::Editor,
            "Ctrl+Shift+T"
        ),
        None
    );
}
