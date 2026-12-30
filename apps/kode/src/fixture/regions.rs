// @author kongweiguang
#![deny(unsafe_code)]

//! Eight-region scope mounting, palette-guarded dispatch, and test inspection helpers.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use kpui::prelude::{AppRuntime, ScopeId};
use kpui::style::Palette;

use super::host::{HitTestHostExt, WorkbenchHost};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::regions::{
    ALL_REGION_TOPICS, REGION_BOTTOM, REGION_EDITOR, REGION_LEFT, REGION_OVERLAY, REGION_RIGHT,
    REGION_ROOT, REGION_STATUS, REGION_TOPBAR, RegionEmitCounters, RegionScopes, TOPIC_ALL,
};
use crate::workbench_app::{KodeWorkbench, WorkbenchApp};

/// Holds the concrete runtime, mounted scopes, emit counters, and controller handle.
pub(crate) struct WorkbenchSession<H: HitTestHostExt> {
    pub(crate) runtime: AppRuntime<WorkbenchApp, WorkbenchHost<H>>,
    pub(crate) scope: ScopeId,
    pub(crate) scopes: RegionScopes,
    #[cfg_attr(not(test), allow(dead_code, reason = "Exposed for test inspection and timing harnesses"))]
    pub(crate) emit_counters: Arc<RegionEmitCounters>,
    pub(crate) controller: Rc<RefCell<KodeWorkbench>>,
    pub(super) last_palette: Option<Palette>,
}

impl<H: HitTestHostExt> WorkbenchSession<H> {
    /// Dispatches a typed action and synchronizes the active v7 runtime palette only on change.
    pub(crate) fn dispatch_message(&mut self, message: WorkbenchMsg) -> Result<(), String> {
        self.runtime
            .dispatch_message(message)
            .map_err(|error| format!("workbench message dispatch failed: {error}"))?;
        self.sync_palette()
    }

    /// Activates one committed native slot inside the root scope and syncs palette if changed.
    #[allow(dead_code, reason = "Used by tests and host automation activating root slots")]
    pub(crate) fn activate(&mut self, slot_index: usize) -> Result<(), String> {
        let scope = self.scope;
        self.activate_in(scope, slot_index)
    }

    /// Activates one committed native slot inside an explicit region scope.
    pub(crate) fn activate_in(&mut self, scope: ScopeId, slot_index: usize) -> Result<(), String> {
        self.runtime
            .activate(scope, slot_index)
            .map_err(|error| format!("workbench slot activation failed: {error}"))?;
        self.sync_palette()
    }

    /// Builds frame 0 once across all eight mounted scopes.
    pub(crate) fn build_initial_frame(&mut self) -> Result<(), String> {
        let palette = self.current_palette()?;
        self.runtime.set_palette(palette.clone());
        self.last_palette = Some(palette);
        self.runtime
            .rebuild_frame()
            .map(|_| ())
            .map_err(|error| format!("workbench first frame failed: {error}"))
    }

    /// Applies the active theme palette and user zoom, rebuilding only when changed.
    pub(crate) fn sync_palette(&mut self) -> Result<(), String> {
        let zoom_changed = self.sync_user_zoom()?;
        let palette = self.current_palette()?;
        if !zoom_changed && self.last_palette.as_ref() == Some(&palette) {
            return Ok(());
        }
        self.runtime.set_palette(palette.clone());
        self.last_palette = Some(palette);
        self.runtime
            .rebuild_frame()
            .map_err(|error| format!("workbench palette frame failed: {error}"))?;
        Ok(())
    }

    /// Synchronizes `workbench.uiScale` with `kpui::AppRuntime::set_user_zoom`.
    pub(crate) fn sync_user_zoom(&mut self) -> Result<bool, String> {
        let target = {
            let st = self
                .runtime
                .state()
                .map_err(|error| format!("workbench state read failed: {error}"))?;
            f64::from(st.0.shell.settings.v5.ui_scale_pct) / 100.0
        };
        if (self.runtime.user_zoom() - target).abs() < 1e-6 {
            return Ok(false);
        }
        self.runtime.set_user_zoom(target);
        Ok(true)
    }

    fn current_palette(&self) -> Result<Palette, String> {
        let st = self
            .runtime
            .state()
            .map_err(|error| format!("workbench state read failed: {error}"))?;
        let controller = self
            .controller
            .try_borrow()
            .map_err(|error| format!("controller busy during palette read: {error}"))?;
        Ok(crate::workbench_app::theme::active_palette_for_state(
            &controller,
            &st.0,
        ))
    }

    /// Finds the first committed slot matching `key` across all eight mounted scopes.
    #[cfg(test)]
    pub(crate) fn find_slot_across_scopes(
        &self,
        key: kpui::prelude::NodeKey,
    ) -> Option<(ScopeId, usize, kpui::prelude::Slot)> {
        for scope in self.scopes.all() {
            if let Some(slots) = self.runtime.kernel().committed_scope_slots(scope)
                && let Some(idx) = slots.iter().position(|slot| slot.key == key)
            {
                return Some((scope, idx, slots[idx]));
            }
        }
        None
    }
}

/// Creates, binds, and subscribes all eight stable workbench region scopes.
pub(super) fn create_and_subscribe_region_scopes<H: HitTestHostExt>(
    runtime: &mut AppRuntime<WorkbenchApp, WorkbenchHost<H>>,
) -> Result<RegionScopes, String> {
    let mut next = || {
        runtime
            .create_scope()
            .map_err(|error| format!("workbench region scope failed: {error}"))
    };
    let scopes = RegionScopes {
        root: next()?,
        topbar: next()?,
        left: next()?,
        editor: next()?,
        bottom: next()?,
        right: next()?,
        status: next()?,
        overlay: next()?,
    };
    for (region, scope) in [
        (REGION_ROOT, scopes.root),
        (REGION_TOPBAR, scopes.topbar),
        (REGION_LEFT, scopes.left),
        (REGION_EDITOR, scopes.editor),
        (REGION_BOTTOM, scopes.bottom),
        (REGION_RIGHT, scopes.right),
        (REGION_STATUS, scopes.status),
        (REGION_OVERLAY, scopes.overlay),
    ] {
        runtime
            .bind_region(region, scope)
            .map_err(|error| format!("workbench bind_region failed: {error}"))?;
    }
    for (region, topic) in ALL_REGION_TOPICS {
        runtime
            .subscribe_region(region, &[topic, TOPIC_ALL])
            .map_err(|error| format!("workbench subscribe_region failed: {error}"))?;
    }
    Ok(scopes)
}
