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
pub(crate) mod geometry;
mod git;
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
mod region_emit;
pub(crate) mod region_frame;
pub(crate) mod regions;
pub(crate) mod services;
pub(crate) mod shell_state;
pub(crate) mod startup_view;
mod syntax;
pub(crate) mod tabs_state;
pub(crate) mod telemetry;
mod terminal;
mod terminal_geometry;
pub(crate) mod theme;
mod toast_wake;
pub(crate) mod typography;
mod util;
pub(crate) mod window_domain;

pub(crate) use self::terminal_geometry::sync_terminal_geometry_for_state;

#[cfg(test)]
mod acceptance;
#[cfg(test)]
mod d6_mount_regions_tests;
#[cfg(test)]
mod deferred_close_tests;
#[cfg(test)]
pub(crate) mod f1_single_editor_tests;
#[cfg(test)]
mod stack_size_tests;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kode_core::WorkbenchSettings;
use kpui::platform::{PlatformCommand, PlatformEvent};
use kpui::prelude::{
    AppSetup, Application, CaptureRequest, CloseDecision, EventCtx, Px, Rect, RegionId,
    ScaleFactor, Size, SlotWriter, ValueState, WindowId,
};
use kpui::style::Palette;
use kpui::types::ScopeId;

use self::chrome::ThemeStyleSets;
pub(crate) use self::controller::KodeWorkbench;
use self::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState, reduce_workbench};
use self::region_frame::{WorkbenchGeometryKey, sync_workbench_geometry};
use self::regions::{REGION_ROOT, RegionEmitCounters, RegionScopes};
use self::shell_state::DrawerMode;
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
    last_geometry_key: Option<WorkbenchGeometryKey>,
    last_window_title: Option<String>,
    last_window_backdrop: Option<window_domain::WindowBackdropMode>,
    pointer: input::PointerBridgeState,
    last_ime_area: Option<Rect<Px>>,
    pending_capture: CaptureRequest,
    clock_origin: std::time::Instant,
    backend_bridge: Option<crate::fixture::host::BackendBridge>,
    toast_wake_deadline: Cell<Option<u64>>,
    deferred_close_requested: AtomicBool,
    region_scopes: Rc<Cell<Option<RegionScopes>>>,
    emit_counters: Arc<RegionEmitCounters>,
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
            last_geometry_key: None,
            last_window_title: None,
            last_window_backdrop: None,
            pointer: input::PointerBridgeState::new(),
            last_ime_area: None,
            pending_capture: CaptureRequest::Keep,
            clock_origin: std::time::Instant::now(),
            backend_bridge: None,
            toast_wake_deadline: Cell::new(None),
            deferred_close_requested: AtomicBool::new(false),
            region_scopes: Rc::new(Cell::new(None)),
            emit_counters: Arc::new(RegionEmitCounters::default()),
        }
    }

    /// Supplies the shared `RegionScopes` cell and emit counters before frame 0.
    pub(crate) fn with_regions(
        mut self,
        scopes: Rc<Cell<Option<RegionScopes>>>,
        emit_counters: Arc<RegionEmitCounters>,
    ) -> Self {
        self.region_scopes = scopes;
        self.emit_counters = emit_counters;
        self
    }

    /// Resolves a committed `ScopeId` back to its logical `RegionId`, defaulting to `REGION_ROOT`.
    fn region_of(&self, scope: ScopeId) -> RegionId {
        self.region_scopes
            .get()
            .and_then(|scopes| scopes.region_of(scope))
            .unwrap_or(REGION_ROOT)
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
            controller
                .auto_load_restored_git_log(state.shell.bottom.active == shell_state::PanelId::Git);
            let _ = sync_workbench_geometry(&mut controller, &state.shell, viewport);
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

    /// Emits strictly the single region owning `scope` using an immutable controller borrow.
    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        let Some(style_sets) = &self.styles else {
            return;
        };
        let region = self.region_of(scope);
        self.emit_counters.record(region);
        let Ok(controller) = self.controller.try_borrow() else {
            return;
        };
        let backend_notice = self
            .backend_bridge
            .as_ref()
            .and_then(crate::fixture::host::BackendBridge::active_notice);
        let viewport = if state.0.shell.viewport_width > 0.0 && state.0.shell.viewport_height > 0.0
        {
            Size::new(
                Px(state.0.shell.viewport_width),
                Px(state.0.shell.viewport_height),
            )
        } else {
            self.viewport.get()
        };
        let inputs = region_emit::EmitInputs {
            controller: &controller,
            state: &state.0,
            routes,
            style_sets,
            viewport,
            backend_notice: backend_notice.as_deref(),
            scopes: self.region_scopes.get(),
        };
        region_emit::emit_region(writer, region, &inputs);
    }

    /// Dispatches real native actions through the typed workbench reducer.
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        reduce_workbench
    }

    /// Vetoes unapproved destructive close while retaining the complete native prompt report.
    ///
    /// On transient `controller` borrow contention, queues `deferred_close_requested` so the
    /// close request is retried on the next frame/dispatch tick instead of being silently dropped.
    fn on_close_requested(&mut self, state: &mut Self::State, window: WindowId) -> CloseDecision {
        state.0.window_id = window;
        self.window_id = window;
        let Ok(mut c) = state.0.controller.try_borrow_mut() else {
            self.deferred_close_requested.store(true, Ordering::Release);
            return CloseDecision::Veto;
        };
        self.deferred_close_requested.store(false, Ordering::Release);
        let decision = c.resolve_close(false);
        if matches!(decision, CloseDecision::Allow) {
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
        let (drawer, diff_toolbar, diff_layout) =
            if let Ok(mut controller) = state.0.controller.try_borrow_mut() {
                let (drawer, diff_toolbar, _) = sync_workbench_geometry(&mut controller, &state.0.shell, viewport);
                (drawer, diff_toolbar, controller.git_log().diff_layout())
            } else {
                (state.0.shell.drawer_mode_with_diff(viewport.height.0, false), false, kode_git::DiffViewLayout::default())
            };
        state.0.shell.reconcile_active_input_with_diff(diff_toolbar);
        self.last_geometry_key = Some(WorkbenchGeometryKey::capture(&state.0.shell, viewport, diff_toolbar, diff_layout));
        let compact = viewport.width.0 < 680.0;
        let scale_bits = (scale_factor.value() * 100.0).round().max(0.0) as u32;
        let next_key = (viewport.width.0.round() as i32, viewport.height.0.round() as i32, scale_bits, drawer, compact);
        let changed = self.last_viewport_key != Some(next_key);
        self.last_viewport_key = Some(next_key);
        changed
    }

    /// Publishes the active built-in or plugin custom palette so `run_until_close` switches themes live.
    fn desired_palette(&self, state: &Self::State) -> Option<Palette> {
        if let Some(bridge) = &self.backend_bridge {
            bridge.set_desired(state.0.shell.settings.v5.render_backend_preference());
        }
        if let Ok(controller) = self.controller.try_borrow() {
            return Some(theme::active_palette_for_state(&controller, &state.0));
        }
        Some(theme::palette_for_preset(
            crate::theme::KodeThemeId::from_id(&state.0.shell.settings.v5.selected_theme_id)
                .unwrap_or_else(|| state.0.shell.theme.preset()),
        ))
    }

    /// Publishes the live UI zoom factor so Apply/OK zooms the running native window immediately.
    fn desired_user_zoom(&self, state: &Self::State) -> Option<f64> {
        Some(f64::from(state.0.shell.settings.v5.ui_scale_pct) / 100.0)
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
        let before = messages::impact::ImpactSnapshot::capture(&state.0);
        let recovered = self
            .backend_bridge
            .as_ref()
            .is_some_and(|bridge| bridge.recovery().apply(&mut state.0));
        let notice = self
            .backend_bridge
            .as_ref()
            .and_then(|bridge| bridge.take_pending_notice());
        if let Some(text) = notice.as_deref() {
            state
                .0
                .shell
                .notifications
                .bridge_legacy_notice(Some(text), messages::feedback::current_epoch_ms());
        }
        let reset = matches!(
            event,
            PlatformEvent::WakeRequested | PlatformEvent::IdleTimeout
        );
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
        if self.pointer.editor.secondary_carets != state.0.shell.w6.editor_extra_carets {
            self.pointer.editor.secondary_carets = state.0.shell.w6.editor_extra_carets.clone();
        }
        let viewport = self.viewport.get();
        let (heights_changed, diff_toolbar) =
            state
                .0
                .controller
                .try_borrow_mut()
                .map_or((false, false), |mut c| {
                    let changed = c.sync_pane_heights_from_ctx(ctx);
                    let diff = c.is_diff_toolbar_active();
                    let diff_layout = c.git_log().diff_layout();
                    let next_key =
                        WorkbenchGeometryKey::capture(&state.0.shell, viewport, diff, diff_layout);
                    if changed || self.last_geometry_key != Some(next_key) {
                        let _ = sync_workbench_geometry(&mut c, &state.0.shell, viewport);
                        self.last_geometry_key = Some(next_key);
                    }
                    (changed, diff)
                });
        let _ = diff_toolbar;
        self.pending_capture = capture;
        let rename_applied = input::tabs::poll_pending_tab_rename(&mut state.0);
        let commit_applied = controller::git_commit::apply_pending_commit(&mut state.0);
        if let Some(bridge) = &self.backend_bridge {
            bridge.recovery().capture_popup(state.0.shell.open_popup);
        }
        toast_wake::arm_toast_expiry_wake(self.window_id, &state.0, &self.toast_wake_deadline);
        let after = messages::impact::ImpactSnapshot::capture(&state.0);
        input::invalidation::classify_platform_invalidation(
            event,
            &before,
            &after,
            input::invalidation::EventInvalidationExtras {
                rebuild: rebuild || rename_applied,
                heights_changed,
                recovered,
                notice_arrived: notice.is_some(),
                toast_expired: expired,
                commit_applied,
            },
        )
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
        state
            .0
            .controller
            .try_borrow_mut()
            .map_or_else(|_| Vec::new(), |mut c| c.drain_preview_image_updates())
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
            window_domain::sync_window_backdrop(
                &mut self.last_window_backdrop,
                &state.0.shell.settings.v5.window_backdrop,
                window,
                &mut commands,
            );
        }
        if let Some(bridge) = &self.backend_bridge {
            bridge.recovery().capture_popup(state.0.shell.open_popup);
        }
        if self.deferred_close_requested.load(Ordering::Acquire) {
            let _ = self.drain_deferred_close(state, window);
            if self.deferred_close_requested.load(Ordering::Acquire) && window.is_defined() {
                commands.push(PlatformCommand::RequestRedraw { window });
            }
        }
        toast_wake::arm_toast_expiry_wake(self.window_id, &state.0, &self.toast_wake_deadline);
        commands
    }
}

impl WorkbenchApp {
    /// Retries a close request deferred due to transient `controller` borrow contention.
    pub(crate) fn drain_deferred_close(&mut self, state: &mut ValueState<WorkbenchState>, window: WindowId) -> CloseDecision {
        if !self.deferred_close_requested.load(Ordering::Acquire) { return CloseDecision::Veto; }
        let Ok(mut c) = state.0.controller.try_borrow_mut() else { return CloseDecision::Veto; };
        self.deferred_close_requested.store(false, Ordering::Release);
        state.0.window_id = window;
        self.window_id = window;
        let decision = c.resolve_close(false);
        if matches!(decision, CloseDecision::Allow) { c.save_default_session(&state.0.shell, &state.0.w10); }
        decision
    }

    #[cfg(test)]
    pub(crate) fn has_deferred_close(&self) -> bool { self.deferred_close_requested.load(Ordering::Acquire) }
}
