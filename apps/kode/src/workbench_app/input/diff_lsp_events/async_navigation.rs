// @author kongweiguang
#![deny(unsafe_code)]

//! Wake-driven application of independently fenced hover and navigation responses.

use std::time::{Duration, Instant};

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
    enum Dispatch {
        LspStarted,
        LocalFallback(u64),
    }
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| crate::workbench_app::i18n::tr("dialog-lsp-controller-busy"))
        .and_then(|mut controller| {
            let offset = offset.unwrap_or_else(|| controller.active_view_state().offset);
            if kind == NavigationKind::Definition && !controller.lsp_supports_definition() {
                return Ok(Dispatch::LocalFallback(offset));
            }
            let mut slots = slots
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match controller
                .start_lsp_interaction(&mut slots, offset, generation, anchor, Some(kind))
            {
                Ok(_) => Ok(Dispatch::LspStarted),
                Err(_) if kind == NavigationKind::Definition => Ok(Dispatch::LocalFallback(offset)),
                Err(error) => Err(error),
            }
        });
    match result {
        Ok(Dispatch::LspStarted) => {
            state
                .lsp_bridge
                .begin_navigation_feedback(kind, anchor, Instant::now());
            schedule_wake(state, 305);
        }
        Ok(Dispatch::LocalFallback(resolved_offset)) => {
            let targets = resolve_local_targets(state, resolved_offset);
            let _ = apply_navigation(state, kind, resolved_offset, anchor, targets);
        }
        Err(error) => state.shell.notice = Some(error),
    }
    true
}

/// Resolves zero-LSP AST-backed definition candidates for `offset` in the active document.
fn resolve_local_targets(state: &WorkbenchState, offset: u64) -> Vec<NavigationTarget> {
    state
        .controller
        .try_borrow()
        .map(|controller| {
            crate::workbench_app::controller::lsp::local_def::resolve_for_controller(
                &controller,
                offset,
            )
        })
        .unwrap_or_default()
}

/// Spawns a short-lived background wake so delayed LSP feedback can redraw.
pub(crate) fn schedule_wake(state: &WorkbenchState, delay_ms: u64) {
    let wake = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|controller| controller.wake_handle());
    let Some(wake) = wake else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("kode-lsp-feedback".to_owned())
        .spawn(move || {
            std::thread::sleep(Duration::from_millis(delay_ms));
            wake.notify();
        });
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
    let changed = state.lsp_bridge.clear_pointer_hover_keep_navigation();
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
    let now = Instant::now();
    let feedback = state.lsp_bridge.poll_navigation_feedback(now);
    let hover_due = if let Some(trigger) = state.lsp_bridge.poll_hover_due(now) {
        begin_hover(state, trigger.key.byte_offset as u64);
        true
    } else {
        false
    };
    let triggers = super::async_aux::poll_auto_triggers(state, now);
    let breadcrumbs = crate::workbench_app::emit::statusbar::actions::breadcrumbs_outline::poll_breadcrumb_loads(state);
    let navigation = poll_interactions(state);
    let auxiliary = super::async_aux::poll(state);
    let ext_format =
        crate::workbench_app::messages::reduce_tools::format_save::poll_external_format(state);
    changed
        || feedback
        || hover_due
        || triggers
        || breadcrumbs
        || navigation
        || auxiliary
        || ext_format
}

/// Drains worker completions on a host wake and rejects stale view or pointer identities.
pub(crate) fn poll_interactions(state: &mut WorkbenchState) -> bool {
    let mut changed = false;
    if state.lsp_bridge.navigation_stream_active() && !state.lsp_bridge.peek().open {
        state.lsp_bridge.cancel_navigation_request();
        state.lsp_bridge.cancel_navigation_feedback();
        changed = true;
    }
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
            state.lsp_bridge.cancel_navigation_request();
            state.lsp_bridge.cancel_navigation_feedback();
            continue;
        }
        if completion.fence.slot == InteractionSlot::Hover
            && (completion.fence.pointer_hover_gen != state.lsp_bridge.pointer_hover_gen()
                || !hover_span_matches(state, completion.fence.symbol_offset))
        {
            continue;
        }
        match completion.value {
            Ok(InteractionValue::Hover(Some(card))) => {
                changed |= state
                    .lsp_bridge
                    .apply_pointer_hover_card(completion.fence.pointer_hover_gen, card);
            }
            Ok(InteractionValue::Hover(None)) => {}
            Ok(InteractionValue::Navigation(kind, locations)) => {
                let resolved = if kind == NavigationKind::Definition && locations.is_empty() {
                    resolve_local_targets(state, completion.fence.symbol_offset)
                } else {
                    locations
                };
                changed |= apply_navigation(
                    state,
                    kind,
                    completion.fence.symbol_offset,
                    completion.fence.anchor,
                    resolved,
                );
            }
            Ok(InteractionValue::NavigationStream(kind, locations, final_batch)) => {
                changed |= apply_navigation_stream(
                    state,
                    kind,
                    completion.fence.symbol_offset,
                    completion.fence.anchor,
                    locations,
                    final_batch,
                );
            }
            Err(QueryFailure::Failed(error))
                if completion.fence.slot == InteractionSlot::Navigation =>
            {
                state.lsp_bridge.cancel_navigation_feedback();
                state.shell.notice = Some(error);
                changed = true;
            }
            Err(_) => {}
        }
    }
}

/// Checks that an async hover fence still matches either the link or dwell target span.
fn hover_span_matches(state: &WorkbenchState, offset: u64) -> bool {
    state
        .lsp_bridge
        .pointer_hover()
        .is_some_and(|hover| hover.start == offset)
        || state
            .lsp_bridge
            .dwell_hover()
            .is_some_and(|hover| hover.start == offset)
}

/// Captures the active view's scroll line for origin restoration.
fn active_scroll_line(state: &WorkbenchState) -> u64 {
    state
        .controller
        .try_borrow()
        .map_or(0, |controller| controller.active_view_state().scroll_line)
}

/// Merges a streamed reference batch into the open picker while retaining keyboard selection.
fn merge_stream_picker(
    state: &mut WorkbenchState,
    kind: NavigationKind,
    origin: &kode_lsp::NavLocation,
    root: &str,
    anchor: Option<(i32, i32)>,
    mut locations: Vec<NavigationTarget>,
    final_batch: bool,
) -> bool {
    let title_key = match kind {
        NavigationKind::Definition => "dialog-lsp-definitions",
        NavigationKind::TypeDefinition => "dialog-lsp-type-definitions",
        NavigationKind::Implementation => "dialog-lsp-implementations",
        NavigationKind::References => "dialog-lsp-references",
    };
    let title = crate::workbench_app::i18n::tr(title_key);
    sort_targets(&mut locations, &origin.path, root);
    let first_chunk = !state.lsp_bridge.peek().open;
    if first_chunk {
        let (locs, previews) = locations
            .into_iter()
            .map(|target| (target.location, target.preview))
            .unzip();
        state
            .lsp_bridge
            .open_navigation_picker(title, locs, previews, origin.clone(), anchor);
        state.lsp_bridge.set_navigation_stream_active(!final_batch);
        return true;
    }
    let peek = state.lsp_bridge.peek_mut();
    let selected_location = peek.locations.get(peek.selected).cloned();
    let selected_before = peek.selected;
    let mut merged: Vec<NavigationTarget> = peek
        .locations
        .drain(..)
        .zip(peek.previews.drain(..))
        .map(|(location, preview)| NavigationTarget { location, preview })
        .collect();
    merged.extend(locations);
    sort_targets(&mut merged, &origin.path, root);
    let (locs, previews) = merged
        .into_iter()
        .map(|target| (target.location, target.preview))
        .unzip();
    peek.locations = locs;
    peek.previews = previews;
    peek.open = !peek.locations.is_empty();
    peek.selected = selected_location
        .and_then(|location| {
            peek.locations
                .iter()
                .position(|candidate| *candidate == location)
        })
        .or_else(|| {
            (!peek.locations.is_empty())
                .then(|| selected_before.min(peek.locations.len().saturating_sub(1)))
        })
        .unwrap_or(0);
    peek.anchor = anchor.or(peek.anchor);
    peek.title = title;
    true
}

/// Applies one progressive reference batch and clears feedback once the stream finishes.
fn apply_navigation_stream(
    state: &mut WorkbenchState,
    kind: NavigationKind,
    offset: u64,
    anchor: Option<(i32, i32)>,
    locations: Vec<NavigationTarget>,
    final_batch: bool,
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
    if !state.lsp_bridge.peek().open {
        let scroll = active_scroll_line(state);
        state
            .lsp_bridge
            .remember_origin_scroll(origin.clone(), scroll);
    }
    if final_batch {
        state.lsp_bridge.finish_navigation_feedback();
        state.lsp_bridge.set_navigation_stream_active(false);
    } else {
        state.lsp_bridge.finish_navigation_feedback();
    }
    merge_stream_picker(state, kind, &origin, &root, anchor, locations, final_batch)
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
        state.lsp_bridge.finish_navigation_feedback();
        let key = match kind {
            NavigationKind::Definition => "dialog-lsp-no-definition",
            NavigationKind::TypeDefinition => "dialog-lsp-no-type-definition",
            NavigationKind::Implementation => "dialog-lsp-no-implementation",
            NavigationKind::References => "dialog-lsp-no-references",
        };
        let text = crate::workbench_app::i18n::tr(key);
        state
            .lsp_bridge
            .show_navigation_notice(text.clone(), anchor, Instant::now());
        state.shell.notice = Some(text);
    } else if locations.len() == 1 {
        let target = locations.remove(0).location;
        let scroll = active_scroll_line(state);
        let result = state
            .controller
            .try_borrow_mut()
            .map_err(|_| crate::workbench_app::i18n::tr("dialog-lsp-controller-busy"))
            .and_then(|mut controller| {
                controller.open_lsp_location(&target)?;
                controller.center_active_cursor_in_viewport();
                Ok(controller.active_view_state().scroll_line)
            });
        state.lsp_bridge.finish_navigation_feedback();
        match result {
            Ok(next_scroll) => {
                state.shell.editor_scroll_line = next_scroll;
                let back_before = state.lsp_bridge.navigation_checkpoint().back_len();
                state
                    .lsp_bridge
                    .remember_origin_scroll(origin.clone(), scroll);
                let _ = state.lsp_bridge.record_navigation_jump(origin, target);
                // Keep the unified LIFO order strictly 1:1 with `lsp_bridge.nav`.
                if state.lsp_bridge.navigation_checkpoint().back_len() > back_before {
                    crate::workbench_app::input::tabs::nav::record_lsp_nav_source();
                }
                clear_hover(state);
            }
            Err(error) => state.shell.notice = Some(error),
        }
    } else {
        let scroll = active_scroll_line(state);
        state
            .lsp_bridge
            .remember_origin_scroll(origin.clone(), scroll);
        state.lsp_bridge.finish_navigation_feedback();
        let key = match kind {
            NavigationKind::Definition => "dialog-lsp-definitions",
            NavigationKind::TypeDefinition => "dialog-lsp-type-definitions",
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
