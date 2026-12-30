// @author kongweiguang
#![deny(unsafe_code)]

//! Pointer-hover tracking and committed-bounds per-pane mouse-wheel scroll routing.

use kpui::platform::PlatformEvent;
use kpui::prelude::{EventCtx, LocalNodeKey, NodeKey, Point, Px, Rect};

use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{
    ActiveCenterSurface, CenterSurfaceInputs, PaneScrollOffsets, PanelId, ScrollRegion, ShellState,
};

const DOCK_LEFT_KEY: NodeKey = NodeKey::from_str("kode/dock/left");
const DOCK_RIGHT_KEY: NodeKey = NodeKey::from_str("kode/dock/right");
const BOTTOM_KEY: NodeKey = NodeKey::from_str("kode/bottom");
const TERMINAL_ROOT_KEY: NodeKey = NodeKey::from_str("kode/terminal/root");
const GIT_LOG_ROOT_KEY: NodeKey = NodeKey::from_str("kode/git_log/root");
const GIT_CONSOLE_ROOT_KEY: NodeKey = NodeKey::from_str("kode/git_console/root");
const DIFF_ROOT_KEY: NodeKey = NodeKey::from_str("kode/diff/root");
const PREVIEW_SURFACE_KEY: NodeKey = NodeKey::from_str("kode/preview/surface");
const FALLBACK_PANEL_ROWS: usize = 12;

/// Returns whether `pointer` lies inside the committed Markdown/media preview surface bounds.
pub(super) fn is_pointer_over_preview(ctx: &EventCtx<'_>, pointer: Point<Px>) -> bool {
    contains_key(ctx, PREVIEW_SURFACE_KEY, pointer)
}
use crate::workbench_app::chrome::tokens::LIST_ROW_HEIGHT_PX;

/// Tracks pointer hover position and clears stale hover/drag state on leave or blur.
pub(super) fn handle_pointer_lifecycle(state: &mut WorkbenchState, event: &PlatformEvent) -> bool {
    match event {
        PlatformEvent::PointerMoved { position, .. } => {
            state.shell.w6.last_pointer_pos = Some(*position);
        }
        PlatformEvent::PointerLeft { .. } if !state.shell.w6.editor_dragging => {
            // Capture survives leaving the window; preserve the drag pointer position until release.
            state.shell.w6.last_pointer_pos = None;
            state.shell.w6.last_scroll_region = None;
        }
        PlatformEvent::PointerLeft { .. } => {}
        PlatformEvent::PointerCaptureLost { .. }
        | PlatformEvent::Focused { focused: false, .. } => {
            state.shell.w6.last_pointer_pos = None;
            state.shell.w6.last_scroll_region = None;
            state.shell.w6.editor_dragging = false;
            state.shell.w6.tabs_ui.dragging_view = None;
        }
        _ => {}
    }
    false
}

/// Converts a raw pixel wheel delta into discrete line steps.
fn wheel_delta_to_lines(delta_y: f32) -> Option<i64> {
    if !delta_y.is_finite() || delta_y == 0.0 {
        return None;
    }
    let step = (-delta_y / 40.0).round() as i64;
    Some(if step == 0 {
        if delta_y > 0.0 { -1 } else { 1 }
    } else {
        step
    })
}

/// Updates cached hover region directly from committed KPUI layout bounds.
pub(super) fn track_hover_region_from_ctx(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) {
    let diff_active = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.is_diff_toolbar_active());
    state.shell.w6.last_scroll_region = Some(resolve_scroll_region_from_ctx(
        &state.shell,
        ctx,
        pos,
        diff_active,
    ));
}

/// Scrolls the hovered pane resolved strictly from committed KPUI layout bounds.
pub(super) fn handle_wheel_delta_with_ctx(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    delta_y: f32,
) -> bool {
    if let Some(pos) = ctx.last_pointer_position() {
        state.shell.w6.last_pointer_pos = Some(pos);
    }
    let overlay_wheel = PlatformEvent::PointerWheel {
        window: state.window_id,
        delta: Point::new(Px(0.0), Px(delta_y)),
    };
    if let Some(handled) =
        super::overlay_dispatch::try_handle_topmost_overlay(state, &overlay_wheel)
    {
        return handled;
    }
    let Some(delta) = wheel_delta_to_lines(delta_y) else {
        return false;
    };
    let (diff_active, has_preview) = match state.controller.try_borrow() {
        Ok(c) => (c.is_diff_toolbar_active(), c.has_preview_snapshot()),
        Err(_) => return false,
    };
    let surface_inputs = CenterSurfaceInputs {
        diff_active,
        has_preview_snapshot: has_preview,
    };
    let hovered_pos = ctx
        .last_pointer_position()
        .or(state.shell.w6.last_pointer_pos);
    let over_preview = hovered_pos.is_some_and(|pos| is_pointer_over_preview(ctx, pos));
    let region = hovered_pos
        .map(|pos| resolve_scroll_region_from_ctx(&state.shell, ctx, pos, diff_active))
        .unwrap_or_else(|| center_region(&state.shell, surface_inputs));
    state.shell.w6.last_scroll_region = Some(region);
    let visible_rows = visible_rows_for_region(region, ctx);
    let _ = super::explorer_view::reconcile(state);
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    let preview_active = over_preview
        || state.shell.active_center_surface(surface_inputs) == ActiveCenterSurface::Preview;
    let changed = dispatch_wheel(
        &mut state.shell,
        &mut controller,
        WheelCtx {
            region,
            delta,
            diff_active,
            preview_active,
            visible_rows,
        },
    );
    drop(controller);
    let anchored = super::explorer_view::reconcile(state);
    changed || anchored
}

/// Fallback wheel entry used when no committed `EventCtx` is available.
pub(super) fn handle_wheel_delta(state: &mut WorkbenchState, delta_y: f32) -> bool {
    let Some(delta) = wheel_delta_to_lines(delta_y) else {
        return false;
    };
    handle_wheel_scroll(state, delta)
}

/// Scrolls whichever region was last resolved via committed bounds (or the active center surface).
pub(super) fn handle_wheel_scroll(state: &mut WorkbenchState, delta: i64) -> bool {
    let overlay_wheel = PlatformEvent::PointerWheel {
        window: state.window_id,
        delta: Point::new(Px(0.0), Px(-(delta as f32) * 40.0)),
    };
    if let Some(handled) =
        super::overlay_dispatch::try_handle_topmost_overlay(state, &overlay_wheel)
    {
        return handled;
    }
    let (diff_active, has_preview) = match state.controller.try_borrow() {
        Ok(c) => (c.is_diff_toolbar_active(), c.has_preview_snapshot()),
        Err(_) => return false,
    };
    let surface_inputs = CenterSurfaceInputs {
        diff_active,
        has_preview_snapshot: has_preview,
    };
    let region = state
        .shell
        .w6
        .last_scroll_region
        .unwrap_or_else(|| center_region(&state.shell, surface_inputs));
    let _ = super::explorer_view::reconcile(state);
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    let preview_active =
        state.shell.active_center_surface(surface_inputs) == ActiveCenterSurface::Preview;
    let changed = dispatch_wheel(
        &mut state.shell,
        &mut controller,
        WheelCtx {
            region,
            delta,
            diff_active,
            preview_active,
            visible_rows: FALLBACK_PANEL_ROWS,
        },
    );
    drop(controller);
    let anchored = super::explorer_view::reconcile(state);
    changed || anchored
}

/// Resolves the hovered scrollable pane solely from committed KPUI `EventCtx::node_bounds`.
pub(super) fn resolve_scroll_region_from_ctx(
    shell: &ShellState,
    ctx: &EventCtx<'_>,
    pointer: Point<Px>,
    diff_active: bool,
) -> ScrollRegion {
    if contains_key(ctx, GIT_CONSOLE_ROOT_KEY, pointer) {
        return ScrollRegion::BottomGitConsole;
    }
    if contains_key(ctx, GIT_LOG_ROOT_KEY.child(3), pointer) {
        return ScrollRegion::BottomGitRefs;
    }
    if contains_key(ctx, GIT_LOG_ROOT_KEY.child(7), pointer) {
        return ScrollRegion::BottomGitDetails;
    }
    if contains_key(ctx, GIT_LOG_ROOT_KEY.child(5), pointer) {
        return ScrollRegion::BottomGitGraph;
    }
    if contains_key(ctx, TERMINAL_ROOT_KEY, pointer) {
        return ScrollRegion::BottomTerminal;
    }
    if contains_key(ctx, BOTTOM_KEY, pointer) {
        return match shell.bottom.active {
            PanelId::Terminal => ScrollRegion::BottomTerminal,
            PanelId::Git if shell.git_console => ScrollRegion::BottomGitConsole,
            PanelId::Git => ScrollRegion::BottomGitGraph,
            other => ScrollRegion::BottomOther(other),
        };
    }
    if contains_key(ctx, DOCK_LEFT_KEY, pointer) {
        return ScrollRegion::LeftDock(shell.left.active);
    }
    if contains_key(ctx, DOCK_RIGHT_KEY, pointer) {
        return ScrollRegion::RightDock(shell.right.active);
    }
    if contains_key(ctx, PREVIEW_SURFACE_KEY, pointer) {
        return ScrollRegion::Preview;
    }
    if contains_key(ctx, DIFF_ROOT_KEY, pointer) || diff_active {
        ScrollRegion::Diff
    } else {
        ScrollRegion::Editor
    }
}

fn contains_key(ctx: &EventCtx<'_>, key: NodeKey, pt: Point<Px>) -> bool {
    ctx.node_bounds(LocalNodeKey::semantic(key))
        .is_some_and(|r| rect_contains(r, pt))
}

fn rect_contains(r: Rect<Px>, pt: Point<Px>) -> bool {
    pt.x.0 >= r.origin.x.0
        && pt.x.0 < r.origin.x.0 + r.size.width.0
        && pt.y.0 >= r.origin.y.0
        && pt.y.0 < r.origin.y.0 + r.size.height.0
}

fn visible_rows_for_region(region: ScrollRegion, ctx: &EventCtx<'_>) -> usize {
    let key = match region {
        ScrollRegion::LeftDock(_) => DOCK_LEFT_KEY.child(1),
        ScrollRegion::RightDock(_) => DOCK_RIGHT_KEY.child(1),
        ScrollRegion::BottomGitRefs => GIT_LOG_ROOT_KEY.child(3),
        ScrollRegion::BottomGitGraph => GIT_LOG_ROOT_KEY.child(5),
        ScrollRegion::BottomGitDetails => GIT_LOG_ROOT_KEY.child(7),
        ScrollRegion::BottomGitConsole => GIT_CONSOLE_ROOT_KEY,
        ScrollRegion::BottomTerminal => TERMINAL_ROOT_KEY,
        ScrollRegion::BottomOther(_) => BOTTOM_KEY.child(1),
        ScrollRegion::Editor | ScrollRegion::Preview | ScrollRegion::Diff => {
            return FALLBACK_PANEL_ROWS;
        }
    };
    ctx.committed_viewport_height(LocalNodeKey::semantic(key))
        .map_or(FALLBACK_PANEL_ROWS, |h| {
            (h.0 / LIST_ROW_HEIGHT_PX).floor().max(1.0) as usize
        })
}

const fn center_region(shell: &ShellState, inputs: CenterSurfaceInputs) -> ScrollRegion {
    match shell.active_center_surface(inputs) {
        ActiveCenterSurface::Diff => ScrollRegion::Diff,
        ActiveCenterSurface::Preview | ActiveCenterSurface::Editor => ScrollRegion::Editor,
    }
}

#[derive(Clone, Copy)]
struct WheelCtx {
    region: ScrollRegion,
    delta: i64,
    diff_active: bool,
    preview_active: bool,
    visible_rows: usize,
}

fn dispatch_wheel(
    shell: &mut ShellState,
    controller: &mut crate::workbench_app::controller::KodeWorkbench,
    ctx: WheelCtx,
) -> bool {
    let delta_i = ctx.delta.clamp(isize::MIN as i64, isize::MAX as i64) as isize;
    match ctx.region {
        ScrollRegion::Diff => {
            let before = controller.git_log().diff_projection().map(|d| d.scroll_row);
            controller.git_log_mut().scroll_diff(delta_i);
            controller.git_log().diff_projection().map(|d| d.scroll_row) != before
        }
        ScrollRegion::Preview => {
            let changed = controller.scroll_active_preview_vertical(ctx.delta);
            if changed && !ctx.preview_active && let Some(line) = controller.sync_source_from_preview() {
                shell.editor_scroll_line = line.saturating_sub(1);
            }
            changed
        }
        ScrollRegion::Editor => {
            if ctx.preview_active {
                controller.scroll_active_preview_vertical(ctx.delta)
            } else {
                let visible = controller.visible_lines_count().max(1);
                let (changed, sub) = controller.scroll_active_by_lines(ctx.delta as f64, visible);
                shell.editor_scroll_line = controller.active_view_state().scroll_line;
                shell.w6.editor_scroll_sub_line_px = sub;
                if changed { let _ = controller.sync_preview_from_source(); }
                changed
            }
        }
        ScrollRegion::LeftDock(panel)
        | ScrollRegion::RightDock(panel)
        | ScrollRegion::BottomOther(panel) => scroll_panel(
            shell,
            controller,
            panel,
            ctx.visible_rows,
            ctx.delta,
            ctx.diff_active,
        ),
        ScrollRegion::BottomGitRefs => {
            let total = crate::workbench_app::emit::bottom::git_log::refs_row_count(
                &controller.git_log().git_log_projection().refs,
            );
            PaneScrollOffsets::step(
                &mut shell.w6.scroll.git_refs,
                ctx.delta,
                total,
                ctx.visible_rows,
            )
        }
        ScrollRegion::BottomGitGraph => {
            controller.git_log_mut().scroll_graph(delta_i);
            true
        }
        ScrollRegion::BottomGitDetails => {
            controller.git_log_mut().scroll_details(delta_i);
            true
        }
        ScrollRegion::BottomGitConsole => PaneScrollOffsets::step(
            &mut shell.w6.scroll.git_console,
            ctx.delta,
            controller.git_log().console_count(),
            ctx.visible_rows,
        ),
        ScrollRegion::BottomTerminal => {
            controller.scroll_active_terminal(ctx.delta, ctx.visible_rows.max(1))
        }
    }
}

fn scroll_panel(
    shell: &mut ShellState,
    controller: &mut crate::workbench_app::controller::KodeWorkbench,
    panel: PanelId,
    visible_rows: usize,
    delta: i64,
    diff_active: bool,
) -> bool {
    match panel {
        PanelId::Project => {
            let total = controller.explorer_total_rows(shell.w6.active_explorer_filter());
            let drawer = shell.drawer_mode_with_diff(shell.viewport_height, diff_active);
            let visible = crate::explorer::viewport::visible_rows(
                controller.pane_heights(),
                shell.viewport_height,
                drawer,
                diff_active,
                shell.w6.explorer_filter_open,
            );
            PaneScrollOffsets::step(&mut shell.w6.scroll.explorer, delta, total, visible)
        }
        PanelId::Search => PaneScrollOffsets::step(
            &mut shell.w6.scroll.search,
            delta,
            controller.search_hit_count(),
            visible_rows,
        ),
        PanelId::Commit => {
            let total = crate::workbench_app::emit::project::commit::tree::commit_tree_row_count(
                controller.git_commit_entries(),
                shell.commit_group,
                &shell.commit_collapsed_folders,
                shell.commit_composer.mode == kode_git::CommitPanelMode::Staging,
            );
            PaneScrollOffsets::step(&mut shell.w6.scroll.commit, delta, total, visible_rows)
        }
        PanelId::Outline => PaneScrollOffsets::step(
            &mut shell.w6.scroll.outline,
            delta,
            controller.outline_symbol_count(),
            visible_rows,
        ),
        PanelId::Problems => PaneScrollOffsets::step(
            &mut shell.w6.scroll.problems,
            delta,
            controller.problem_count(shell.problems_project),
            visible_rows,
        ),
        PanelId::Terminal => controller.scroll_active_terminal(delta, visible_rows.max(1)),
        _ => false,
    }
}
