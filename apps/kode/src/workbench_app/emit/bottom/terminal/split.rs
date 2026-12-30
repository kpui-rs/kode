// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-pane terminal split emission rendering independent leaf mirrors without crosstalk.

use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, Route, SlotWriter};

use super::TerminalEmitExtras;
use super::row_emit::{TerminalRowSpec, emit_terminal_row};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::messages::terminal_g1::{
    RAW_OPEN_MENU_FOR_SESSION_BASE, RAW_RESET_SPLIT_BASE,
};
use crate::workbench_app::terminal::TerminalSplitPaneView;
use crate::workbench_app::terminal::layout_state::SplitAxis;

/// Minimum width or height (logical px) reserved for each split terminal pane.
pub(super) const MIN_PANE_PX: f32 = 80.0;

/// Emits two or more split terminal leaf panes side-by-side (`Vertical`) or stacked (`Horizontal`).
#[allow(
    clippy::too_many_arguments,
    reason = "matches emit_grid_body parameters without allocating an intermediate wrapper"
)]
pub(super) fn emit_split_grid(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    panes: &[TerminalSplitPaneView],
    axis: Option<SplitAxis>,
    split_ratio: f32,
    focused: bool,
    bar_overhead_px: f32,
    visible_budget: usize,
    switch_session_route: Option<Route<u64>>,
    extras: &TerminalEmitExtras<'_>,
    node: NodeKey,
) {
    let orientation = axis.unwrap_or(SplitAxis::Vertical);
    let container_style = match orientation {
        SplitAxis::Vertical => context.styles.shell.frame.topbar_group,
        SplitAxis::Horizontal => context.styles.shell.editor.lines_col,
    };
    let pane_rows = match orientation {
        SplitAxis::Vertical => visible_budget.max(1),
        SplitAxis::Horizontal => (visible_budget / panes.len().max(1)).max(1),
    };
    let (dock_w, dock_h) = live_dock_size_px(context, bar_overhead_px);
    let first_extent =
        compute_first_pane_extent_px(orientation, dock_w, dock_h, panes.len(), split_ratio);
    writer.container(node, container_style, |writer| {
        for (idx, pane) in panes.iter().enumerate() {
            if idx > 0 {
                let divider_idx = idx - 1;
                emit_split_divider(writer, context, node, orientation, divider_idx);
            }
            emit_split_leaf(
                writer,
                context,
                pane,
                orientation,
                focused,
                pane_rows,
                (idx == 0 && panes.len() == 2).then_some(first_extent).flatten(),
                switch_session_route,
                extras,
                node.child(500 + idx as u64),
            );
        }
    });
}

/// Emits one split leaf pane with focus accent bar, header, and shared row emission.
#[allow(
    clippy::too_many_arguments,
    reason = "single leaf emitter avoids heap wrapper allocation inside frame loop"
)]
fn emit_split_leaf(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane: &TerminalSplitPaneView,
    orientation: SplitAxis,
    focused: bool,
    pane_rows: usize,
    first_extent: Option<f32>,
    switch_session_route: Option<Route<u64>>,
    extras: &TerminalEmitExtras<'_>,
    pane_node: NodeKey,
) {
    writer.begin_container(pane_node, context.styles.shell.editor.lines_col);
    if let Some(extent) = first_extent {
        let (w, h, flags) = match orientation {
            SplitAxis::Vertical => (extent, 0.0, LayoutOverrideFlags::FIXED_W),
            SplitAxis::Horizontal => (0.0, extent, LayoutOverrideFlags::FIXED_H),
        };
        if let Ok(ov) = LayoutOverride::new_checked(w, h, 0.0, 0.0, flags) {
            writer.set_layout_override(ov);
        }
    }
    if let Some(route) = switch_session_route {
        writer.on_click(route.bind(pane.id.raw()));
    }
    if extras.context_menu_action.is_some() {
        writer.on_secondary_click(
            context
                .routes
                .terminal_g1
                .bind(RAW_OPEN_MENU_FOR_SESSION_BASE + pane.id.raw()),
        );
    }
    emit_split_leaf_header(writer, context, pane, focused, pane_node);
    let cursor_style = if pane.active && focused {
        context.styles.text.accent
    } else {
        context.styles.text.dim
    };
    // Subtle monospace dimming distinguishes inactive split panes across both Dark and Light themes.
    let base_style = if pane.active {
        extras
            .palette
            .map_or(context.styles.syntax.body, |p| p.fg[0])
    } else {
        context.styles.text.gutter_dim
    };
    for (row_idx, line) in pane.lines.iter().take(pane_rows).enumerate() {
        let row_node = pane_node.child(100 + row_idx as u64);
        let runs = pane.style_runs.get(row_idx).map_or(&[][..], Vec::as_slice);
        let cursor_col = pane
            .cursor
            .and_then(|(c_row, c_col)| (c_row == row_idx).then_some(c_col));
        let abs_row = pane.first_abs_row.saturating_add(row_idx);
        let block = pane
            .command_blocks
            .iter()
            .find(|b| b.abs_row == abs_row as u64);
        emit_terminal_row(
            writer,
            context,
            TerminalRowSpec {
                line,
                runs,
                abs_row,
                cursor_col,
                cursor_style,
                base_style,
                block,
                selection: pane.selection.as_ref(),
                find_matches: &pane.find_matches,
                hovered_link: pane.hovered_link,
                allow_ime_preedit: pane.active && focused,
            },
            extras,
            row_node,
        );
    }
    writer.end();
}

/// Emits the constant-height 2px top focus bar and slim 20px title header with a leading accent indicator.
fn emit_split_leaf_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane: &TerminalSplitPaneView,
    focused: bool,
    pane_node: NodeKey,
) {
    let accent_style = if pane.active && focused {
        context.styles.shell.editor.tab_accent
    } else if pane.active {
        context.styles.shell.editor.tab_accent_inactive
    } else {
        context.styles.shell.editor.tab_accent_idle
    };
    writer.begin_container(pane_node.child(2), accent_style);
    if let Ok(ov) = LayoutOverride::new_checked(0.0, 2.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_H) {
        writer.set_layout_override(ov);
    }
    writer.end();
    let header_fg = if pane.active && focused {
        context.styles.text.accent
    } else if pane.active {
        context.styles.text.body
    } else {
        context.styles.text.dim
    };
    let pane_header = pane_node.child(1);
    writer.begin_container(pane_header, context.styles.shell.frame.topbar_group);
    if let Ok(ov) = LayoutOverride::new_checked(0.0, 20.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_H) {
        writer.set_layout_override(ov);
    }
    // Crisp 3x12 vertical accent pill alongside the pane label reinforces which split leaf owns input.
    writer.begin_container(pane_header.child(2), accent_style);
    if let Ok(ov) = LayoutOverride::new_checked(
        3.0,
        12.0,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.end();
    writer.text_styled(pane_header.child(1), header_fg, &pane.label);
    writer.end();
}

/// Emits the draggable/double-click-resettable divider separating two split terminal panes.
fn emit_split_divider(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    grid_node: NodeKey,
    orientation: SplitAxis,
    divider_idx: usize,
) {
    let gap = crate::workbench_app::chrome::tokens::PANEL_GAP.max(4.0);
    let (hit_style, line_style, gw, gh, flags) = match orientation {
        SplitAxis::Vertical => (
            context.styles.splitters.vertical_hit,
            context.styles.splitters.vertical_line,
            gap,
            0.0,
            LayoutOverrideFlags::FIXED_W,
        ),
        SplitAxis::Horizontal => (
            context.styles.splitters.horizontal_hit,
            context.styles.splitters.horizontal_line,
            0.0,
            gap,
            LayoutOverrideFlags::FIXED_H,
        ),
    };
    let sep_node = grid_node.child(450 + divider_idx as u64);
    writer.begin_container(sep_node, hit_style);
    if let Ok(ov) = LayoutOverride::new_checked(gw, gh, 0.0, 0.0, flags) {
        writer.set_layout_override(ov);
    }
    writer.on_double_click(
        context
            .routes
            .terminal_g1
            .bind(RAW_RESET_SPLIT_BASE + divider_idx as u64),
    );
    writer.begin_container(sep_node.child(1), line_style);
    writer.end();
    writer.end();
}

/// Reads the live committed terminal dock `(width, height)` in logical pixels, falling back to
/// viewport geometry before the first layout commit.
fn live_dock_size_px(context: &RenderContext<'_>, bar_overhead_px: f32) -> (f32, f32) {
    use crate::theme::metrics::{LEFT_DOCK, RIGHT_DOCK, STRIPE_W, TOP_BAR};
    use crate::workbench_app::shell_state::{
        DIFF_TOOLBAR_HEIGHT_PX, DockArea, DrawerMode, PanelId, STATUSBAR_HEIGHT_PX,
        VERTICAL_CHROME_GAPS_PX, split_bottom_height,
    };
    let area = context.shell.placement(PanelId::Terminal).zone.dock_area();
    let heights = context.view.pane_heights;
    let fallback_w = match area {
        DockArea::Bottom => (context.viewport.width.0 - STRIPE_W * 2.0).max(0.0),
        DockArea::Left => LEFT_DOCK,
        DockArea::Right => RIGHT_DOCK,
    };
    let dock_w = heights
        .terminal_content_w_px
        .filter(|w| w.is_finite() && *w > 0.0)
        .unwrap_or(fallback_w);
    let fallback_h = match area {
        DockArea::Bottom => {
            if context.drawer == DrawerMode::Hidden {
                0.0
            } else {
                (split_bottom_height(context.viewport.height.0, context.diff_toolbar) - 32.0)
                    .max(0.0)
            }
        }
        DockArea::Left | DockArea::Right => {
            let bottom_h = if context.drawer == DrawerMode::Split {
                split_bottom_height(context.viewport.height.0, context.diff_toolbar)
            } else {
                0.0
            };
            let diff_extra = if context.drawer == DrawerMode::Split && context.diff_toolbar {
                DIFF_TOOLBAR_HEIGHT_PX
            } else {
                0.0
            };
            (context.viewport.height.0
                - TOP_BAR
                - STATUSBAR_HEIGHT_PX
                - VERTICAL_CHROME_GAPS_PX
                - bottom_h
                - diff_extra
                - 32.0)
                .max(0.0)
        }
    };
    let raw_h = heights
        .terminal_px
        .filter(|h| h.is_finite() && *h > 0.0)
        .unwrap_or(fallback_h);
    let overhead = if bar_overhead_px.is_finite() {
        bar_overhead_px.max(0.0)
    } else {
        0.0
    };
    (dock_w, (raw_h - overhead).max(0.0))
}

/// Computes the primary pane extent in logical pixels from live dock dimensions, respecting
/// `MIN_PANE_PX` (`80 px`).
pub(super) fn compute_first_pane_extent_px(
    orientation: SplitAxis,
    dock_width_px: f32,
    dock_height_px: f32,
    pane_count: usize,
    ratio: f32,
) -> Option<f32> {
    if pane_count != 2 {
        return None;
    }
    let gap = crate::workbench_app::chrome::tokens::PANEL_GAP.max(4.0);
    let raw_extent = match orientation {
        SplitAxis::Vertical => dock_width_px,
        SplitAxis::Horizontal => dock_height_px,
    };
    if !raw_extent.is_finite() {
        return None;
    }
    let total = (raw_extent - gap).max(0.0);
    if total < MIN_PANE_PX * 2.0 {
        return None;
    }
    let safe_ratio = if ratio.is_finite() {
        ratio.clamp(0.15, 0.85)
    } else {
        0.5
    };
    Some((total * safe_ratio).clamp(MIN_PANE_PX, total - MIN_PANE_PX))
}
