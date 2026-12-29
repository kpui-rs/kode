// @author kongweiguang
#![deny(unsafe_code)]

//! Pure immutable frame collection and guarded geometry synchronization helpers.
//!
//! `WorkbenchApp::emit` calls only `collect_emit_regions`, which acquires an immutable
//! `RefCell::try_borrow()` and performs zero polling, zero sizing write-backs, and zero I/O.
//! Layout/PTY geometry mutations live exclusively in `sync_workbench_geometry`, invoked from
//! startup, viewport resize, `EventCtx` height updates, and geometry-changing reducer paths.

use std::cell::RefCell;

use kpui::prelude::{Px, Size};

use super::controller::{GitLogController, KodeWorkbench, RegionFrameParams};
use super::emit;
use super::lsp_bridge::LspBridge;
use super::model::{RegionalViews, WorkbenchView};
use super::shell_state::{
    DockArea, DrawerMode, PanelId, ShellState, SideDockVisibility, code_font_line_height_px,
    effective_side_docks,
};
use super::terminal_geometry::sync_terminal_geometry;

/// Cheap scalar layout key guarding `sync_workbench_geometry` against redundant work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WorkbenchGeometryKey {
    viewport_w_bits: u32,
    viewport_h_bits: u32,
    left_visible: bool,
    right_visible: bool,
    drawer: DrawerMode,
    bottom_active: PanelId,
    left_active: PanelId,
    right_active: PanelId,
    diff_toolbar: bool,
    diff_layout: kode_git::DiffViewLayout,
    font_size: u8,
    terminal_dock: DockArea,
}

impl WorkbenchGeometryKey {
    /// Captures the current scalar layout key without allocating or scanning document text.
    pub(crate) fn capture(
        shell: &ShellState,
        viewport: Size<Px>,
        diff_toolbar: bool,
        diff_layout: kode_git::DiffViewLayout,
    ) -> Self {
        let docks = effective_side_docks(
            viewport.width.0,
            SideDockVisibility {
                left: shell.left.open,
                right: shell.right.open,
            },
        );
        let drawer = shell.drawer_mode_with_diff(viewport.height.0, diff_toolbar);
        Self {
            viewport_w_bits: viewport.width.0.to_bits(),
            viewport_h_bits: viewport.height.0.to_bits(),
            left_visible: docks.left,
            right_visible: docks.right,
            drawer,
            bottom_active: shell.bottom.active,
            left_active: shell.left.active,
            right_active: shell.right.active,
            diff_toolbar,
            diff_layout,
            font_size: shell.settings.font_size,
            terminal_dock: shell.placement(PanelId::Terminal).zone.dock_area(),
        }
    }
}

/// Synchronizes editor, diff, and terminal PTY metrics outside `emit`.
///
/// Terminal PTY resize is skipped whenever the terminal is hidden or `(cols, rows)` are unchanged.
pub(crate) fn sync_workbench_geometry(
    controller: &mut KodeWorkbench,
    shell: &ShellState,
    viewport: Size<Px>,
) -> (DrawerMode, bool, usize) {
    let docks = effective_side_docks(
        viewport.width.0,
        SideDockVisibility {
            left: shell.left.open,
            right: shell.right.open,
        },
    );
    let diff_toolbar = controller.is_diff_toolbar_active();
    let drawer = shell.drawer_mode_with_diff(viewport.height.0, diff_toolbar);
    let cols = emit::editor_columns_for(viewport.width.0, docks);
    let row_h = f32::from(code_font_line_height_px(shell.settings.font_size));
    controller.set_editor_row_height_px(row_h);
    let lines = controller
        .pane_heights()
        .editor_visible_lines_with_row_height(viewport.height.0, drawer, diff_toolbar, row_h)
        .max(1);
    controller.set_viewport_metrics(lines, cols);
    let diff_layout = controller.git_log().diff_layout();
    let diff_rows = GitLogController::visible_diff_rows(viewport.height.0, drawer, diff_layout);
    controller.git_log_mut().set_diff_viewport_rows(diff_rows);
    let terminal_visible = is_terminal_visible(shell, docks, drawer);
    let term_rows = if terminal_visible {
        let rows = sync_terminal_geometry(controller, shell, viewport, drawer, diff_toolbar);
        controller.set_terminal_visible_rows(rows);
        rows
    } else {
        0
    };
    (drawer, diff_toolbar, term_rows)
}

/// Captures the scalar geometry key for `WorkbenchState` without mutating the controller.
pub(crate) fn capture_geometry_key_for_state(
    state: &super::messages::WorkbenchState,
) -> WorkbenchGeometryKey {
    let viewport = Size::new(
        Px(state.shell.viewport_width),
        Px(state.shell.viewport_height),
    );
    let (diff, diff_layout) = state.controller.try_borrow().map_or(
        (false, kode_git::DiffViewLayout::default()),
        |c| (c.is_diff_toolbar_active(), c.git_log().diff_layout()),
    );
    WorkbenchGeometryKey::capture(&state.shell, viewport, diff, diff_layout)
}

/// Runs `sync_workbench_geometry` only when the scalar geometry key changed during reduction.
pub(crate) fn sync_geometry_if_changed_for_state(
    state: &super::messages::WorkbenchState,
    before: WorkbenchGeometryKey,
) {
    let after = capture_geometry_key_for_state(state);
    if after != before
        && let Ok(mut controller) = state.controller.try_borrow_mut()
    {
        let viewport = Size::new(
            Px(state.shell.viewport_width),
            Px(state.shell.viewport_height),
        );
        let _ = sync_workbench_geometry(&mut controller, &state.shell, viewport);
    }
}

/// Returns whether the Terminal panel is currently mounted inside a visible dock.
pub(crate) fn is_terminal_visible(
    shell: &ShellState,
    docks: SideDockVisibility,
    drawer: DrawerMode,
) -> bool {
    match shell.placement(PanelId::Terminal).zone.dock_area() {
        DockArea::Bottom => drawer != DrawerMode::Hidden && shell.bottom.active == PanelId::Terminal,
        DockArea::Left => docks.left && shell.left.active == PanelId::Terminal,
        DockArea::Right => docks.right && shell.right.active == PanelId::Terminal,
    }
}

/// Returns whether any LSP caret popup requires the active document's folding projection.
pub(crate) fn overlay_needs_folding(lsp_bridge: &LspBridge) -> bool {
    lsp_bridge.active_hover().is_some()
        || lsp_bridge.completion().is_open()
        || lsp_bridge.signature_help().open
        || lsp_bridge.peek().open
        || lsp_bridge.rename_preview().open
        || lsp_bridge.intel().code_actions.open
}

/// Pure immutable regional frame output consumed by `WorkbenchApp::emit`.
pub(crate) struct PureEmitFrame {
    pub(crate) regions: RegionalViews,
    pub(crate) compat_view: WorkbenchView,
    pub(crate) drawer: DrawerMode,
    pub(crate) diff_toolbar: bool,
}

/// Builds all regional views through an immutable `try_borrow()` with zero side effects.
pub(crate) fn collect_emit_regions(
    controller_cell: &RefCell<KodeWorkbench>,
    shell: &ShellState,
    viewport: Size<Px>,
    docks: SideDockVisibility,
    lsp_bridge: &LspBridge,
) -> Option<PureEmitFrame> {
    let controller = controller_cell.try_borrow().ok()?;
    let diff_toolbar = controller.is_diff_toolbar_active();
    let drawer = shell.drawer_mode_with_diff(viewport.height.0, diff_toolbar);
    let term_rows = if is_terminal_visible(shell, docks, drawer) {
        let area = shell.placement(PanelId::Terminal).zone.dock_area();
        controller
            .pane_heights()
            .terminal_visible_rows(viewport.height.0, drawer, diff_toolbar, area)
    } else {
        controller.terminal_visible_rows()
    };
    let params = RegionFrameParams {
        viewport,
        docks,
        drawer,
        diff_toolbar,
        term_rows,
        overlay_needs_folding: overlay_needs_folding(lsp_bridge),
        shell,
    };
    let regions = controller.build_regional_views(&params);
    let compat_view = WorkbenchView::from_regions(&regions);
    Some(PureEmitFrame {
        regions,
        compat_view,
        drawer,
        diff_toolbar,
    })
}
