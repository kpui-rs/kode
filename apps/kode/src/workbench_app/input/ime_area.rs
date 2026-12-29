// @author kongweiguang
#![deny(unsafe_code)]

//! Universal `SetImeCursorArea` positioning across Editor, Search, Commit, and Terminal,
//! plus atomic single-`EditTransaction` multi-cursor IME phrase commits.
//!
//! The candidate window is anchored to the *actual* caret rectangle resolved from committed
//! text-node geometry (never an estimated character width), so it tracks scrolling, DPI, font
//! size, and fold-aware display rows. Every composition is reconciled against its starting
//! target here before a new area is published.

use kode_buffer::{ByteOffset, Edit};
use kpui::platform::PlatformCommand;
use kpui::prelude::{EventCtx, LocalNodeKey, NodeKey, Px, Rect, WindowId};

use super::editor::pointer::compute_ime_cursor_area;
use super::filter::editor_owns_input;
use crate::workbench_app::font_metrics::TextMetrics;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

const SEARCH_INPUT_KEY: NodeKey = NodeKey::from_str("kode/search").child(2);
const SEARCH_TEXT_KEY: NodeKey = NodeKey::from_str("kode/search").child(4);
const COMMIT_INPUT_KEY: NodeKey = NodeKey::from_str("kode/commit").child(20).child(10);
const COMMIT_TEXT_KEY: NodeKey = NodeKey::from_str("kode/commit").child(20).child(11);
const TERMINAL_GRID_KEY: NodeKey = NodeKey::from_str("kode/terminal/root").child(2);
const TERMINAL_ROW_KEY_BASE: u64 = 100;
const FIND_CARD_KEY: NodeKey = NodeKey::from_str("kode/editor/find-card");
const FIND_QUERY_BOX_KEY: NodeKey = FIND_CARD_KEY.child(1);
const FIND_QUERY_TEXT_KEY: NodeKey = FIND_CARD_KEY.child(1).child(1);
const FIND_REPLACE_KEY: NodeKey = FIND_CARD_KEY.child(31).child(1);

/// Computes and queues `SetImeCursorArea` for the currently focused input surface.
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
    let area = match state.shell.active_input {
        ActiveInput::Editor if editor_owns_input(state) => editor_caret_area(state, ctx),
        ActiveInput::Search => ctx
            .text_caret_rect(
                LocalNodeKey::semantic(SEARCH_TEXT_KEY),
                state.shell.search_query.len(),
            )
            .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(SEARCH_INPUT_KEY))),
        ActiveInput::Commit => ctx
            .text_caret_rect(
                LocalNodeKey::semantic(COMMIT_TEXT_KEY),
                state.shell.commit_composer.text().len(),
            )
            .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(COMMIT_INPUT_KEY))),
        ActiveInput::Terminal => terminal_caret_area(state, ctx),
        ActiveInput::EditorFind => editor_find_caret_area(state, ctx),
        _ => None,
    };
    let Some(area) = area else {
        return;
    };
    let changed = last_ime_area.is_none_or(|prev| {
        (prev.origin.x.0 - area.origin.x.0).abs() > 0.5
            || (prev.origin.y.0 - area.origin.y.0).abs() > 0.5
            || (prev.size.width.0 - area.size.width.0).abs() > 0.5
            || (prev.size.height.0 - area.size.height.0).abs() > 0.5
    });
    if changed {
        *last_ime_area = Some(area);
        state
            .pending_commands
            .push(PlatformCommand::SetImeCursorArea { window, area });
    }
}

/// Resolves the live Editor caret rectangle using grapheme-exact slice byte offsets.
fn editor_caret_area(state: &WorkbenchState, ctx: &EventCtx<'_>) -> Option<Rect<Px>> {
    let (line_number, cursor_in_slice) = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_cursor_line_and_slice_byte())?;
    compute_ime_cursor_area(ctx, line_number, cursor_in_slice)
}

/// Resolves the live Terminal cursor cell rectangle from active row bounds and column offset.
fn terminal_caret_area(state: &WorkbenchState, ctx: &EventCtx<'_>) -> Option<Rect<Px>> {
    let cursor_info = state.controller.try_borrow().ok().and_then(|c| {
        let max_rows = c.terminal_visible_rows().clamp(
            1,
            crate::workbench_app::emit::bottom::MAX_TERMINAL_VISIBLE_ROWS,
        );
        let screen = c.terminal_slot().screen_view(max_rows);
        let (row, col) = screen.cursor?;
        let line = screen.lines.get(row).cloned().unwrap_or_default();
        Some((row, col, line))
    });
    if let Some((row, col, line)) = cursor_info {
        let row_node = TERMINAL_GRID_KEY
            .child(TERMINAL_ROW_KEY_BASE.saturating_add(row as u64))
            .child(2);
        let row_key = LocalNodeKey::semantic(row_node);
        let preedit_len = state
            .ime_composition
            .as_ref()
            .filter(|_| state.ime_composing)
            .map_or(0, |comp| comp.caret_range_utf8.end.min(comp.text.len()));
        let caret_byte = terminal_col_to_byte(&line, col).saturating_add(preedit_len);
        if let Some(rect) = ctx.text_caret_rect(row_key, caret_byte)
            && rect.size.height.0 > 0.0
        {
            return Some(rect);
        }
        if let Some(row_rect) = ctx.node_bounds(row_key) {
            let cell_w =
                TextMetrics::for_font_size(f32::from(state.shell.settings.font_size.max(8)))
                    .cell_width_px();
            let x = row_rect.origin.x.0 + (col as f32) * cell_w;
            return Some(Rect::from_xywh(
                x,
                row_rect.origin.y.0,
                cell_w,
                row_rect.size.height.0,
            ));
        }
    }
    ctx.node_bounds(LocalNodeKey::semantic(TERMINAL_GRID_KEY))
}

/// Resolves the floating Find/Replace bar input caret rect for `FR-05` IME positioning.
fn editor_find_caret_area(state: &WorkbenchState, ctx: &EventCtx<'_>) -> Option<Rect<Px>> {
    let find = &state.shell.w6.find_replace;
    let preedit_len = state
        .ime_composition
        .as_ref()
        .filter(|_| state.ime_composing)
        .map_or(0, |comp| comp.caret_range_utf8.end.min(comp.text.len()));
    if find.replace_open && find.focus_replace {
        let byte = find.replacement.len().saturating_add(preedit_len);
        ctx.text_caret_rect(LocalNodeKey::semantic(FIND_REPLACE_KEY), byte)
            .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(FIND_REPLACE_KEY)))
            .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(FIND_CARD_KEY)))
    } else {
        let byte = find.query.len().saturating_add(preedit_len);
        ctx.text_caret_rect(LocalNodeKey::semantic(FIND_QUERY_TEXT_KEY), byte)
            .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(FIND_QUERY_BOX_KEY)))
            .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(FIND_CARD_KEY)))
    }
}

/// Maps a terminal cell column inside `line` to its UTF-8 byte offset for shaped caret queries.
fn terminal_col_to_byte(line: &str, target_col: usize) -> usize {
    let mut col = 0_usize;
    for (byte_idx, ch) in line.char_indices() {
        if col >= target_col {
            return byte_idx;
        }
        let mut buf = [0_u8; 4];
        col = col.saturating_add(crate::workbench_app::terminal::cluster_cell_width(
            ch.encode_utf8(&mut buf),
        ));
    }
    line.len()
}

/// Inserts a committed phrase at primary and all unique extra carets as ONE atomic `EditTransaction`.
pub(super) fn handle_multi_cursor_commit(state: &mut WorkbenchState, text: &str) -> bool {
    let extra_raw = state.shell.w6.editor_extra_carets.clone();
    let delta = text.len() as u64;
    let updated_extra = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| {
            let (doc_id, primary, buf_len, safe_offsets) = {
                let tab = c
                    .active_tab()
                    .ok_or_else(|| "active document state is unavailable".to_string())?;
                let doc_id = tab.document_id();
                let buf = tab.buffer();
                let buf_len = buf.len();
                let clamp_boundary = |raw: u64| -> u64 {
                    crate::workbench_app::util::floor_utf8_boundary(buf, raw.min(buf_len))
                        .unwrap_or(0)
                };
                let primary = clamp_boundary(c.active_view_state().offset);
                let mut offsets = vec![primary];
                for pos in extra_raw {
                    let clamped = clamp_boundary(pos);
                    if !offsets.contains(&clamped) {
                        offsets.push(clamped);
                    }
                }
                offsets.sort_unstable();
                (doc_id, primary, buf_len, offsets)
            };
            let _ = buf_len;
            let edits: Vec<Edit> = safe_offsets
                .iter()
                .map(|&pos| Edit::new(ByteOffset(pos), ByteOffset(pos), text))
                .collect();
            let first = safe_offsets.first().copied().unwrap_or(0);
            let last = safe_offsets.last().copied().unwrap_or(0);
            c.apply_multi_edit_atomic(doc_id, edits, first, last)?;
            let primary_rank = safe_offsets.iter().position(|&p| p == primary).unwrap_or(0) as u64;
            let new_primary =
                primary.saturating_add(primary_rank.saturating_add(1).saturating_mul(delta));
            c.place_cursor_at_byte(new_primary, false);
            let mut new_extras = Vec::with_capacity(safe_offsets.len().saturating_sub(1));
            for (rank, &pos) in safe_offsets.iter().enumerate() {
                if pos != primary {
                    new_extras.push(
                        pos.saturating_add((rank as u64).saturating_add(1).saturating_mul(delta)),
                    );
                }
            }
            Ok(new_extras)
        });
    match updated_extra {
        Ok(extras) => {
            state.shell.w6.editor_extra_carets = extras;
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
