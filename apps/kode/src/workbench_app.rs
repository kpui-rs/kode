// @author kongweiguang

#![deny(unsafe_code)]

//! Shared Kode product composition for native windows and headless acceptance.

mod chrome;
mod commands;
mod controller;
mod editor;
mod emit;
mod git;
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
use kpui::prelude::{
    AppSetup, Application, CloseDecision, Px, Size, SlotWriter, ValueState, WindowId,
};
use kpui::types::ScopeId;

use self::chrome::ThemeStyleSets;
pub(crate) use self::controller::KodeWorkbench;
use self::emit::RenderContext;
use self::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState, reduce_workbench};
use self::model::InspectSummary;
use self::shell_state::DrawerMode;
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
        ValueState(WorkbenchState::new(
            Rc::clone(&self.controller),
            self.window_id,
        ))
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
        let drawer = state.0.shell.drawer_mode(viewport.height.0);
        let view = {
            let Ok(mut controller) = self.controller.try_borrow_mut() else {
                return;
            };
            controller.poll_services();
            let _ = controller.apply_queued_actions();
            if viewport.width.0 == 1440.0
                && viewport.height.0 == 900.0
                && drawer == DrawerMode::Hidden
            {
                controller.view()
            } else {
                controller.view_for_viewport(viewport, drawer)
            }
        };
        let context = RenderContext {
            styles: style_sets.get(state.0.shell.theme),
            routes,
            view: &view,
            shell: &state.0.shell,
            paths: state.0.paths.as_ref(),
            viewport,
            drawer,
            tab_spaces: self.tab_spaces,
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
}

/// Builds one redacted semantic summary without creating a native window.
pub(crate) fn inspect_summary_json(root: impl AsRef<std::path::Path>) -> Result<String, String> {
    let workbench = KodeWorkbench::new(root)?;
    let summary: InspectSummary = workbench.inspect_summary();
    Ok(summary.to_json())
}
