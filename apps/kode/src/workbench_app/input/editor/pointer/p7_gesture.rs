// @author kongweiguang
#![deny(unsafe_code)]

//! Phase 7 specialized pointer gestures: `Ctrl+Click` LSP navigation, `Alt` multi-cursor and
//! column selection, and drag-and-drop selected text move/copy with clean cancellation.

use kpui::platform::PlatformCommand;
use kpui::prelude::{CaptureRequest, Point, Px};

use super::{EditorPointerTarget, PointerSelectionState};
use crate::workbench_app::messages::WorkbenchState;

/// Modifier snapshot supplied by the pointer bridge for one primary press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PointerModKeys {
    pub(crate) shift: bool,
    pub(crate) ctrl: bool,
    pub(crate) alt: bool,
}

/// Captures the committed selection before specialized drags so cancellation can restore it.
fn capture_snapshot(state: &WorkbenchState) -> Option<super::session::CommittedSelectionSnapshot> {
    state.controller.try_borrow().ok().map(|controller| {
        let view = controller.active_view_state();
        super::session::CommittedSelectionSnapshot {
            offset: view.offset,
            selection_anchor: view.selection_anchor,
        }
    })
}

/// Emits a text cursor reset when a move/copy drag ends or is cancelled.
fn reset_drag_cursor(state: &mut WorkbenchState) {
    if state.window_id.is_defined() {
        state.pending_commands.push(PlatformCommand::SetCursor {
            window: state.window_id,
            cursor: kpui::prelude::CursorIcon::Text,
        });
    }
}

/// Attempts Phase 7 specialized press modes (`Ctrl+Click`, `Alt+Drag` box select, `MoveText`).
#[allow(
    clippy::too_many_lines,
    reason = "single primary-down precedence ladder keeps Ctrl/Alt/selection ordering visible"
)]
pub(crate) fn try_p7_primary_down(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    now_ms: u64,
    pt: Point<Px>,
    mods: PointerModKeys,
    target: EditorPointerTarget,
) -> Option<CaptureRequest> {
    pointer.inertia.cancel();
    let EditorPointerTarget::CodeLine { line_number, .. } = target else {
        return None;
    };
    let byte_offset = super::hit::resolve_doc_byte(state, target)?;

    // Ctrl+click is reserved for LSP go-to-definition / clickable links; it must never collide
    // with multi-cursor toggling (which belongs to Alt+click).
    if mods.ctrl && !mods.alt && !mods.shift {
        pointer.reset_click_streak();
        if let Ok(mut controller) = state.controller.try_borrow_mut() {
            controller.place_cursor_at_byte(byte_offset, false);
            state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
        }
        if !crate::workbench_app::navigation::links::try_open_ctrl_click_link(
            state,
            line_number,
            byte_offset,
        ) {
            let _ = crate::workbench_app::input::diff_lsp_events::handle_go_to_definition(state);
        }
        return Some(CaptureRequest::Keep);
    }

    if mods.alt && !mods.ctrl && !mods.shift {
        pointer.reset_click_streak();
        super::session::toggle_alt_click_caret(state, pointer, byte_offset);
        pointer.pre_drag_snapshot = capture_snapshot(state);
        if let Ok(controller) = state.controller.try_borrow() {
            let (ls, _) = controller
                .line_byte_range_for_view(line_number)
                .unwrap_or((0, 0));
            let text = controller
                .line_text_for_view(line_number)
                .unwrap_or_default();
            let col = super::mouse_modes::byte_to_grapheme_col(
                &text,
                byte_offset.saturating_sub(ls) as usize,
            );
            pointer.column_selection = Some(super::mouse_modes::ColumnSelectionState::begin(
                pt,
                line_number,
                col,
            ));
            return Some(CaptureRequest::Start);
        }
        return Some(CaptureRequest::Keep);
    }

    if mods.alt && mods.shift {
        let controller = state.controller.try_borrow().ok()?;
        let (ls, _) = controller.line_byte_range_for_view(line_number)?;
        let text = controller
            .line_text_for_view(line_number)
            .unwrap_or_default();
        let col = super::mouse_modes::byte_to_grapheme_col(
            &text,
            byte_offset.saturating_sub(ls) as usize,
        );
        pointer.pre_drag_snapshot = capture_snapshot(state);
        pointer.column_selection = Some(super::mouse_modes::ColumnSelectionState::begin(
            pt,
            line_number,
            col,
        ));
        return Some(CaptureRequest::Start);
    }

    // Pressing inside an existing single primary selection arms MoveText drag-and-drop,
    // unless this press continues a rapid multi-click chain (so triple-click selects the line).
    if !mods.shift
        && pointer.secondary_carets.is_empty()
        && !pointer.is_within_click_chain(now_ms, pt)
    {
        let sel = state
            .controller
            .try_borrow()
            .ok()
            .and_then(|c| c.active_view_state().selection_range());
        if let Some((sel_start, sel_end)) = sel
            && byte_offset >= sel_start
            && byte_offset < sel_end
        {
            // Seed the click streak so a click-only release inside an existing selection
            // promotes rapid follow-up clicks to Double (word) and Triple (full line).
            let _ = pointer.register_click(now_ms, pt);
            pointer.pre_drag_snapshot = capture_snapshot(state);
            pointer.move_text_drag = Some(super::mouse_modes::MoveTextDragState::begin(
                pt,
                byte_offset,
                sel_start,
                sel_end,
            ));
            return Some(CaptureRequest::Start);
        }
    }
    None
}

/// Updates active `Alt+Drag` column selection or `MoveText` drag-and-drop target.
pub(crate) fn try_p7_pointer_move(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    pt: Point<Px>,
    target: EditorPointerTarget,
) -> Option<CaptureRequest> {
    if let Some(mut col_sel) = pointer.column_selection {
        if let EditorPointerTarget::CodeLine { line_number, .. } = target
            && let Some(byte_offset) = super::hit::resolve_doc_byte(state, target)
        {
            let col = state.controller.try_borrow().ok().map(|controller| {
                let (ls, _) = controller
                    .line_byte_range_for_view(line_number)
                    .unwrap_or((0, 0));
                let text = controller
                    .line_text_for_view(line_number)
                    .unwrap_or_default();
                super::mouse_modes::byte_to_grapheme_col(
                    &text,
                    byte_offset.saturating_sub(ls) as usize,
                )
            });
            if let Some(col) = col {
                if col_sel.update(pt, line_number, col) {
                    super::mouse_modes::apply_column_selection_to_state(state, col_sel);
                }
                pointer.column_selection = Some(col_sel);
            }
        }
        return Some(CaptureRequest::Keep);
    }
    if let Some(mut drag) = pointer.move_text_drag {
        let was_moving = drag.moving;
        if let Some(byte_offset) = super::hit::resolve_doc_byte(state, target) {
            let _ = drag.update(pt, byte_offset);
            if !was_moving && drag.moving && state.window_id.is_defined() {
                state.pending_commands.push(PlatformCommand::SetCursor {
                    window: state.window_id,
                    cursor: kpui::prelude::CursorIcon::Grabbing,
                });
            }
        }
        pointer.move_text_drag = Some(drag);
        return Some(CaptureRequest::Keep);
    }
    None
}

/// Finalizes active `Alt+Drag` column selection or commits `MoveText` move / `Ctrl`-copy.
pub(crate) fn try_p7_pointer_up(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    copy_modifier: bool,
) -> Option<CaptureRequest> {
    if pointer.column_selection.take().is_some() {
        pointer.pre_drag_snapshot = None;
        return Some(CaptureRequest::Release);
    }
    if let Some(drag) = pointer.move_text_drag.take() {
        pointer.pre_drag_snapshot = None;
        if drag.moving {
            // An actual drag-move breaks the click streak so post-drag clicks start fresh.
            pointer.reset_click_streak();
        }
        super::mouse_modes::commit_move_text_drag(state, drag, copy_modifier);
        reset_drag_cursor(state);
        return Some(CaptureRequest::Release);
    }
    None
}

/// Cancels any specialized P7 gesture, restoring the pre-drag committed selection.
pub(crate) fn cancel_p7_gesture(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
) -> bool {
    let had_column = pointer.column_selection.take().is_some();
    let had_move = pointer.move_text_drag.take().is_some();
    if !had_column && !had_move {
        return false;
    }
    if had_column {
        if let Some(snapshot) = pointer.pre_drag_snapshot.take() {
            super::session::restore_pre_drag_snapshot(state, snapshot);
        }
        // Clear multi-cursor highlights produced by column selection.
        state.shell.w6.editor_extra_carets.clear();
        state.shell.w6.editor_extra_selections.clear();
        state.shell.w6.multi_cursor_count = 1;
    } else {
        pointer.pre_drag_snapshot = None;
    }
    super::session::clear_secondary_carets(state, pointer);
    state.shell.w6.editor_dragging = false;
    reset_drag_cursor(state);
    true
}
