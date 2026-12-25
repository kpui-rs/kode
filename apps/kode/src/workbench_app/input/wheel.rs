// @author kongweiguang
#![deny(unsafe_code)]

//! Pointer-hover tracking and per-pane mouse-wheel scroll routing.

use kpui::platform::PlatformEvent;
use kpui::prelude::{Px, Size};

use crate::workbench_app::geometry::{GeometryInput, LayoutGeometry};
use crate::workbench_app::layout_prefs::PersistedLayoutPrefs;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{
    ActiveCenterSurface, CenterSurfaceInputs, PaneScrollOffsets, PanelId, ScrollRegion, ShellState,
    side_dock_visible_rows,
};

/// Tracks pointer hover position and clears stale hover/drag state on leave or blur.
pub(super) fn handle_pointer_lifecycle(state: &mut WorkbenchState, event: &PlatformEvent) -> bool {
    match event {
        PlatformEvent::PointerMoved { position, .. } => {
            state.shell.w6.last_pointer_pos = Some(*position);
        }
        PlatformEvent::PointerLeft { .. }
        | PlatformEvent::PointerCaptureLost { .. }
        | PlatformEvent::Focused { focused: false, .. } => {
            state.shell.w6.last_pointer_pos = None;
            state.shell.w6.editor_dragging = false;
        }
        _ => {}
    }
    false
}

/// Converts a raw pixel wheel delta into discrete lines and scrolls the hovered pane.
pub(super) fn handle_wheel_delta(state: &mut WorkbenchState, delta_y: f32) -> bool {
    if !delta_y.is_finite() || delta_y == 0.0 {
        return false;
    }
    let step = (-delta_y / 40.0).round() as i64;
    let delta = if step == 0 {
        if delta_y > 0.0 { -1 } else { 1 }
    } else {
        step
    };
    handle_wheel_scroll(state, delta)
}

/// Scrolls whichever workbench pane sits under the hovered pointer without touching hidden views.
pub(super) fn handle_wheel_scroll(state: &mut WorkbenchState, delta: i64) -> bool {
    let (diff_active, has_preview) = match state.controller.try_borrow() {
        Ok(c) => (c.is_diff_toolbar_active(), c.has_preview_snapshot()),
        Err(_) => return false,
    };
    let surface_inputs = CenterSurfaceInputs {
        diff_active,
        has_preview_snapshot: has_preview,
    };
    let region = resolve_wheel_region(&state.shell, &state.w10.layout_prefs, surface_inputs);
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    let ctx = WheelCtx {
        region,
        delta,
        diff_active,
        preview_active: state.shell.active_center_surface(surface_inputs)
            == ActiveCenterSurface::Preview,
    };
    dispatch_wheel(&mut state.shell, &mut controller, ctx)
}

#[derive(Clone, Copy)]
struct WheelCtx {
    region: ScrollRegion,
    delta: i64,
    diff_active: bool,
    preview_active: bool,
}

fn resolve_wheel_region(
    shell: &ShellState,
    prefs: &PersistedLayoutPrefs,
    inputs: CenterSurfaceInputs,
) -> ScrollRegion {
    shell
        .w6
        .last_pointer_pos
        .map(|pos| hit_test_scroll_region_with_prefs(shell, prefs, pos, inputs.diff_active))
        .unwrap_or_else(|| match shell.active_center_surface(inputs) {
            ActiveCenterSurface::Diff => ScrollRegion::Diff,
            ActiveCenterSurface::Preview | ActiveCenterSurface::Editor => ScrollRegion::Editor,
        })
}

/// Routes wheel scroll against live persisted dock widths rather than static defaults.
fn hit_test_scroll_region_with_prefs(
    shell: &ShellState,
    prefs: &PersistedLayoutPrefs,
    pointer: kpui::prelude::Point<Px>,
    diff_active: bool,
) -> ScrollRegion {
    let geom = LayoutGeometry::compute(
        Size::new(Px(shell.viewport_width), Px(shell.viewport_height)),
        prefs,
        GeometryInput {
            maximized: false,
            left_open: shell.left.open,
            right_open: shell.right.open,
            bottom_open: shell.bottom.open,
            bottom_is_git_log: shell.bottom.active == PanelId::Git && !shell.git_console,
            collapse_progress: 1.0,
        },
    );
    let inside = |r: kpui::prelude::Rect<Px>| {
        pointer.x.0 >= r.origin.x.0
            && pointer.x.0 < r.origin.x.0 + r.size.width.0
            && pointer.y.0 >= r.origin.y.0
            && pointer.y.0 < r.origin.y.0 + r.size.height.0
    };
    if let Some(bottom) = geom.bottom_dock
        && inside(bottom)
    {
        return match shell.bottom.active {
            PanelId::Terminal => ScrollRegion::BottomTerminal,
            PanelId::Git if shell.git_console => ScrollRegion::BottomGitConsole,
            PanelId::Git => {
                let rail_right = bottom.origin.x.0 + 28.0;
                let refs_right = rail_right
                    + if shell.git_tree_collapsed {
                        0.0
                    } else {
                        prefs.git_refs_width_px
                    };
                let details_left = (bottom.origin.x.0 + bottom.size.width.0 - prefs.git_details_width_px)
                    .max(refs_right);
                if !shell.git_tree_collapsed && pointer.x.0 >= rail_right && pointer.x.0 < refs_right {
                    ScrollRegion::BottomGitRefs
                } else if pointer.x.0 >= details_left {
                    ScrollRegion::BottomGitDetails
                } else {
                    ScrollRegion::BottomGitGraph
                }
            }
            other => ScrollRegion::BottomOther(other),
        };
    }
    if let Some(left) = geom.left_dock
        && inside(left)
    {
        return ScrollRegion::LeftDock(shell.left.active);
    }
    if let Some(right) = geom.right_dock
        && inside(right)
    {
        return ScrollRegion::RightDock(shell.right.active);
    }
    if diff_active {
        ScrollRegion::Diff
    } else {
        ScrollRegion::Editor
    }
}

fn dispatch_wheel(
    shell: &mut ShellState,
    controller: &mut crate::workbench_app::controller::KodeWorkbench,
    ctx: WheelCtx,
) -> bool {
    let drawer = shell.drawer_mode_with_diff(shell.viewport_height, ctx.diff_active);
    let side_rows =
        side_dock_visible_rows(shell.viewport_height, drawer, ctx.diff_active, 32.0, 24.0);
    let delta_i = ctx.delta.clamp(isize::MIN as i64, isize::MAX as i64) as isize;
    match ctx.region {
        ScrollRegion::Diff => {
            let before = controller.git_log().diff_projection().map(|d| d.scroll_row);
            controller.git_log_mut().scroll_diff(delta_i);
            controller.git_log().diff_projection().map(|d| d.scroll_row) != before
        }
        ScrollRegion::Editor => {
            if ctx.preview_active {
                controller.scroll_active_preview_vertical(ctx.delta)
            } else {
                let changed = controller.scroll_active_vertical(ctx.delta);
                shell.editor_scroll_line = controller.active_view_state().scroll_line;
                changed
            }
        }
        ScrollRegion::LeftDock(panel)
        | ScrollRegion::RightDock(panel)
        | ScrollRegion::BottomOther(panel) => scroll_panel(
            shell,
            controller,
            panel,
            drawer,
            side_rows,
            ctx.delta,
            ctx.diff_active,
        ),
        ScrollRegion::BottomGitRefs => {
            let visible = crate::workbench_app::emit::bottom::git_log::refs_visible_rows_for(
                crate::workbench_app::emit::bottom::git_log::RefsViewportMetrics {
                    viewport_height: shell.viewport_height,
                    drawer,
                    diff_toolbar: ctx.diff_active,
                    options_open: shell.git_options_open,
                },
            );
            let total = crate::workbench_app::emit::bottom::git_log::refs_row_count(
                &controller.git_log().git_log_projection().refs,
            );
            PaneScrollOffsets::step(&mut shell.w6.scroll.git_refs, ctx.delta, total, visible)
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
            10,
        ),
        ScrollRegion::BottomTerminal => {
            scroll_terminal(shell, controller, drawer, ctx.diff_active, ctx.delta)
        }
    }
}

fn scroll_panel(
    shell: &mut ShellState,
    controller: &mut crate::workbench_app::controller::KodeWorkbench,
    panel: PanelId,
    drawer: crate::workbench_app::shell_state::DrawerMode,
    side_rows: usize,
    delta: i64,
    diff_active: bool,
) -> bool {
    match panel {
        PanelId::Project => {
            let explorer_rows =
                side_dock_visible_rows(shell.viewport_height, drawer, diff_active, 40.0, 24.0);
            PaneScrollOffsets::step(
                &mut shell.w6.scroll.explorer,
                delta,
                controller.explorer_total_rows(),
                explorer_rows,
            )
        }
        PanelId::Search => {
            let search_rows =
                side_dock_visible_rows(shell.viewport_height, drawer, diff_active, 110.0, 24.0);
            PaneScrollOffsets::step(
                &mut shell.w6.scroll.search,
                delta,
                controller.search_hit_count(),
                search_rows,
            )
        }
        PanelId::Commit => {
            let commit_rows = side_dock_visible_rows(
                shell.viewport_height,
                drawer,
                diff_active,
                crate::workbench_app::emit::project::commit::tree::COMMIT_HEADER_OVERHEAD_PX,
                crate::workbench_app::emit::project::commit::tree::COMMIT_ROW_HEIGHT_PX,
            );
            let view = controller.view_for_viewport(
                Size::new(Px(shell.viewport_width), Px(shell.viewport_height)),
                drawer,
            );
            let total = crate::workbench_app::emit::project::commit::tree::commit_tree_row_count(
                &view.commit_entries,
                shell.commit_group,
                &shell.commit_collapsed_folders,
            );
            PaneScrollOffsets::step(&mut shell.w6.scroll.commit, delta, total, commit_rows)
        }
        PanelId::Outline => {
            let outline_rows =
                side_dock_visible_rows(shell.viewport_height, drawer, diff_active, 40.0, 24.0);
            PaneScrollOffsets::step(
                &mut shell.w6.scroll.outline,
                delta,
                controller.outline_symbol_count(),
                outline_rows,
            )
        }
        PanelId::Problems => PaneScrollOffsets::step(
            &mut shell.w6.scroll.problems,
            delta,
            controller.problem_count(shell.problems_project),
            side_rows,
        ),
        PanelId::Terminal => scroll_terminal(shell, controller, drawer, diff_active, delta),
        _ => false,
    }
}

/// Scrolls terminal history from any dock placement using the active session's own offset.
fn scroll_terminal(
    shell: &ShellState,
    controller: &mut crate::workbench_app::controller::KodeWorkbench,
    drawer: crate::workbench_app::shell_state::DrawerMode,
    diff_active: bool,
    delta: i64,
) -> bool {
    let area = shell.placement(PanelId::Terminal).zone.dock_area();
    let visible = crate::workbench_app::controller::terminal_visible_rows_for_area(
        shell.viewport_height,
        drawer,
        diff_active,
        area,
    );
    controller.scroll_active_terminal(delta, visible)
}
