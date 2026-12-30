// @author kongweiguang
#![deny(unsafe_code)]

//! Committed-bounds hover target resolution for topbar and chrome tooltips.

use kpui::prelude::{EventCtx, LocalNodeKey, NodeKey, Point, Px, Rect};

use crate::workbench_app::emit::overlays::tooltip::TooltipTargetId;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PanelId;

use super::{BOTTOM_HEADER_TOOLS_KEY, DIFF_TOOLBAR_KEY, DOCK_HEADER_KEY, GIT_LOG_ROOT_KEY};

const TAB_ACTIONS_KEY: NodeKey = NodeKey::from_str("kode/editor/tabbar").child(2);

/// Updates hover tooltip state using committed KPUI node bounds; returns `true` if dismissed.
pub(crate) fn update_hover_tooltip(
    state: &mut WorkbenchState,
    ctx: Option<&EventCtx<'_>>,
    pos: Point<Px>,
) -> bool {
    let had_tooltip = state.w10.tooltip.active().is_some();
    if super::super::has_blocking_overlay(state) {
        state.w10.tooltip.dismiss();
        return had_tooltip;
    }
    let Some((target, anchor, dynamic_text)) = ctx.and_then(|c| hit_test_tooltip_target_ctx(state, c, pos))
    else {
        let current = state.w10.tooltip.current_gen();
        state.w10.tooltip.on_hover_leave(current);
        return had_tooltip && state.w10.tooltip.active().is_none();
    };
    if state.w10.tooltip.current_target() == Some(target)
        && state.w10.tooltip.current_dynamic_text() == dynamic_text.as_deref()
    {
        return false;
    }
    let (_gen, delay) = state
        .w10
        .tooltip
        .on_hover_enter_with_text(target, anchor, dynamic_text, std::time::Instant::now());
    schedule_tooltip_wake(state, delay);
    had_tooltip && state.w10.tooltip.active().is_none()
}

/// Wakes the native event loop right after the tooltip dwell deadline expires.
fn schedule_tooltip_wake(state: &WorkbenchState, delay: std::time::Duration) {
    let wake = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|controller| controller.wake_handle());
    let Some(wake) = wake else {
        return;
    };
    let sleep_for = delay + std::time::Duration::from_millis(12);
    let _ = std::thread::Builder::new()
        .name("kode-tooltip-dwell".to_owned())
        .spawn(move || {
            std::thread::sleep(sleep_for);
            wake.notify();
        });
}

/// Resolves hovered tooltip target directly from committed KPUI control bounds.
fn hit_test_tooltip_target_ctx(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> Option<(TooltipTargetId, Rect<Px>, Option<String>)> {
    const TOPBAR_TARGETS: [(NodeKey, TooltipTargetId); 8] = [
        (
            NodeKey::from_str("kode/topbar/menu"),
            TooltipTargetId::TopbarMenu,
        ),
        (
            NodeKey::from_str("kode/topbar/project"),
            TooltipTargetId::TopbarProject,
        ),
        (
            NodeKey::from_str("kode/topbar/branch"),
            TooltipTargetId::TopbarBranch,
        ),
        (
            NodeKey::from_str("kode/topbar/search"),
            TooltipTargetId::TopbarSearch,
        ),
        (
            NodeKey::from_str("kode/topbar/settings"),
            TooltipTargetId::TopbarSettings,
        ),
        (
            NodeKey::from_str("kode/topbar/window").child(0),
            TooltipTargetId::WindowMinimize,
        ),
        (
            NodeKey::from_str("kode/topbar/window").child(1),
            TooltipTargetId::WindowMaximize,
        ),
        (
            NodeKey::from_str("kode/topbar/window").child(2),
            TooltipTargetId::WindowClose,
        ),
    ];
    if let Some((target, rect)) = find_hit_in_table(ctx, pos, &TOPBAR_TARGETS) {
        return Some((target, rect, None));
    }
    let tab_targets = [
        (TAB_ACTIONS_KEY.child(4), TooltipTargetId::EditorNewTab),
        (TAB_ACTIONS_KEY.child(5), TooltipTargetId::EditorSplit),
    ];
    if let Some((target, rect)) = find_hit_in_table(ctx, pos, &tab_targets) {
        return Some((target, rect, None));
    }
    if state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.is_diff_toolbar_active())
    {
        if let Some((target, rect)) = hit_test_diff_toolbar_ctx(ctx, pos) {
            return Some((target, rect, None));
        }
        if let Some(hit) =
            crate::workbench_app::emit::diff::hit_test_diff_hunk_tooltip(state, ctx, pos)
        {
            return Some(hit);
        }
    }
    if let Some(hit) =
        crate::workbench_app::emit::editor::blame_gutter::hit_test_blame_tooltip(state, ctx, pos)
    {
        return Some(hit);
    }
    hit_test_panel_tooltips_ctx(state, ctx, pos)
}

fn hit_test_diff_toolbar_ctx(
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> Option<(TooltipTargetId, Rect<Px>)> {
    let nav = DIFF_TOOLBAR_KEY.child(1);
    let lay = DIFF_TOOLBAR_KEY.child(9);
    let diff_targets = [
        (nav.child(1), TooltipTargetId::DiffPrevHunk),
        (nav.child(2), TooltipTargetId::DiffNextHunk),
        (nav.child(3), TooltipTargetId::DiffPrevFile),
        (nav.child(4), TooltipTargetId::DiffNextFile),
        (lay.child(1), TooltipTargetId::DiffLayoutSideBySide),
        (lay.child(2), TooltipTargetId::DiffLayoutTopBottom),
        (lay.child(3), TooltipTargetId::DiffLayoutUnified),
        (lay.child(4), TooltipTargetId::DiffIgnoreWhitespace),
        (lay.child(6), TooltipTargetId::DiffJumpToSource),
        (lay.child(7), TooltipTargetId::DiffClose),
    ];
    find_hit_in_table(ctx, pos, &diff_targets)
}

fn hit_test_panel_tooltips_ctx(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> Option<(TooltipTargetId, Rect<Px>, Option<String>)> {
    for panel in PanelId::ALL {
        if !state.shell.placement(panel).hidden {
            let key = NodeKey::from_str("kode/panel").child(panel.raw());
            if let Some(rect) = hit_rect(ctx, key, pos) {
                return Some((TooltipTargetId::StripePanel(panel), rect, None));
            }
        }
    }
    if state.shell.left.open && state.shell.left.active == PanelId::Project {
        let tools = DOCK_HEADER_KEY.child(2);
        let explorer_targets = [
            (tools.child(10), TooltipTargetId::ExplorerNewFile),
            (tools.child(11), TooltipTargetId::ExplorerNewFolder),
            (tools.child(12), TooltipTargetId::ExplorerRefresh),
            (tools.child(13), TooltipTargetId::ExplorerCollapseAll),
            (tools.child(14), TooltipTargetId::ExplorerLocateActive),
            (tools.child(30), TooltipTargetId::ExplorerMore),
        ];
        if let Some((target, rect)) = find_hit_in_table(ctx, pos, &explorer_targets) {
            return Some((target, rect, None));
        }
        if let Some((target, rect, text)) =
            crate::workbench_app::input::explorer_view::hit_test_explorer_row_tooltip(
                state, ctx, pos,
            )
        {
            return Some((target, rect, Some(text)));
        }
    }
    if state.shell.bottom.open && state.shell.bottom.active == PanelId::Terminal {
        let terminal_targets = [
            (
                BOTTOM_HEADER_TOOLS_KEY.child(7),
                TooltipTargetId::TerminalNew,
            ),
            (
                BOTTOM_HEADER_TOOLS_KEY.child(8),
                TooltipTargetId::TerminalClose,
            ),
            (BOTTOM_HEADER_TOOLS_KEY.child(9), TooltipTargetId::DockMore),
        ];
        if let Some((target, rect)) = find_hit_in_table(ctx, pos, &terminal_targets) {
            return Some((target, rect, None));
        }
    }
    if state.shell.bottom.open
        && state.shell.bottom.active == PanelId::Git
        && !state.shell.git_console
    {
        let rail = GIT_LOG_ROOT_KEY.child(1);
        let rail_targets = [
            (rail.child(1), TooltipTargetId::GitLogToggleTreeCollapse),
            (rail.child(2), TooltipTargetId::GitLogBranchPopup),
            (rail.child(3), TooltipTargetId::GitLogFetch),
            (rail.child(4), TooltipTargetId::GitLogClearFilters),
            (rail.child(5), TooltipTargetId::GitLogLocateHead),
            (rail.child(6), TooltipTargetId::GitLogToggleOptions),
            (rail.child(7), TooltipTargetId::GitLogExpandAll),
            (rail.child(8), TooltipTargetId::GitLogCollapseAll),
        ];
        if let Some((target, rect)) = find_hit_in_table(ctx, pos, &rail_targets) {
            return Some((target, rect, None));
        }
    }
    hit_test_plugin_status_tooltip(state, ctx, pos)
}

fn hit_test_plugin_status_tooltip(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> Option<(TooltipTargetId, Rect<Px>, Option<String>)> {
    let controller = state.controller.try_borrow().ok()?;
    for (idx, item) in controller
        .plugin_snapshot()
        .contributions
        .status_bar_items
        .iter()
        .enumerate()
    {
        if item.tooltip.is_empty() {
            continue;
        }
        let key = crate::workbench_app::emit::statusbar::plugin_item_key(idx);
        if let Some(rect) = hit_rect(ctx, key, pos) {
            return Some((
                TooltipTargetId::PluginStatusItem(idx),
                rect,
                Some(item.tooltip.clone()),
            ));
        }
    }
    None
}

fn find_hit_in_table(
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
    table: &[(NodeKey, TooltipTargetId)],
) -> Option<(TooltipTargetId, Rect<Px>)> {
    for &(key, target) in table {
        if let Some(rect) = hit_rect(ctx, key, pos) {
            return Some((target, rect));
        }
    }
    None
}

fn hit_rect(ctx: &EventCtx<'_>, key: NodeKey, pos: Point<Px>) -> Option<Rect<Px>> {
    let rect = ctx.node_bounds(LocalNodeKey::semantic(key))?;
    (pos.x.0 >= rect.origin.x.0
        && pos.x.0 < rect.origin.x.0 + rect.size.width.0
        && pos.y.0 >= rect.origin.y.0
        && pos.y.0 < rect.origin.y.0 + rect.size.height.0)
        .then_some(rect)
}
