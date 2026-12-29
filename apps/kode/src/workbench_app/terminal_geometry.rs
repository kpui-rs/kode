// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal PTY geometry synchronization derived from real committed node bounds.
//!
//! Column count is computed from the committed terminal content width minus horizontal padding
//! divided by the single-source [`TextMetrics`] cell width; row count from the committed dock
//! height. No `8.5`-style character-width guess or fixed header-height constant remains. Before
//! the first committed bounds exist the layout input is used once, then the next committed frame
//! corrects it; `TerminalSlot::resize_active` deduplicates identical sizes so this never loops.

use kpui::prelude::{Px, Size};

use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::font_metrics::TextMetrics;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{self, DockArea, DrawerMode};

/// Horizontal padding removed from the committed terminal content width before cell division.
const TERMINAL_CONTENT_PAD_X_PX: f32 = 8.0;

/// Lower/upper bound on emitted terminal columns to keep a pathological layout usable.
const MIN_TERMINAL_COLS: usize = 20;
const MAX_TERMINAL_COLS: usize = 400;

/// Computes exact terminal row budget from its live dock placement and syncs PTY dimensions.
pub(crate) fn sync_terminal_geometry_for_state(state: &WorkbenchState) {
    let diff_toolbar = state
        .controller
        .try_borrow()
        .is_ok_and(|controller| controller.is_diff_toolbar_active());
    let viewport = Size::new(
        Px(state.shell.viewport_width),
        Px(state.shell.viewport_height),
    );
    let drawer = state
        .shell
        .drawer_mode_with_diff(viewport.height.0, diff_toolbar);
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        let _ = sync_terminal_geometry(
            &mut controller,
            &state.shell,
            viewport,
            drawer,
            diff_toolbar,
        );
    }
}

/// Computes exact terminal row budget from its live dock placement and syncs PTY dimensions.
pub(crate) fn sync_terminal_geometry(
    controller: &mut KodeWorkbench,
    shell: &shell_state::ShellState,
    viewport: Size<Px>,
    drawer: DrawerMode,
    diff_toolbar: bool,
) -> usize {
    let area = shell
        .placement(shell_state::PanelId::Terminal)
        .zone
        .dock_area();
    let heights = controller.pane_heights();
    let term_rows = heights.terminal_visible_rows(viewport.height.0, drawer, diff_toolbar, area);
    if term_rows > 0 {
        let metrics = TextMetrics::for_font_size_at_scale(
            f32::from(shell.settings.font_size),
            shell.scale_factor as f32,
        );
        let fallback_w = terminal_layout_fallback_width(area, viewport.width.0);
        let content_w = heights
            .terminal_content_w_px
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(fallback_w);
        let padded = (content_w - TERMINAL_CONTENT_PAD_X_PX).max(metrics.cell_width_px() * 8.0);
        let term_cols = metrics
            .columns_for_width(padded)
            .clamp(MIN_TERMINAL_COLS, MAX_TERMINAL_COLS) as u16;
        controller.resize_terminal(term_cols, term_rows as u16);
    }
    term_rows
}

/// Layout-input terminal width used only until the first committed content bounds exist.
fn terminal_layout_fallback_width(area: DockArea, viewport_width_px: f32) -> f32 {
    use crate::theme::metrics::{LEFT_DOCK, RIGHT_DOCK, STRIPE_W};
    match area {
        DockArea::Bottom => (viewport_width_px - STRIPE_W * 2.0).max(160.0),
        DockArea::Left => LEFT_DOCK,
        DockArea::Right => RIGHT_DOCK,
    }
}
