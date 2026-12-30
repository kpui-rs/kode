// @author kongweiguang

//! Tab-close helpers honoring visual left-grouped pinned tab ordering.

use crate::workbench_app::controller::split_groups::EditorGroupId;
use crate::workbench_app::messages::WorkbenchState;
use kode_core::services::ViewId;

/// Collects unpinned tabs strictly to the right (or left) of `target` in visual left-grouped order.
pub(super) fn relative_unpinned_tabs(
    state: &WorkbenchState,
    group: EditorGroupId,
    target: ViewId,
    right: bool,
) -> Vec<ViewId> {
    let raw_ids: Vec<u64> = state
        .controller
        .try_borrow()
        .ok()
        .map(|c| {
            c.split_layout()
                .all_tabs(group)
                .into_iter()
                .map(ViewId::raw)
                .collect()
        })
        .unwrap_or_default();
    let ordered = state.shell.w6.tabs_ui.visual_tab_order(&raw_ids);
    let Some(idx) = ordered.iter().position(|&id| id == target.raw()) else {
        return Vec::new();
    };
    let slice = if right {
        &ordered[idx + 1..]
    } else {
        &ordered[..idx]
    };
    slice
        .iter()
        .copied()
        .filter(|&id| !state.shell.w6.tabs_ui.is_pinned(id))
        .map(ViewId::new)
        .collect()
}

/// Closes `views` and focuses `target` only if the previously active tab actually closed.
pub(super) fn close_relative_tabs(
    state: &mut WorkbenchState,
    group: EditorGroupId,
    target: ViewId,
    views: &[ViewId],
) {
    let prev = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_view_id());
    crate::workbench_app::tabs_state::reopen::close_views_and_record(state, group, views);
    let lost_active = prev.is_some_and(|p| {
        state
            .controller
            .try_borrow()
            .is_ok_and(|c| !c.registry_view_ids().contains(&p))
    });
    if lost_active {
        let _ = crate::workbench_app::messages::reduce::with_controller(state, |c| {
            c.activate_view(target)
        });
    }
}
