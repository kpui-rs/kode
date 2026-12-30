// @author kongweiguang
#![deny(unsafe_code)]

//! Pointer hit routing for the inline Find & Replace inputs.

use crate::workbench_app::emit::editor::find_card::FIND_CARD_KEY;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;
use kpui::prelude::{EventCtx, LocalNodeKey, Point, Px};
fn contains_point(bounds: kpui::prelude::Rect<Px>, point: Point<Px>) -> bool {
    point.x.0 >= bounds.origin.x.0
        && point.x.0 < bounds.origin.x.0 + bounds.size.width.0
        && point.y.0 >= bounds.origin.y.0
        && point.y.0 < bounds.origin.y.0 + bounds.size.height.0
}

/// Focuses the inline Find/Replace input clicked in the find card before editor click routing.
pub(crate) fn focus_find_bar_from_pointer(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    point: Point<Px>,
) -> bool {
    let find = &state.shell.w6.find_replace;
    if !find.open {
        return false;
    }
    let replace_open = find.replace_open;
    let replace_text = FIND_CARD_KEY.child(31).child(1);
    if replace_open
        && ctx
            .node_bounds(LocalNodeKey::semantic(replace_text))
            .is_some_and(|bounds| contains_point(bounds, point))
    {
        focus_inline_replace(state, true);
        return true;
    }
    let query_box = FIND_CARD_KEY.child(1);
    let query_text = query_box.child(1);
    if [query_text, query_box].into_iter().any(|key| {
        ctx.node_bounds(LocalNodeKey::semantic(key))
            .is_some_and(|bounds| contains_point(bounds, point))
    }) {
        focus_inline_replace(state, false);
        return true;
    }
    false
}

/// Moves inline find focus to query or replacement, keeping find results valid for Replace.
pub(crate) fn focus_inline_replace(state: &mut WorkbenchState, replace: bool) {
    let mut find = std::mem::take(&mut state.shell.w6.find_replace);
    if replace && !find.replace_open {
        find.open_replace();
    }
    find.focus_replace = replace;
    if replace && !find.query.is_empty() && find.match_revision.is_none() {
        let _ = super::super::editor::run_find_with_state(
            state,
            &mut find,
            kode_buffer::SearchDirection::Forward,
        );
    }
    find.sync_to_w6(state);
    state.shell.w6.find_replace = find;
    state.shell.active_input = ActiveInput::EditorFind;
}
