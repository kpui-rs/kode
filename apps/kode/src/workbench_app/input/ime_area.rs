// @author kongweiguang
#![deny(unsafe_code)]

//! Universal `SetImeCursorArea` positioning across Editor, Search, Commit, and Terminal,
//! plus atomic single-`EditTransaction` multi-cursor IME phrase commits.
//!
//! The candidate window is anchored to the *actual* caret rectangle resolved from committed
//! text-node geometry (never an estimated character width), so it tracks scrolling, DPI, font
//! size, and fold-aware display rows. Every composition is reconciled against its starting
//! target here before a new area is published.

mod surfaces;

#[cfg(test)]
use kode_editor::multicursor::MultiCursorCommand;
use kpui::platform::PlatformCommand;
use kpui::prelude::{EventCtx, Px, Rect, WindowId};
use kpui::types::{ImeTargetSnapshot, Revision};

#[cfg(test)]
use self::surfaces::{
    FIND_CARD_KEY, FIND_QUERY_BOX_KEY, FIND_QUERY_TEXT_KEY, TERMINAL_GRID_KEY,
    TERMINAL_ROW_KEY_BASE, terminal_col_to_byte,
};
use self::surfaces::{active_preedit_len, resolve_active_ime_area};
use crate::workbench_app::messages::WorkbenchState;

/// Computes and queues `SetImeCursorArea` and `SetImeTarget` exclusion rect for the focused
/// input surface across Editor, `QuickOpen`, Settings, Explorer, Search, Git, Branch, and Terminal.
pub(super) fn sync_ime_cursor_area(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    window: WindowId,
    last_ime_area: &mut Option<Rect<Px>>,
) {
    if !window.is_defined() {
        return;
    }
    // Cancel a composition whose recorded target no longer owns focus (tab/panel/input switch)
    // before its preedit caret can anchor the candidate window over a foreign surface.
    let _ = super::ime::reconcile_composition_target(state);
    let Some(area) = resolve_active_ime_area(state, ctx) else {
        return;
    };
    // Expand the exclusion rect across active preedit text so the candidate window never covers
    // live inline composition glyphs.
    let preedit_len = active_preedit_len(state);
    let excl_width = if preedit_len > 0 {
        let cell_w = crate::workbench_app::font_metrics::TextMetrics::for_font_size(f32::from(
            state.shell.settings.font_size.max(8),
        ))
        .cell_width_px();
        area.size.width.0.max((preedit_len as f32) * cell_w * 0.5)
    } else {
        area.size.width.0.max(1.0)
    };
    let exclusion = Rect::from_xywh(
        area.origin.x.0,
        area.origin.y.0,
        excl_width,
        area.size.height.0.max(1.0),
    );
    let changed = last_ime_area.is_none_or(|prev| {
        (prev.origin.x.0 - area.origin.x.0).abs() > 0.5
            || (prev.origin.y.0 - area.origin.y.0).abs() > 0.5
            || (prev.size.width.0 - area.size.width.0).abs() > 0.5
            || (prev.size.height.0 - area.size.height.0).abs() > 0.5
    });
    if changed {
        *last_ime_area = Some(area);
        let doc_rev = state
            .controller
            .try_borrow()
            .ok()
            .and_then(|c| c.active_document_identity().map(|(_, rev)| rev))
            .unwrap_or(0);
        let snapshot = ImeTargetSnapshot::new(
            doc_rev,
            exclusion,
            area,
            Revision::INITIAL,
        )
        .with_window_id(window)
        .with_focused_target_generation(state.shell.active_input as u64 + 1)
        .with_base_session_revision(doc_rev)
        .with_document_revision(doc_rev)
        .with_line_height(Px(area.size.height.0.max(1.0)));
        state.pending_commands.push(PlatformCommand::SetImeTarget {
            window,
            snapshot,
        });
        state
            .pending_commands
            .push(PlatformCommand::SetImeCursorArea { window, area });
    }
}

/// Inserts a committed IME phrase at primary and all unique extra carets via `SelectionSet::edit_each`
/// as ONE atomic non-coalescing `EditTransaction`.
#[cfg(test)]
pub(super) fn handle_multi_cursor_commit(state: &mut WorkbenchState, text: &str) -> bool {
    let extra_raw = state.shell.w6.editor_extra_carets.clone();
    let extra_sels = state.shell.w6.editor_extra_selections.clone();
    let tab_width = match state.shell.settings.tab_size {
        2 => 2,
        8 => 8,
        _ => 4,
    };
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| {
            c.ensure_active_selection_set(&extra_raw, &extra_sels);
            let opts = c.multicursor_edit_options(tab_width, false);
            c.apply_multicursor_command_tuple(
                &MultiCursorCommand::InsertText(text.to_owned()),
                &opts,
                true,
            )
        });
    match result {
        Ok((count, extra_carets, extra_selections)) => {
            state.shell.w6.multi_cursor_count = count.max(1);
            state.shell.w6.editor_extra_carets = extra_carets;
            state.shell.w6.editor_extra_selections = extra_selections;
            true
        }
        Err(error) => {
            state.shell.notice = Some(error);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::workbench_app::controller::KodeWorkbench;

    use crate::workbench_app::shell_state::ActiveInput;

    #[test]
    fn multi_cursor_ime_commit_is_one_atomic_undo_step_across_all_carets() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("kode-p7-ime-mc-{}-{nanos}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("mc.txt");
        let _ = fs::write(&file, "a\nb\nc\n");

        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        let _ = wb.open_file("mc.txt").unwrap_or_else(|e| panic!("{e}"));
        wb.place_cursor_at_byte(1, false);
        let win_gen = std::num::NonZeroU32::new(1).unwrap_or_else(|| panic!("nonzero"));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::new(1, win_gen));
        state.shell.w6.editor_extra_carets = vec![3, 5, 999];

        assert!(handle_multi_cursor_commit(&mut state, "你好"));
        let after = state
            .controller
            .borrow()
            .active_tab()
            .and_then(|t| t.buffer().read_text().ok())
            .unwrap_or_default();
        assert_eq!(after, "a你好\nb你好\nc你好\n你好");

        // ONE single Undo step must revert ALL carets back to the original text.
        assert_eq!(state.controller.borrow_mut().undo_active(), Ok(true));
        let reverted = state
            .controller
            .borrow()
            .active_tab()
            .and_then(|t| t.buffer().read_text().ok())
            .unwrap_or_default();
        assert_eq!(reverted, "a\nb\nc\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn three_cursor_ime_preedit_preserves_carets_and_commits_atomically() {
        use crate::workbench_app::input::editor::pointer::PointerSelectionState;
        use crate::workbench_app::input::ime;

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("kode-p7-ime-3c-{}-{nanos}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(dir.join("three.txt"), "1\n2\n3\n");

        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        let _ = wb.open_file("three.txt").unwrap_or_else(|e| panic!("{e}"));
        wb.place_cursor_at_byte(1, false);
        let win_gen = std::num::NonZeroU32::new(1).unwrap_or_else(|| panic!("nonzero"));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::new(1, win_gen));
        let mut ptr = PointerSelectionState::new();
        ptr.secondary_carets = vec![3, 5];
        state.shell.w6.editor_extra_carets = vec![3, 5];
        state.shell.w6.multi_cursor_count = 3;

        // Start and update IME composition must NOT drop extra carets.
        ime::apply_ime_text(&mut state, Some(&mut ptr), "ni");
        ime::apply_ime_text(&mut state, Some(&mut ptr), "ni'hao");
        assert_eq!(ptr.secondary_carets, vec![3, 5]);
        assert_eq!(state.shell.w6.editor_extra_carets, vec![3, 5]);
        assert!(state.ime_composing);

        // Commit through the real TextInput handler syncing BOTH shell & pointer carets.
        assert!(
            crate::workbench_app::input::editor::handle_editor_text_char(
                &mut state,
                "你好",
                ptr.is_ime_composing(),
            )
        );
        ptr.secondary_carets = state.shell.w6.editor_extra_carets.clone();
        ime::clear_ime_state(&mut state, Some(&mut ptr));

        let after = state
            .controller
            .borrow()
            .active_tab()
            .and_then(|t| t.buffer().read_text().ok())
            .unwrap_or_default();
        assert_eq!(after, "1你好\n2你好\n3你好\n");
        assert_eq!(state.controller.borrow().active_view_state().offset, 7);
        assert_eq!(state.shell.w6.editor_extra_carets, vec![15, 23]);
        assert_eq!(ptr.secondary_carets, vec![15, 23]);

        // Single Ctrl+Z reverts all 3 carets atomically.
        assert_eq!(state.controller.borrow_mut().undo_active(), Ok(true));
        let reverted = state
            .controller
            .borrow()
            .active_tab()
            .and_then(|t| t.buffer().read_text().ok())
            .unwrap_or_default();
        assert_eq!(reverted, "1\n2\n3\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn terminal_caret_area_uses_emitted_row_child_2_not_grid_fallback() {
        use kode_terminal::driver::TerminalTransport;
        use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

        assert_eq!(terminal_col_to_byte("PS> 你好x", 0), 0);
        assert_eq!(terminal_col_to_byte("PS> 你好x", 4), 4);
        assert_eq!(terminal_col_to_byte("PS> 你好x", 6), 7);
        assert_eq!(terminal_col_to_byte("PS> 你好x", 8), 10);

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("kode-p7-ime-term-{}-{nanos}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let settings = kode_core::WorkbenchSettings::new().with_font_size_px(16.0);
        let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
        let mut session =
            crate::fixture::create_workbench_runtime(&settings, host, &dir, WindowId::INVALID)
                .unwrap_or_else(|e| panic!("init failed: {e}"));

        let row_idx = {
            let st = session
                .runtime
                .state()
                .unwrap_or_else(|e| panic!("state: {e}"));
            let mut wb = st.0.controller.borrow_mut();
            let _ = wb
                .terminal_slot_mut()
                .open(TerminalTransport::LoopbackForTests)
                .unwrap_or_else(|e| panic!("open term: {e}"));
            wb.terminal_slot_mut().resize_active(40, 6);
            wb.terminal_slot()
                .write_active_bytes(b"PS> hi")
                .unwrap_or_else(|e| panic!("write term: {e}"));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while std::time::Instant::now() < deadline {
                let _ = wb.terminal_slot_mut().poll_deltas();
                let view = wb.terminal_slot().screen_view(6);
                if view.lines.iter().any(|l| l.contains("PS> hi")) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let view = wb.terminal_slot().screen_view(6);
            view.cursor.map(|(r, _)| r).unwrap_or(0)
        };
        let _ = session.dispatch_message(
            crate::workbench_app::messages::WorkbenchMsg::ToggleBottomPanel(
                crate::workbench_app::shell_state::PanelId::Terminal,
            ),
        );
        let _ = session.runtime.rebuild_frame();

        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.bottom)
            .unwrap_or_else(|| panic!("missing committed bottom slots"));
        let expected_key = TERMINAL_GRID_KEY
            .child(TERMINAL_ROW_KEY_BASE.saturating_add(row_idx as u64))
            .child(2);
        let stale_key = TERMINAL_GRID_KEY
            .child(TERMINAL_ROW_KEY_BASE.saturating_add(row_idx as u64))
            .child(1)
            .child(2);
        assert!(
            slots.iter().any(|s| s.key == expected_key),
            "terminal text row must exist at row_node.child(2)"
        );
        assert!(
            slots.iter().all(|s| s.key != stale_key),
            "stale row_node.child(1).child(2) must not exist"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn editor_find_emits_matching_query_and_replace_keys_for_ime_caret_area() {
        use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("kode-p7-ime-find-{}-{nanos}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(dir.join("sample.rs"), "let needle = 1;\n");
        let settings = kode_core::WorkbenchSettings::new().with_font_size_px(16.0);
        let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
        let mut session =
            crate::fixture::create_workbench_runtime(&settings, host, &dir, WindowId::INVALID)
                .unwrap_or_else(|e| panic!("init failed: {e}"));
        {
            let st = session
                .runtime
                .state()
                .unwrap_or_else(|e| panic!("state: {e}"));
            let _ = st.0.controller.borrow_mut().open_file("sample.rs");
        }
        let _ =
            session.dispatch_message(crate::workbench_app::messages::WorkbenchMsg::FindFocusQuery);
        let _ = session.runtime.rebuild_frame();
        let st = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"));
        assert_eq!(st.0.shell.active_input, ActiveInput::EditorFind);
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.editor)
            .unwrap_or_else(|| panic!("missing committed editor slots"));
        assert!(
            slots.iter().any(|s| s.key == FIND_CARD_KEY),
            "missing find card"
        );
        assert!(
            slots.iter().any(|s| s.key == FIND_QUERY_BOX_KEY),
            "missing find query box"
        );
        assert!(
            slots.iter().any(|s| s.key == FIND_QUERY_TEXT_KEY),
            "missing find query text"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
#[path = "e3_ime_tests.rs"]
mod e3_ime_tests;
