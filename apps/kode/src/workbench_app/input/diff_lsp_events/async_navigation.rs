// @author kongweiguang
#![deny(unsafe_code)]

//! Wake-driven application of independently fenced hover and navigation responses.

use crate::workbench_app::lsp::real_ops::async_navigation::{
    InteractionSlot, InteractionValue, NavigationKind, NavigationTarget, QueryFailure,
};
use crate::workbench_app::messages::WorkbenchState;

#[cfg(test)]
#[path = "async_navigation/tests.rs"]
mod tests;

/// Dispatches the requested navigation method at a pointer hit or the current caret.
pub(crate) fn begin_navigation(
    state: &mut WorkbenchState,
    kind: NavigationKind,
    offset: Option<u64>,
    anchor: Option<(i32, i32)>,
) -> bool {
    let generation = state.lsp_bridge.pointer_hover_gen();
    let slots = state.lsp_bridge.interaction_slots();
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| crate::workbench_app::i18n::tr("dialog-lsp-controller-busy"))
        .and_then(|mut controller| {
            let offset = offset.unwrap_or_else(|| controller.active_view_state().offset);
            let mut slots = slots
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            controller
                .start_lsp_interaction(&mut slots, offset, generation, anchor, Some(kind))
                .map(|_| ())
        });
    if let Err(error) = result {
        state.shell.notice = Some(error);
    }
    true
}

/// Starts the pointer hover slot without cancelling explicit navigation.
pub(crate) fn begin_hover(state: &mut WorkbenchState, offset: u64) {
    let generation = state.lsp_bridge.pointer_hover_gen();
    let slots = state.lsp_bridge.interaction_slots();
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        let mut slots = slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = controller.start_lsp_interaction(&mut slots, offset, generation, None, None);
    }
}

/// Cancels and clears the pointer slot in the same event that invalidates its geometry.
pub(crate) fn clear_hover(state: &mut WorkbenchState) -> bool {
    let changed = state.lsp_bridge.clear_pointer_hover();
    if changed {
        state
            .pending_commands
            .push(kpui::platform::PlatformCommand::SetCursor {
                window: state.window_id,
                cursor: kpui::prelude::CursorIcon::Text,
            });
    }
    changed
}

/// Drains all asynchronous work on a host wake without short-circuiting independent slots.
pub(crate) fn handle_wake(state: &mut WorkbenchState) -> bool {
    let changed = super::super::handle_async_wake(state);
    let navigation = poll_interactions(state);
    let auxiliary = super::async_aux::poll(state);
    changed || navigation || auxiliary
}

/// Drains worker completions on a host wake and rejects stale view or pointer identities.
pub(crate) fn poll_interactions(state: &mut WorkbenchState) -> bool {
    let mut changed = false;
    loop {
        let live = match state.controller.try_borrow() {
            Ok(controller) => controller.lsp_interaction_context(),
            Err(_) => return changed,
        };
        let slots = state.lsp_bridge.interaction_slots();
        let completion = slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .next();
        let Some(completion) = completion else {
            return changed;
        };
        if live.as_ref() != Some(&completion.fence.context) {
            continue;
        }
        if completion.fence.slot == InteractionSlot::Hover
            && (completion.fence.pointer_hover_gen != state.lsp_bridge.pointer_hover_gen()
                || state
                    .lsp_bridge
                    .pointer_hover()
                    .is_none_or(|hover| hover.start != completion.fence.symbol_offset))
        {
            continue;
        }
        match completion.value {
            Ok(InteractionValue::Hover(Some(body))) => {
                changed |= state
                    .lsp_bridge
                    .apply_pointer_hover(completion.fence.pointer_hover_gen, &body);
            }
            Ok(InteractionValue::Hover(None)) => {}
            Ok(InteractionValue::Navigation(kind, locations)) => {
                changed |= apply_navigation(
                    state,
                    kind,
                    completion.fence.symbol_offset,
                    completion.fence.anchor,
                    locations,
                );
            }
            Err(QueryFailure::Failed(error))
                if completion.fence.slot == InteractionSlot::Navigation =>
            {
                state.shell.notice = Some(error);
                changed = true;
            }
            Err(_) => {}
        }
    }
}

/// Applies navigation cardinality only after validating the captured document and view.
fn apply_navigation(
    state: &mut WorkbenchState,
    kind: NavigationKind,
    offset: u64,
    anchor: Option<(i32, i32)>,
    mut locations: Vec<NavigationTarget>,
) -> bool {
    let (origin, root) = match state.controller.try_borrow() {
        Ok(controller) => (
            controller.lsp_origin_at_offset(offset),
            controller.workspace_root_str(),
        ),
        Err(_) => return false,
    };
    let Some(origin) = origin else {
        return false;
    };
    sort_targets(&mut locations, &origin.path, &root);
    if locations.is_empty() {
        let key = match kind {
            NavigationKind::Definition => "dialog-lsp-no-definition",
            NavigationKind::Implementation => "dialog-lsp-no-implementation",
            NavigationKind::References => "dialog-lsp-no-references",
        };
        state.shell.notice = Some(crate::workbench_app::i18n::tr(key));
    } else if locations.len() == 1 {
        let target = locations.remove(0).location;
        let result = state
            .controller
            .try_borrow_mut()
            .map_err(|_| crate::workbench_app::i18n::tr("dialog-lsp-controller-busy"))
            .and_then(|mut controller| controller.open_lsp_location(&target));
        match result {
            Ok(()) => {
                let _ = state.lsp_bridge.record_navigation_jump(origin, target);
                clear_hover(state);
            }
            Err(error) => state.shell.notice = Some(error),
        }
    } else {
        let key = match kind {
            NavigationKind::Definition => "dialog-lsp-definitions",
            NavigationKind::Implementation => "dialog-lsp-implementations",
            NavigationKind::References => "dialog-lsp-references",
        };
        let (locations, previews) = locations
            .into_iter()
            .map(|target| (target.location, target.preview))
            .unzip();
        state.lsp_bridge.open_navigation_picker(
            crate::workbench_app::i18n::tr(key),
            locations,
            previews,
            origin,
            anchor,
        );
    }
    true
}

/// Deduplicates equivalent paths and orders same-file locations before relative paths and coordinates.
fn sort_targets(locations: &mut Vec<NavigationTarget>, origin: &str, root: &str) {
    let root = root.replace('\\', "/").trim_end_matches('/').to_owned();
    let path_key = |path: &str| {
        let normalized = path.replace('\\', "/");
        let relative = normalized
            .strip_prefix(&root)
            .and_then(|s| s.strip_prefix('/'))
            .unwrap_or(&normalized);
        if cfg!(windows) {
            relative.to_ascii_lowercase()
        } else {
            relative.to_owned()
        }
    };
    let origin_key = path_key(origin);
    locations.sort_by_cached_key(|target| {
        let loc = &target.location;
        let path = path_key(&loc.path);
        (path != origin_key, path, loc.line, loc.col)
    });
    locations.dedup_by(|a, b| {
        path_key(&a.location.path) == path_key(&b.location.path)
            && a.location.line == b.location.line
            && a.location.col == b.location.col
    });
}
