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
mod model;
mod preview;
mod terminal;
mod util;

#[cfg(test)]
mod acceptance;

use std::cell::RefCell;
use std::rc::Rc;

use kode_core::WorkbenchSettings;
use kpui::prelude::{AppSetup, Application, CloseDecision, SlotWriter, ValueState};
use kpui::types::{ScopeId, WindowId};

use self::chrome::ChromeStyles;
pub(crate) use self::controller::KodeWorkbench;
use self::model::InspectSummary;
pub(crate) use self::util::current_workspace_root;

/// KPUI application facade over a controller shared with the native and headless hosts.
#[derive(Debug)]
pub(crate) struct WorkbenchApp {
    controller: Rc<RefCell<KodeWorkbench>>,
    font_size: kpui::prelude::Px,
    styles: Option<ChromeStyles>,
}

impl WorkbenchApp {
    /// Keeps the workbench on the UI thread and shares ownership with runtime inspection.
    pub(crate) fn new(
        controller: Rc<RefCell<KodeWorkbench>>,
        settings: &WorkbenchSettings,
    ) -> Self {
        Self {
            controller,
            font_size: kpui::prelude::Px(settings.font_size_px()),
            styles: None,
        }
    }
}

impl Application for WorkbenchApp {
    type State = ValueState<()>;
    type Message = ();
    type Routes = ();

    /// Starts with no duplicate product model because the shared controller owns work state.
    fn initial_state(&self) -> Self::State {
        ValueState(())
    }

    /// Registers one shared chrome palette for native and headless host frames.
    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        self.styles = Some(chrome::register_styles(setup, self.font_size)?);
        Ok(())
    }

    /// Emits a bounded semantic view snapshot from the exact controller used by automation.
    fn emit(
        &self,
        _state: &Self::State,
        _routes: &Self::Routes,
        _scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        let Some(styles) = self.styles else {
            return;
        };
        let Ok(mut controller) = self.controller.try_borrow_mut() else {
            return;
        };
        controller.poll_services();
        let _ = controller.apply_queued_actions();
        let view = controller.view();
        emit::emit_workbench(writer, styles, &view);
    }

    /// Retains a no-op framework reducer because all domain transactions use their own services.
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        reduce_noop
    }

    /// Vetoes unapproved destructive close while any workbench domain still has a blocker.
    fn on_close_requested(&mut self, _state: &mut Self::State, _window: WindowId) -> CloseDecision {
        self.controller
            .try_borrow_mut()
            .map_or(CloseDecision::Veto, |mut controller| {
                controller.resolve_close(false)
            })
    }
}

/// Keeps the framework-owned state inert while domain services perform typed state transitions.
fn reduce_noop(
    _: &mut ValueState<()>,
    _: (),
    _: &mut kpui::prelude::Tx,
) -> Result<(), kpui::kernel::ReduceError> {
    Ok(())
}

/// Builds one redacted semantic summary without creating a native window.
pub(crate) fn inspect_summary_json(root: impl AsRef<std::path::Path>) -> Result<String, String> {
    let workbench = KodeWorkbench::new(root)?;
    let summary: InspectSummary = workbench.inspect_summary();
    Ok(summary.to_json())
}
