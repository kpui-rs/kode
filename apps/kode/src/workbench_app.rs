// @author kongweiguang

#![deny(unsafe_code)]

//! Shared Kode product composition for native windows and headless acceptance.

mod chrome;
mod clipboard;
mod commands;
mod controller;
mod editor;
mod emit;
mod git;
mod grapheme;
mod input;
mod lsp;
pub(crate) mod messages;
mod model;
mod preview;
pub(crate) mod shell_state;
mod syntax;
mod terminal;
pub(crate) mod theme;
mod util;

#[cfg(test)]
mod acceptance;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kode_core::WorkbenchSettings;
use kpui::platform::{PlatformCommand, PlatformEvent};
use kpui::prelude::{
    AppSetup, Application, CloseDecision, Px, ScaleFactor, Size, SlotWriter, ValueState, WindowId,
};
use kpui::style::Palette;
use kpui::types::ScopeId;

use self::chrome::ThemeStyleSets;
pub(crate) use self::controller::KodeWorkbench;
use self::emit::RenderContext;
use self::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState, reduce_workbench};
use self::model::InspectSummary;
use self::shell_state::{DrawerMode, SideDockVisibility, effective_side_docks};
pub(crate) use self::util::current_workspace_root;

/// Host-owned logical viewport shared with resize-aware emission.
pub(crate) type ViewportShare = Rc<Cell<Size<Px>>>;

/// KPUI application facade over a controller shared with native and headless hosts.
#[derive(Debug)]
pub(crate) struct WorkbenchApp {
    controller: Rc<RefCell<KodeWorkbench>>,
    font_size: Px,
    tab_spaces: u8,
    styles: Option<ThemeStyleSets>,
    viewport: ViewportShare,
    window_id: WindowId,
    last_viewport_key: Option<(i32, i32, DrawerMode, bool)>,
    last_window_title: Option<String>,
}

impl WorkbenchApp {
    /// Keeps the workbench on the UI thread and shares ownership with runtime inspection.
    pub(crate) fn new(
        controller: Rc<RefCell<KodeWorkbench>>,
        settings: &WorkbenchSettings,
    ) -> Self {
        Self {
            controller,
            font_size: Px(settings.font_size_px()),
            tab_spaces: settings.tab_spaces(),
            styles: None,
            viewport: Rc::new(Cell::new(Size::new(Px(1440.0), Px(900.0)))),
            window_id: WindowId::INVALID,
            last_viewport_key: None,
            last_window_title: None,
        }
    }

    /// Supplies the actual host viewport, resize cell, and native window identity.
    pub(crate) fn with_host_context(
        mut self,
        viewport: Size<Px>,
        shared: ViewportShare,
        window_id: WindowId,
    ) -> Self {
        shared.set(viewport);
        self.viewport = shared;
        self.window_id = window_id;
        self
    }
}

impl Application for WorkbenchApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    /// Starts with the existing product controller and default v7 presentation state.
    fn initial_state(&self) -> Self::State {
        let mut state = WorkbenchState::new(Rc::clone(&self.controller), self.window_id);
        let viewport = self.viewport.get();
        state.shell.viewport_width = viewport.width.0;
        state.shell.viewport_height = viewport.height.0;
        state.shell.settings.tab_size = self.tab_spaces;
        if let Ok(controller) = self.controller.try_borrow() {
            state.shell.settings.workspace_trusted = controller.is_workspace_trusted();
            state.shell.settings.lsp_status_label = controller.lsp_status_label();
        }
        ValueState(state)
    }

    /// Registers both literal theme sets and every closure-free interactive route.
    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        self.styles = Some(chrome::register_styles(setup, self.font_size)?);
        WorkbenchRoutes::register(setup)
    }

    /// Emits one bounded semantic view from the exact controller used by automation.
    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        _scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        let Some(style_sets) = &self.styles else {
            return;
        };
        let viewport = self.viewport.get();
        let docks = effective_side_docks(
            viewport.width.0,
            SideDockVisibility {
                left: state.0.shell.left.open,
                right: state.0.shell.right.open,
            },
        );
        let (view, drawer, diff_toolbar, service_error) = {
            let Ok(mut controller) = self.controller.try_borrow_mut() else {
                return;
            };
            controller.poll_services();
            let _ = controller.apply_queued_actions();
            let service_error = controller.oldest_service_error().map(str::to_string);
            let diff_toolbar = controller.is_diff_toolbar_active();
            let drawer = state
                .0
                .shell
                .drawer_mode_with_diff(viewport.height.0, diff_toolbar);
            let cols = emit::editor_columns_for(viewport.width.0, docks);
            let lines =
                controller::editor_line_budget(viewport.height.0, drawer, diff_toolbar).max(1);
            controller.set_viewport_metrics(lines, cols);
            let diff_layout = controller.git_log().diff_layout();
            let diff_rows = controller::GitLogController::visible_diff_rows(
                viewport.height.0,
                drawer,
                diff_layout,
            );
            controller.git_log_mut().set_diff_viewport_rows(diff_rows);
            let term_rows = sync_terminal_geometry(
                &mut controller,
                &state.0.shell,
                viewport,
                drawer,
                diff_toolbar,
            );
            let view = controller.view_for_viewport_with_terminal_rows(
                viewport,
                drawer,
                &state.0.shell.w6.scroll,
                term_rows,
            );
            (view, drawer, diff_toolbar, service_error)
        };
        let notice = state.0.shell.notice.as_deref().or(service_error.as_deref());
        let context = RenderContext {
            styles: style_sets.get(state.0.shell.theme),
            editor_font_tier: style_sets
                .editor_font_tier(state.0.shell.theme, state.0.shell.settings.font_size),
            routes,
            view: &view,
            shell: &state.0.shell,
            paths: state.0.paths.as_ref(),
            viewport,
            drawer,
            diff_toolbar,
            left_visible: docks.left,
            right_visible: docks.right,
            notice,
            tab_spaces: state.0.shell.settings.tab_size,
        };
        emit::emit_workbench(writer, context);
    }

    /// Dispatches real native actions through the typed workbench reducer.
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        reduce_workbench
    }

    /// Vetoes unapproved destructive close while retaining the complete native prompt report.
    fn on_close_requested(&mut self, state: &mut Self::State, window: WindowId) -> CloseDecision {
        state.0.window_id = window;
        self.window_id = window;
        state
            .0
            .controller
            .try_borrow_mut()
            .map_or(CloseDecision::Veto, |mut controller| {
                controller.resolve_close(false)
            })
    }

    /// Updates live viewport metrics and requests re-emit when dimensions or snap thresholds change.
    fn on_viewport_changed(
        &mut self,
        state: &mut Self::State,
        viewport: Size<Px>,
        scale_factor: ScaleFactor,
    ) -> bool {
        self.viewport.set(viewport);
        state.0.shell.scale_factor = scale_factor.value();
        state.0.shell.viewport_width = viewport.width.0;
        state.0.shell.viewport_height = viewport.height.0;
        let docks = effective_side_docks(
            viewport.width.0,
            SideDockVisibility {
                left: state.0.shell.left.open,
                right: state.0.shell.right.open,
            },
        );
        let diff_toolbar = state
            .0
            .controller
            .try_borrow()
            .is_ok_and(|controller| controller.is_diff_toolbar_active());
        let drawer = state
            .0
            .shell
            .drawer_mode_with_diff(viewport.height.0, diff_toolbar);
        state.0.shell.reconcile_active_input_with_diff(diff_toolbar);
        if let Ok(mut controller) = state.0.controller.try_borrow_mut() {
            let cols = emit::editor_columns_for(viewport.width.0, docks);
            let lines =
                controller::editor_line_budget(viewport.height.0, drawer, diff_toolbar).max(1);
            controller.set_viewport_metrics(lines, cols);
            let diff_layout = controller.git_log().diff_layout();
            let diff_rows = controller::GitLogController::visible_diff_rows(
                viewport.height.0,
                drawer,
                diff_layout,
            );
            controller.git_log_mut().set_diff_viewport_rows(diff_rows);
            let _ = sync_terminal_geometry(
                &mut controller,
                &state.0.shell,
                viewport,
                drawer,
                diff_toolbar,
            );
        }
        let compact = viewport.width.0 < 680.0;
        let next_key = (
            viewport.width.0.round() as i32,
            viewport.height.0.round() as i32,
            drawer,
            compact,
        );
        let changed = self.last_viewport_key != Some(next_key);
        self.last_viewport_key = Some(next_key);
        changed
    }

    /// Publishes the active Dark or Light palette so `run_until_close` switches themes live.
    fn desired_palette(&self, state: &Self::State) -> Option<Palette> {
        Some(state.0.shell.theme.palette())
    }

    /// Routes native keyboard shortcuts, wheel scrolling, text edits, and single-commit IME text.
    fn on_platform_event(&mut self, state: &mut Self::State, event: &PlatformEvent) -> bool {
        input::handle_platform_event(&mut state.0, event)
    }

    /// Drains queued native window commands and updates window title on workspace changes.
    fn take_platform_commands(
        &mut self,
        state: &mut Self::State,
        window: WindowId,
    ) -> Vec<PlatformCommand> {
        let mut commands = std::mem::take(&mut state.0.pending_commands);
        if window.is_defined() {
            state.0.window_id = window;
            self.window_id = window;
            if let Ok(controller) = state.0.controller.try_borrow() {
                let project = controller.workspace_title();
                let next_title = if project.is_empty() {
                    "Kode".to_string()
                } else {
                    format!("{project} — Kode")
                };
                if self.last_window_title.as_deref() != Some(next_title.as_str()) {
                    self.last_window_title = Some(next_title.clone());
                    commands.push(PlatformCommand::SetTitle {
                        window,
                        title: next_title,
                    });
                }
            }
        }
        commands
    }
}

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
fn sync_terminal_geometry(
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
    let term_rows =
        controller::terminal_visible_rows_for_area(viewport.height.0, drawer, diff_toolbar, area);
    if term_rows > 0 {
        let rail_w = if area != shell_state::DockArea::Bottom {
            270.0_f32
        } else {
            (viewport.width.0 - 76.0).max(160.0)
        };
        let term_cols = (rail_w / 8.5).floor().clamp(20.0, 240.0) as u16;
        controller.resize_terminal(term_cols, term_rows as u16);
    }
    term_rows
}

/// Builds one redacted semantic summary without creating a native window.
pub(crate) fn inspect_summary_json(root: impl AsRef<std::path::Path>) -> Result<String, String> {
    let workbench = KodeWorkbench::new(root)?;
    let summary: InspectSummary = workbench.inspect_summary();
    Ok(summary.to_json())
}
