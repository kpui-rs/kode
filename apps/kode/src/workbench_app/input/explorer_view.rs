// @author kongweiguang
#![deny(unsafe_code)]

//! Reconciles Explorer identity anchors at input and asynchronous update boundaries.

use crate::explorer::scroll_anchor::ExplorerScrollAnchor;
use crate::theme::metrics::TREE_ROW;
use crate::workbench_app::messages::WorkbenchState;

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
        0x71 => ExplorerKey::F2,
        0x2E => ExplorerKey::Delete,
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
        Ok(ExplorerKeyOutcome::ToggleExpand(_)) => {}
        Ok(ExplorerKeyOutcome::OpenFile(path)) => {
            let result = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_string())
                .and_then(|mut controller| controller.open_file_routed(&path));
            match result {
                Ok(preview) => {
                    // Winc keeps the tree as the keyboard owner after opening so F2 keeps working.
                    state.shell.preview_active = preview.is_some();
                    state.shell.w6.explorer_tree_focused = true;
                }
                Err(error) => state.shell.notice = Some(error),
            }
        }
        Ok(ExplorerKeyOutcome::StartRename(path)) => {
            if let Err(error) = begin_explorer_rename(state, &path) {
                state.shell.notice = Some(error);
            }
        }
        Ok(ExplorerKeyOutcome::RequestTrash(path)) => {
            if let Err(error) = begin_explorer_trash(state, &path) {
                state.shell.notice = Some(error);
            }
        }
        Ok(ExplorerKeyOutcome::Noop) => {}
        Err(error) => state.shell.notice = Some(error),
    }
    if vk == 0x20 {
        state.shell.suppress_ctrl_char = Some(' ');
    }
    let _ = reconcile(state);
    Some(true)
}

/// Starts the inline `F2` rename for `path`, fencing it to the current workspace generation.
fn begin_explorer_rename(state: &mut WorkbenchState, path: &str) -> Result<(), String> {
    let base_name = path.rsplit('/').next().unwrap_or(path).to_owned();
    {
        let mut controller = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_string())?;
        let expected_gen = controller.workspace_gen();
        controller
            .explorer_ops_mut()
            .state_mut()
            .begin_rename(path, expected_gen)
            .map_err(|error| error.to_string())?;
    }
    state.shell.w6.explorer_rename_prompt = Some((path.to_owned(), base_name));
    Ok(())
}

/// Opens the trash confirmation for `path`, resolving whether it is a directory up front.
fn begin_explorer_trash(state: &mut WorkbenchState, path: &str) -> Result<(), String> {
    let is_dir = {
        let mut controller = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_string())?;
        let expected_gen = controller.workspace_gen();
        let root = controller.workspace_root_str();
        let is_dir = std::path::Path::new(&root).join(path).is_dir();
        controller
            .explorer_ops_mut()
            .state_mut()
            .request_trash(path, is_dir, expected_gen)
            .map_err(|error| error.to_string())?;
        is_dir
    };
    state.shell.w6.explorer_trash_confirm = Some((path.to_owned(), is_dir));
    Ok(())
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

/// Hit-tests visible compacted or truncated Explorer rows for full-path hover tooltips.
pub(crate) fn hit_test_explorer_row_tooltip(
    state: &WorkbenchState,
    ctx: &kpui::prelude::EventCtx<'_>,
    pos: kpui::prelude::Point<kpui::prelude::Px>,
) -> Option<(
    crate::workbench_app::emit::overlays::tooltip::TooltipTargetId,
    kpui::prelude::Rect<kpui::prelude::Px>,
)> {
    use crate::workbench_app::emit::overlays::tooltip::TooltipTargetId;
    use crate::workbench_app::emit::project::explorer::explorer_row_tooltip_for_width;
    use crate::workbench_app::shell_state::{PanelId, SideDockVisibility};
    if !state.shell.left.open || state.shell.left.active != PanelId::Project {
        return None;
    }
    let controller = state.controller.try_borrow().ok()?;
    let diff = controller.is_diff_toolbar_active();
    let drawer = state
        .shell
        .drawer_mode_with_diff(state.shell.viewport_height, diff);
    let visible = crate::explorer::viewport::visible_rows(
        controller.pane_heights(),
        state.shell.viewport_height,
        drawer,
        diff,
        state.shell.w6.explorer_filter_open,
    );
    let vis = SideDockVisibility {
        left: state.shell.left.open,
        right: state.shell.right.open,
    };
    let dock_width_px = state
        .w10
        .layout_prefs
        .effective_left_width(state.shell.viewport_width, vis);
    let offset = state.shell.w6.scroll.explorer;
    controller.with_explorer_projected_rows(state.shell.w6.active_explorer_filter(), |rows| {
        let end = offset.saturating_add(visible).min(rows.len());
        let slice = rows.get(offset..end)?;
        for row in slice {
            let Some(rect) = ctx.node_bounds(kpui::prelude::LocalNodeKey::row(row.key)) else {
                continue;
            };
            let inside = pos.x.0 >= rect.origin.x.0
                && pos.x.0 < rect.origin.x.0 + rect.size.width.0
                && pos.y.0 >= rect.origin.y.0
                && pos.y.0 < rect.origin.y.0 + rect.size.height.0;
            if inside {
                return explorer_row_tooltip_for_width(dock_width_px, row)
                    .map(|_| (TooltipTargetId::ExplorerRow(row.key.get().get()), rect));
            }
        }
        None
    })
}

#[cfg(test)]
mod tests;
