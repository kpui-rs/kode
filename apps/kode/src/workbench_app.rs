// @author kongweiguang

#![deny(unsafe_code)]

//! Shared Kode product composition for native windows and headless acceptance.

pub(crate) mod chrome;
mod clipboard;
mod commands;
pub(crate) mod controller;
mod editor;
mod emit;
pub(crate) mod font_metrics;
mod git;
pub(crate) mod geometry;
mod grapheme;
pub(crate) mod i18n;
mod input;
pub(crate) mod layout_prefs;
mod lsp;
pub(crate) mod lsp_bridge;
pub(crate) mod messages;
mod model;
pub(crate) mod navigation;
pub(crate) mod picker;
mod preview;
pub(crate) mod quick_open;
pub(crate) mod services;
pub(crate) mod shell_state;
pub(crate) mod startup_view;
mod syntax;
pub(crate) mod tabs_state;
pub(crate) mod telemetry;
mod terminal;
pub(crate) mod theme;
mod toast_wake; pub(crate) mod typography;
mod util;
pub(crate) mod window_domain;

#[cfg(test)]
mod acceptance;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kode_core::WorkbenchSettings;
use kpui::platform::{PlatformCommand, PlatformEvent};
use kpui::prelude::{
    AppSetup, Application, CaptureRequest, CloseDecision, EventCtx, Px, Rect, ScaleFactor, Size,
    SlotWriter, ValueState, WindowId,
};
use kpui::style::Palette;
use kpui::types::ScopeId;

use self::chrome::ThemeStyleSets;
pub(crate) use self::controller::KodeWorkbench;
use self::emit::RenderContext;
use self::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState, reduce_workbench};
use self::shell_state::{DrawerMode, SideDockVisibility, effective_side_docks};
pub(crate) use self::util::{current_workspace_root, inspect_summary_json};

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
    last_viewport_key: Option<(i32, i32, u32, DrawerMode, bool)>,
    last_window_title: Option<String>,
    last_window_backdrop: Option<window_domain::WindowBackdropMode>,
    pointer: input::PointerBridgeState,
    last_ime_area: Option<Rect<Px>>,
    pending_capture: CaptureRequest,
    clock_origin: std::time::Instant,
    backend_bridge: Option<crate::fixture::host::BackendBridge>,
    toast_wake_deadline: Cell<Option<u64>>,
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
            viewport: Rc::new(Cell::new(Size::new(
                Px(crate::theme::metrics::DEFAULT_WINDOW_W),
                Px(crate::theme::metrics::DEFAULT_WINDOW_H),
            ))),
            window_id: WindowId::INVALID,
            last_viewport_key: None,
            last_window_title: None,
            last_window_backdrop: None,
            pointer: input::PointerBridgeState::new(),
            last_ime_area: None,
            pending_capture: CaptureRequest::Keep,
            clock_origin: std::time::Instant::now(),
            backend_bridge: None,
            toast_wake_deadline: Cell::new(None),
        }
    }

    /// Attaches the shared backend preference and fallback notice bridge.
    pub(crate) fn with_backend_bridge(
        mut self,
        bridge: crate::fixture::host::BackendBridge,
    ) -> Self {
        self.backend_bridge = Some(bridge);
        self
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
        if let Ok(mut controller) = self.controller.try_borrow_mut() {
            state.shell.settings.lsp_status_label = controller.lsp_status_label();
            let _ = controller.restore_default_session(&mut state.shell, &mut state.w10);
            controller.auto_load_restored_git_log(state.shell.bottom.active == shell_state::PanelId::Git);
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
        let Some(style_sets) = &self.styles else { return; };
        let viewport = self.viewport.get();
        if let Some(bridge) = &self.backend_bridge { bridge.recovery().capture_popup(state.0.shell.open_popup); }
        let docks = effective_side_docks(
            viewport.width.0,
            SideDockVisibility {
                left: state.0.shell.left.open,
                right: state.0.shell.right.open,
            },
        );
        let Some(frame) = collect_emit_frame(&self.controller, &state.0.shell, viewport, docks) else { return; };
        let backend_notice = self
            .backend_bridge
            .as_ref()
            .and_then(crate::fixture::host::BackendBridge::active_notice);
        let notice = backend_notice
            .as_deref()
            .or(state.0.shell.notice.as_deref())
            .or(frame.service_error.as_deref());
        let active_preset = crate::theme::KodeThemeId::from_id(&state.0.shell.settings.v5.selected_theme_id).unwrap_or_else(|| state.0.shell.theme.preset());
        let context = RenderContext {
            styles: style_sets.get_preset(active_preset),
            editor_font_tier: style_sets.editor_font_tier_preset(active_preset, state.0.shell.settings.font_size),
            routes,
            view: &frame.view,
            shell: &state.0.shell,
            paths: state.0.paths.as_ref(),
            viewport,
            drawer: frame.drawer,
            diff_toolbar: frame.diff_toolbar,
            left_visible: docks.left,
            right_visible: docks.right,
            notice,
            tab_spaces: state.0.shell.settings.tab_size,
            editor_selection: frame.editor_selection,
            editor_bracket_pair: frame.editor_bracket_pair,
            editor_find_matches: &frame.editor_find_matches,
            editor_active_find: frame.editor_active_find,
            terminal_selection: frame.terminal_selection.as_ref(),
            recent_workspaces: &frame.recent_workspaces,
            workspace_root: &frame.workspace_root,
            split_secondary: frame.split_secondary.as_ref(),
            lsp_bridge: Some(&state.0.lsp_bridge),
            w10: Some(&state.0.w10),
            ime_composition: state.0.ime_composition.as_ref(),
        };
        toast_wake::arm_toast_expiry_wake(self.window_id, &state.0, &self.toast_wake_deadline);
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
        let decision = state.0.controller.try_borrow_mut().map_or(CloseDecision::Veto, |mut c| c.resolve_close(false));
        if matches!(decision, CloseDecision::Allow)
            && let Ok(c) = state.0.controller.try_borrow()
        {
            c.save_default_session(&state.0.shell, &state.0.w10);
        }
        decision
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
        let docks = effective_side_docks(viewport.width.0, SideDockVisibility { left: state.0.shell.left.open, right: state.0.shell.right.open });
        let diff_toolbar = state.0.controller.try_borrow().is_ok_and(|c| c.is_diff_toolbar_active());
        let drawer = state.0.shell.drawer_mode_with_diff(viewport.height.0, diff_toolbar);
        state.0.shell.reconcile_active_input_with_diff(diff_toolbar);
        if let Ok(mut controller) = state.0.controller.try_borrow_mut() {
            let cols = emit::editor_columns_for(viewport.width.0, docks);
            let row_h = f32::from(shell_state::code_font_line_height_px(state.0.shell.settings.font_size));
            controller.set_editor_row_height_px(row_h);
            let lines = controller.pane_heights().editor_visible_lines_with_row_height(viewport.height.0, drawer, diff_toolbar, row_h).max(1);
            controller.set_viewport_metrics(lines, cols);
            let diff_layout = controller.git_log().diff_layout();
            let diff_rows = controller::GitLogController::visible_diff_rows(viewport.height.0, drawer, diff_layout);
            controller.git_log_mut().set_diff_viewport_rows(diff_rows);
            let _ = sync_terminal_geometry(&mut controller, &state.0.shell, viewport, drawer, diff_toolbar);
        }
        let compact = viewport.width.0 < 680.0;
        let scale_bits = (scale_factor.value() * 100.0).round().max(0.0) as u32;
        let next_key = (viewport.width.0.round() as i32, viewport.height.0.round() as i32, scale_bits, drawer, compact);
        let changed = self.last_viewport_key != Some(next_key);
        self.last_viewport_key = Some(next_key);
        changed
    }

    /// Publishes the active Dark or Light palette so `run_until_close` switches themes live.
    fn desired_palette(&self, state: &Self::State) -> Option<Palette> {
        if let Some(bridge) = &self.backend_bridge {
            bridge.set_desired(state.0.shell.settings.v5.render_backend_preference());
        }
        Some(theme::palette_for_preset(crate::theme::KodeThemeId::from_id(&state.0.shell.settings.v5.selected_theme_id).unwrap_or_else(|| state.0.shell.theme.preset())))
    }

    /// Routes native keyboard shortcuts, wheel scrolling, text edits, and single-commit IME text.
    fn on_platform_event(&mut self, state: &mut Self::State, event: &PlatformEvent) -> bool {
        input::handle_platform_event(&mut state.0, event)
    }

    /// Routes events with committed-frame `EventCtx` geometry for pointer selection and IME alignment.
    fn on_platform_event_with_ctx(
        &mut self,
        state: &mut Self::State,
        event: &PlatformEvent,
        ctx: &EventCtx<'_>,
    ) -> kpui::Invalidation {
        let recovered = self.backend_bridge.as_ref().is_some_and(|bridge| bridge.recovery().apply(&mut state.0));
        let notice = self.backend_bridge.as_ref().and_then(|bridge| bridge.take_pending_notice());
        if let Some(text) = notice.as_deref() { state.0.shell.notifications.bridge_legacy_notice(Some(text), messages::feedback::current_epoch_ms()); }
        let reset = matches!(event, PlatformEvent::WakeRequested | PlatformEvent::IdleTimeout);
        let expired = toast_wake::tick_toasts(&mut state.0, reset, &self.toast_wake_deadline);
        let now_ms = self
            .clock_origin
            .elapsed()
            .as_millis()
            .min(u128::from(u64::MAX)) as u64;
        let (rebuild, capture) = input::handle_event_with_ctx(
            &mut state.0,
            &mut self.pointer,
            &mut self.last_ime_area,
            event,
            ctx,
            now_ms,
        );
        let heights_changed = state.0.controller.try_borrow_mut().is_ok_and(|mut c| c.sync_pane_heights_from_ctx(ctx));
        self.pending_capture = capture;
        let commit_applied = controller::git_commit::apply_pending_commit(&mut state.0);
        (rebuild || heights_changed || recovered || notice.is_some() || expired || commit_applied).into()
    }

    /// Publishes explicit pointer capture requests computed by `on_platform_event_with_ctx`.
    fn on_pointer_capture_request(
        &mut self,
        _state: &mut Self::State,
        _event: &PlatformEvent,
        _ctx: &EventCtx<'_>,
    ) -> CaptureRequest {
        std::mem::replace(&mut self.pending_capture, CaptureRequest::Keep)
    }

    fn drain_image_updates(&mut self, state: &mut Self::State) -> Vec<kpui::prelude::ImageUpdate> {
        state.0.controller.try_borrow_mut().map_or_else(|_| Vec::new(), |mut c| c.drain_preview_image_updates())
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
                    format!("{project} — Kode") // I18N-ALLOW: product brand window title format
                };
                if self.last_window_title.as_deref() != Some(next_title.as_str()) {
                    self.last_window_title = Some(next_title.clone());
                    commands.push(PlatformCommand::SetTitle {
                        window,
                        title: next_title,
                    });
                }
            }
            window_domain::sync_window_backdrop(&mut self.last_window_backdrop, &state.0.shell.settings.v5.window_backdrop, window, &mut commands);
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
    let term_rows = controller.pane_heights().terminal_visible_rows(viewport.height.0, drawer, diff_toolbar, area);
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

/// Snapshot assembled for one `WorkbenchApp::emit` pass.
struct EmitFrame {
    view: model::WorkbenchView,
    drawer: DrawerMode,
    diff_toolbar: bool,
    service_error: Option<String>,
    editor_selection: Option<(u64, u64)>,
    editor_bracket_pair: Option<(u64, u64)>,
    editor_find_matches: Vec<(u64, u64)>,
    editor_active_find: Option<(u64, u64)>,
    terminal_selection: Option<terminal::TerminalSelection>,
    recent_workspaces: Vec<kode_core::RecentWorkspaceEntry>,
    workspace_root: String,
    split_secondary: Option<controller::SecondaryPaneView>,
}

/// Polls services, syncs viewport geometry, and snapshots overlays for one frame emit.
fn collect_emit_frame(
    controller_cell: &RefCell<KodeWorkbench>,
    shell: &shell_state::ShellState,
    viewport: Size<Px>,
    docks: SideDockVisibility,
) -> Option<EmitFrame> {
    let mut controller = controller_cell.try_borrow_mut().ok()?;
    controller.poll_services();
    let _ = controller.apply_queued_actions();
    let service_error = controller.oldest_service_error().map(str::to_string);
    let diff_toolbar = controller.is_diff_toolbar_active();
    let drawer = shell.drawer_mode_with_diff(viewport.height.0, diff_toolbar);
    let cols = emit::editor_columns_for(viewport.width.0, docks);
    let row_h = f32::from(shell_state::code_font_line_height_px(shell.settings.font_size));
    controller.set_editor_row_height_px(row_h);
    let lines = controller.pane_heights().editor_visible_lines_with_row_height(viewport.height.0, drawer, diff_toolbar, row_h).max(1);
    controller.set_viewport_metrics(lines, cols);
    let diff_layout = controller.git_log().diff_layout();
    let diff_rows =
        controller::GitLogController::visible_diff_rows(viewport.height.0, drawer, diff_layout);
    controller.git_log_mut().set_diff_viewport_rows(diff_rows);
    let term_rows = sync_terminal_geometry(&mut controller, shell, viewport, drawer, diff_toolbar);
    controller.set_terminal_visible_rows(term_rows);
    let view = controller.view_for_viewport_with_terminal_rows(
        viewport,
        drawer,
        &shell.w6.scroll,
        shell.w6.explorer_filter_open.then_some(shell.w6.active_explorer_filter()), Some(&shell.w6.explorer_scroll_anchor),
        term_rows,
    );
    let editor_selection = controller.active_view_state().selection_range();
    let find_state = &shell.w6.find_replace;
    let editor_find_matches = visible_find_matches(&controller, &view, find_state);
    let editor_active_find = (find_state.open && !find_state.query.is_empty())
        .then_some(editor_selection)
        .flatten();
    let split_secondary =
        controller.build_secondary_pane_view(viewport, drawer, diff_toolbar, &view.tabs);
    Some(EmitFrame {
        view,
        drawer,
        diff_toolbar,
        service_error,
        editor_selection,
        editor_bracket_pair: controller.matching_bracket_for_active(),
        editor_find_matches,
        editor_active_find,
        terminal_selection: controller.terminal_slot().active_selection().cloned(),
        recent_workspaces: controller.explorer_ops().recent().entries().to_vec(),
        workspace_root: controller.workspace_root_str(),
        split_secondary,
    })
}

/// Computes bounded visible Find match byte ranges for highlight projection.
fn visible_find_matches(controller: &KodeWorkbench, view: &model::WorkbenchView, find_state: &input::FindReplaceState) -> Vec<(u64, u64)> {
    if !find_state.open || find_state.query.is_empty() { return Vec::new(); }
    let (Some(first), Some(last)) = (view.editor_lines.first(), view.editor_lines.last()) else { return Vec::new(); };
    let start = controller
        .line_byte_range_for_view(first.number)
        .map_or(0, |(s, _)| s);
    let end = controller
        .line_byte_range_for_view(last.number)
        .map_or(0, |(_, e)| e);
    controller
        .visible_find_matches_with_flags(
            &find_state.query,
            find_state.option_bits(),
            (start, end),
            512,
        )
        .unwrap_or_default()
}
