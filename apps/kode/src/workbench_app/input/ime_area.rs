// @author kongweiguang
#![deny(unsafe_code)]

//! Universal `SetImeCursorArea` positioning across Editor, Search, Commit, and Terminal.

use kpui::platform::PlatformCommand;
use kpui::prelude::{EventCtx, LocalNodeKey, NodeKey, Px, Rect, WindowId};

use super::editor::pointer::compute_ime_cursor_area;
use super::filter::editor_owns_input;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

const SEARCH_INPUT_KEY: NodeKey = NodeKey::from_str("kode/search").child(2);
const SEARCH_TEXT_KEY: NodeKey = NodeKey::from_str("kode/search").child(4);
const COMMIT_INPUT_KEY: NodeKey = NodeKey::from_str("kode/commit").child(20).child(10);
const TERMINAL_GRID_KEY: NodeKey = NodeKey::from_str("kode/terminal/root").child(2);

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
    let area = match state.shell.active_input {
        ActiveInput::Editor if editor_owns_input(state) => editor_caret_area(state, ctx),
        ActiveInput::Search => ctx
            .text_caret_rect(
                LocalNodeKey::semantic(SEARCH_TEXT_KEY),
                state.shell.search_query.len(),
            )
            .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(SEARCH_INPUT_KEY))),
        ActiveInput::Commit => ctx.node_bounds(LocalNodeKey::semantic(COMMIT_INPUT_KEY)),
        ActiveInput::Terminal => ctx.node_bounds(LocalNodeKey::semantic(TERMINAL_GRID_KEY)),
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

/// Inserts a committed phrase at primary and all unique extra carets in descending byte order.
pub(super) fn handle_multi_cursor_commit(state: &mut WorkbenchState, text: &str) -> bool {
    let extra_raw = state.shell.w6.editor_extra_carets.clone();
    let delta = text.len() as u64;
    let updated_extra = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| {
            let primary = c.active_view_state().offset;
            let mut offsets = vec![primary];
            for pos in extra_raw {
                if !offsets.contains(&pos) {
                    offsets.push(pos);
                }
            }
            offsets.sort_unstable();
            // Insert descending so earlier edits never shift later target offsets.
            for &pos in offsets.iter().rev() {
                c.edit_active(
                    kode_buffer::ByteOffset(pos),
                    kode_buffer::ByteOffset(pos),
                    text,
                )?;
            }
            let primary_rank = offsets.iter().position(|&p| p == primary).unwrap_or(0) as u64;
            let new_primary =
                primary.saturating_add(primary_rank.saturating_add(1).saturating_mul(delta));
            c.place_cursor_at_byte(new_primary, false);
            let mut new_extras = Vec::with_capacity(offsets.len().saturating_sub(1));
            for (rank, &pos) in offsets.iter().enumerate() {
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
    fn multi_cursor_ime_commit_inserts_phrase_at_all_carets() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "kode-p7-ime-mc-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("mc.txt");
        let _ = fs::write(&file, "a\nb\nc\n");

        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        let _ = wb.open_file("mc.txt").unwrap_or_else(|e| panic!("{e}"));
        wb.place_cursor_at_byte(1, false);
        let win_gen = std::num::NonZeroU32::new(1).unwrap_or_else(|| panic!("nonzero"));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::new(1, win_gen));
        state.shell.w6.editor_extra_carets = vec![3, 5];

        assert!(handle_multi_cursor_commit(&mut state, "你好"));
        let text = state
            .controller
            .borrow()
            .active_tab()
            .and_then(|t| t.buffer().read_text().ok())
            .unwrap_or_default();
        assert_eq!(text, "a你好\nb你好\nc你好\n");
        let _ = fs::remove_dir_all(&dir);
    }
}
