// @author kongweiguang
#![deny(unsafe_code)]

//! Reconciles Explorer identity anchors at input and asynchronous update boundaries.

use crate::explorer::scroll_anchor::ExplorerScrollAnchor;
use crate::theme::metrics::TREE_ROW;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::DrawerMode;

/// Routes Explorer keys through the full projection while the tree owns keyboard focus.
pub(crate) fn handle_key(state: &mut WorkbenchState, vk: u32, modifiers: u16) -> Option<bool> {
    use crate::explorer::{ExplorerKey, ExplorerKeyOutcome};
    use crate::workbench_app::shell_state::PanelId;
    if !state.shell.w6.explorer_tree_focused
        || !state.shell.is_active(PanelId::Project)
        || state.shell.w6.explorer_filter_focused
        || modifiers != 0
    {
        return None;
    }
    let key = match vk {
        0x26 => ExplorerKey::Up,
        0x28 => ExplorerKey::Down,
        0x25 => ExplorerKey::Left,
        0x27 => ExplorerKey::Right,
        0x0D => ExplorerKey::Enter,
        0x20 => ExplorerKey::Space,
        _ => return None,
    };
    state.shell.w6.explorer_click.reset();
    let _ = reconcile(state);
    let filter = state.shell.w6.active_explorer_filter().to_owned();
    let outcome = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut controller| controller.navigate_explorer(&filter, key));
    match outcome {
        Ok(ExplorerKeyOutcome::SelectionChanged(_)) => {
            state.shell.w6.pending_explorer_reveal = true;
            let _ = super::reconcile_explorer_reveal(state);
        }
        Ok(ExplorerKeyOutcome::OpenFile(path)) => {
            let result = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_string())
                .and_then(|mut controller| controller.open_file_routed(&path));
            match result {
                Ok(preview) => {
                    state.shell.preview_active = preview.is_some();
                    state.shell.w6.explorer_tree_focused = false;
                }
                Err(error) => state.shell.notice = Some(error),
            }
        }
        Err(error) => state.shell.notice = Some(error),
        _ => {}
    }
    if vk == 0x20 {
        state.shell.suppress_ctrl_char = Some(' ');
    }
    let _ = reconcile(state);
    Some(true)
}

/// Keeps the shell offset and the row identity synchronized after a projection change.
pub(crate) fn reconcile(state: &mut WorkbenchState) -> bool {
    let Ok(controller) = state.controller.try_borrow() else {
        return false;
    };
    let diff = controller.is_diff_toolbar_active();
    let drawer = state
        .shell
        .drawer_mode_with_diff(state.shell.viewport_height, diff);
    if drawer == DrawerMode::FullBody {
        return false;
    }
    let visible = crate::explorer::viewport::visible_rows(
        controller.pane_heights(),
        state.shell.viewport_height,
        drawer,
        diff,
        state.shell.w6.explorer_filter_open,
    )
    .max(1);
    let scroll = state.shell.w6.scroll.explorer;
    let anchor = &state.shell.w6.explorer_scroll_anchor;
    let (next, anchor) =
        controller.with_explorer_projected_rows(state.shell.w6.active_explorer_filter(), |rows| {
            if rows.is_empty() {
                return (0, ExplorerScrollAnchor::default());
            }
            let (next, intra) = if anchor.anchor_key.is_none() || scroll != anchor.fallback_ordinal
            {
                (scroll.min(rows.len().saturating_sub(visible)), 0.0)
            } else {
                controller.resolve_explorer_anchor(anchor, rows, visible)
            };
            let mut captured = ExplorerScrollAnchor::capture(
                rows,
                next,
                intra,
                TREE_ROW,
                controller.explorer_projection_generation(),
            );
            if anchor.anchor_key == captured.anchor_key
                && anchor.anchor_path == captured.anchor_path
            {
                captured.projection_gen = anchor.projection_gen;
            }
            (next, captured)
        });
    state.shell.w6.scroll.explorer = next;
    state.shell.w6.explorer_scroll_anchor = anchor;
    next != scroll
}

#[cfg(test)]
mod tests;
