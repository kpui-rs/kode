// @author kongweiguang

//! Editor caret navigation helpers routed from keyboard dispatch.

use super::{diff_toolbar_active, editor_owns_input};
use crate::workbench_app::messages::WorkbenchState;

/// Moves the active document cursor and keeps the viewport scrolled around it.
pub(super) fn move_cursor(state: &mut WorkbenchState, delta_line: i64, delta_col: i64) -> bool {
    let diff = diff_toolbar_active(state);
    state.shell.reconcile_active_input_with_diff(diff);
    if !editor_owns_input(state) {
        return false;
    }
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    controller.move_cursor(delta_line, delta_col);
    state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
    true
}

/// Moves the active document cursor to the start (`Home`) or end (`End`) of its line.
pub(super) fn move_cursor_edge(state: &mut WorkbenchState, to_end: bool) -> bool {
    state
        .shell
        .reconcile_active_input_with_diff(diff_toolbar_active(state));
    if !editor_owns_input(state) {
        return false;
    }
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return false;
    };
    c.set_cursor_column_edge(to_end);
    state.shell.editor_scroll_line = c.active_view_state().scroll_line;
    true
}
