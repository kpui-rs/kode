// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 10 event bridge: committed-bounds splitter drag, hover tooltips, and `Ctrl+K Ctrl+S`.
use super::splitters::{SplitterDragConstraints, SplitterDragState};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::chrome_layout::hydrate_layout_prefs;
use kpui::platform::{PlatformEvent, PointerButton};
use kpui::prelude::{CaptureRequest, EventCtx, LocalNodeKey, NodeKey};
use std::time::Instant;

#[path = "chrome_shortcuts_tooltip.rs"]
mod tooltip_hit;
pub(super) use self::tooltip_hit::update_hover_tooltip;
const VK_BACK: u32 = 0x08;
const VK_ESCAPE: u32 = 0x1B;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;
const VK_F: u32 = 0x46;
const VK_K: u32 = 0x4B;
const VK_S: u32 = 0x53;
const VK_0: u32 = 0x30;
const VK_OEM_PLUS: u32 = 0xBB;
const VK_OEM_MINUS: u32 = 0xBD;
const MOD_CONTROL: u16 = 2;
const MOD_SHIFT: u16 = 1;
const MOD_ALT: u16 = 4;
const WORKBENCH_KEY: NodeKey = NodeKey::from_str("kode/workbench");
const GIT_LOG_ROOT_KEY: NodeKey = NodeKey::from_str("kode/git_log/root");
const DOCK_HEADER_KEY: NodeKey = NodeKey::from_str("kode/dock/header");
const BOTTOM_HEADER_TOOLS_KEY: NodeKey = NodeKey::from_str("kode/bottom").child(2).child(5);
const DIFF_TOOLBAR_KEY: NodeKey = NodeKey::from_str("kode/diff/toolbar");

/// Builds live `SplitterDragConstraints` from committed KPUI container bounds.
pub(super) fn current_splitter_constraints(
    state: &WorkbenchState,
    ctx: Option<&EventCtx<'_>>,
) -> SplitterDragConstraints {
    let body_width = ctx
        .and_then(|c| c.node_bounds(LocalNodeKey::semantic(WORKBENCH_KEY)))
        .map_or(state.shell.viewport_width, |r| r.size.width.0);
    let workbench_height = ctx
        .and_then(|c| c.node_bounds(LocalNodeKey::semantic(WORKBENCH_KEY)))
        .map_or(state.shell.viewport_height, |r| r.size.height.0);
    let git_body_width = ctx
        .and_then(|c| c.node_bounds(LocalNodeKey::semantic(GIT_LOG_ROOT_KEY)))
        .map_or(body_width, |r| r.size.width.0);
    SplitterDragConstraints {
        body_width,
        workbench_height,
        git_body_width,
        viewport_width: state.shell.viewport_width,
        left_open: state.shell.left.open,
        right_open: state.shell.right.open,
        git_refs_visible: !state.shell.git_tree_collapsed,
        git_details_visible: true,
    }
}

/// Polls due hover tooltips without short-circuiting async wake handlers.
pub(super) fn poll_w10_idle(state: &mut WorkbenchState) -> bool {
    hydrate_layout_prefs(state);
    state.w10.tooltip.poll_due(Instant::now()).is_some()
}

/// Cancels active Wave 10 drag/tooltip/chord state on blur or capture loss without short-circuiting.
pub(super) fn cancel_w10_on_blur(state: &mut WorkbenchState) -> (bool, CaptureRequest) {
    let had_tooltip = state.w10.tooltip.active().is_some();
    state.w10.tooltip.dismiss();
    state.w10.chord_k_armed = false;
    if state.w10.splitter_drag.active_drag().is_some() {
        (true, state.w10.splitter_drag.cancel_drag())
    } else {
        (had_tooltip, CaptureRequest::Keep)
    }
}

/// Handles Wave 10 splitter drags, shortcut-modal input, `Ctrl+K Ctrl+S`, and tooltip hover.
pub(super) fn try_handle_w10_event(
    state: &mut WorkbenchState,
    ctx: Option<&EventCtx<'_>>,
    event: &PlatformEvent,
) -> Option<(bool, CaptureRequest)> {
    hydrate_layout_prefs(state);
    match event {
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: true,
            modifiers,
            ..
        } => handle_w10_key(state, *virtual_key, *modifiers),
        PlatformEvent::TextInput { text, .. } => {
            state.w10.chord_k_armed = false;
            if state.w10.shortcuts_modal.is_open() {
                handle_shortcuts_text(state, text)
            } else {
                None
            }
        }
        PlatformEvent::PointerButton { .. } | PlatformEvent::PointerMoved { .. } => {
            handle_w10_pointer(state, ctx, event)
        }
        PlatformEvent::PointerWheel { delta, .. } if state.w10.shortcuts_modal.is_open() => {
            let steps = if delta.y.0 > 0.0 {
                -3
            } else if delta.y.0 < 0.0 {
                3
            } else {
                0
            };
            let changed = steps != 0 && state.w10.shortcuts_modal.scroll_by(steps);
            Some((changed, CaptureRequest::Keep))
        }
        PlatformEvent::PointerLeft { .. } => {
            let had_tooltip = state.w10.tooltip.active().is_some();
            state.w10.tooltip.dismiss();
            had_tooltip.then_some((true, CaptureRequest::Keep))
        }
        _ => None,
    }
}

/// Dismisses the topmost Wave 10 overlay if one is active.
pub(super) fn dismiss_top_w10_overlay(state: &mut WorkbenchState) -> bool {
    if state.w10.shortcuts_modal.is_open() {
        state.w10.shortcuts_modal.close();
        return true;
    }
    if state.w10.stripe_menu.is_open() {
        state.w10.stripe_menu.close();
        return true;
    }
    false
}

pub(super) fn handle_shortcuts_text(
    state: &mut WorkbenchState,
    text: &str,
) -> Option<(bool, CaptureRequest)> {
    let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
    if filtered.is_empty() {
        return Some((false, CaptureRequest::Keep));
    }
    let mut next = state.w10.shortcuts_modal.query.clone();
    next.push_str(&filtered);
    state.w10.shortcuts_modal.set_query(next);
    Some((true, CaptureRequest::Keep))
}

fn handle_w10_pointer(
    state: &mut WorkbenchState,
    ctx: Option<&EventCtx<'_>>,
    event: &PlatformEvent,
) -> Option<(bool, CaptureRequest)> {
    match event {
        PlatformEvent::PointerButton {
            button: PointerButton::Primary,
            pressed: true,
            position,
            ..
        } => {
            state.w10.chord_k_armed = false;
            // E0-021: every primary press dismisses a visible/pending tooltip immediately,
            // even when the press lands outside a splitter hit target.
            let dismissed = state.w10.tooltip.current_target().is_some();
            state.w10.tooltip.dismiss();
            if super::has_blocking_overlay(state) {
                return dismissed.then_some((true, CaptureRequest::Keep));
            }
            let Some(event_ctx) = ctx else {
                return dismissed.then_some((true, CaptureRequest::Keep));
            };
            let Some(id) = SplitterDragState::hit_test_committed(*position, event_ctx) else {
                return dismissed.then_some((true, CaptureRequest::Keep));
            };
            let cap = state
                .w10
                .splitter_drag
                .begin_drag(id, *position, state.w10.layout_prefs);
            Some((true, cap))
        }
        PlatformEvent::PointerMoved { position, .. } => {
            if state.w10.splitter_drag.active_drag().is_some() {
                let constraints = current_splitter_constraints(state, ctx);
                let changed = state
                    .w10
                    .splitter_drag
                    .update_drag_with_constraints(*position, &constraints, &state.w10.layout_prefs)
                    .map(|updated| state.w10.layout_prefs = updated)
                    .is_some();
                return Some((changed, CaptureRequest::Keep));
            }
            let dismissed = update_hover_tooltip(state, ctx, *position);
            dismissed.then_some((true, CaptureRequest::Keep))
        }
        PlatformEvent::PointerButton {
            button: PointerButton::Primary,
            pressed: false,
            ..
        } if state.w10.splitter_drag.active_drag().is_some() => {
            let (cap, committed) = state.w10.splitter_drag.end_drag();
            if let Some(prefs) = committed
                && let Err(err) = prefs.save_to_settings_state(&mut state.shell.settings)
            {
                state.shell.notice = Some(err);
            }
            Some((true, cap))
        }
        _ => None,
    }
}

pub(super) fn handle_w10_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<(bool, CaptureRequest)> {
    if state.shell.w6.floating_picker.recorder.active {
        return None;
    }
    let exact = modifiers & (MOD_CONTROL | MOD_SHIFT | MOD_ALT);
    if state.w10.shortcuts_modal.is_open() {
        state.w10.chord_k_armed = false;
        return Some((
            handle_shortcuts_modal_key(state, virtual_key),
            CaptureRequest::Keep,
        ));
    }
    if state.w10.stripe_menu.is_open() && virtual_key == VK_ESCAPE {
        state.w10.chord_k_armed = false;
        state.w10.stripe_menu.close();
        return Some((true, CaptureRequest::Keep));
    }
    if super::workbench_shortcuts::handle_settings_chord(state, virtual_key, modifiers) {
        return Some((true, CaptureRequest::Keep));
    }
    if handle_shift_alt_format_shortcut(state, virtual_key, modifiers, exact) {
        return Some((true, CaptureRequest::Keep));
    }
    if state.w10.chord_k_armed {
        state.w10.chord_k_armed = false;
        if virtual_key == VK_S && exact == MOD_CONTROL {
            state.shell.suppress_ctrl_char = Some('s');
            state.shell.close_popup();
            state.shell.settings_open = false;
            state.w10.tooltip.dismiss();
            state.w10.shortcuts_modal.open();
            return Some((true, CaptureRequest::Keep));
        }
    }
    if virtual_key == VK_K && exact == MOD_CONTROL && !super::has_blocking_overlay(state) {
        state.w10.chord_k_armed = true;
    }
    if exact == MOD_CONTROL && !super::has_blocking_overlay(state) {
        let action = match virtual_key {
            VK_OEM_PLUS => Some(crate::workbench_app::window_domain::UiZoomAction::ZoomIn),
            VK_OEM_MINUS => Some(crate::workbench_app::window_domain::UiZoomAction::ZoomOut),
            VK_0 => Some(crate::workbench_app::window_domain::UiZoomAction::Reset),
            _ => None,
        };
        if let Some(zoom_action) = action {
            apply_global_ui_zoom(state, zoom_action);
            return Some((true, CaptureRequest::Keep));
        }
    }
    None
}

/// Dispatches `Shift+Alt+F` globally for the active editable document even while the Explorer
/// tree holds keyboard focus (for example after single-clicking a file row or blank editor tail).
fn handle_shift_alt_format_shortcut(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
    exact: u16,
) -> bool {
    if virtual_key != VK_F
        || exact != (MOD_SHIFT | MOD_ALT)
        || (modifiers & 8) != 0
        || super::has_blocking_overlay(state)
        || state.shell.active_input != crate::workbench_app::shell_state::ActiveInput::Editor
    {
        return false;
    }
    let has_editable_doc = state.controller.try_borrow().is_ok_and(|c| {
        c.active_document_snapshot().is_some()
            && !c.is_diff_toolbar_active()
            && !c.has_preview_snapshot()
    });
    if !has_editable_doc {
        return false;
    }
    crate::workbench_app::messages::reduce_tools::format_save::format_selection_or_document(state)
}

/// Applies `Ctrl+=` / `Ctrl+-` / `Ctrl+0` global UI zoom without cumulative rounding drift.
fn apply_global_ui_zoom(
    state: &mut WorkbenchState,
    action: crate::workbench_app::window_domain::UiZoomAction,
) {
    use crate::workbench_app::window_domain::{UI_ZOOM_DEFAULT_PCT, apply_ui_zoom, ui_zoom_factor};
    let cur = state.shell.w6.ui_zoom_pct.unwrap_or(UI_ZOOM_DEFAULT_PCT);
    let base = *state
        .shell
        .w6
        .base_font_size
        .get_or_insert(state.shell.settings.font_size);
    let next = apply_ui_zoom(cur, action);
    state.shell.w6.ui_zoom_pct = (next != UI_ZOOM_DEFAULT_PCT).then_some(next);
    if next == UI_ZOOM_DEFAULT_PCT {
        state.shell.w6.base_font_size = None;
        state.shell.settings.font_size = base;
    } else {
        let scaled = (f32::from(base) * ui_zoom_factor(next))
            .round()
            .clamp(9.0, 28.0);
        state.shell.settings.font_size = scaled as u8;
    }
    state.shell.suppress_ctrl_char = Some(match action {
        crate::workbench_app::window_domain::UiZoomAction::ZoomIn => '=',
        crate::workbench_app::window_domain::UiZoomAction::ZoomOut => '-',
        crate::workbench_app::window_domain::UiZoomAction::Reset => '0',
    });
    state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
        "common-ui-zoom",
        &[("pct", kode_core::i18n::ArgValue::Int(i64::from(next)))],
    ));
}

pub(super) fn handle_shortcuts_modal_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        VK_ESCAPE => {
            state.w10.shortcuts_modal.close();
            true
        }
        VK_UP => state.w10.shortcuts_modal.scroll_by(-1),
        VK_DOWN => state.w10.shortcuts_modal.scroll_by(1),
        VK_PRIOR => state.w10.shortcuts_modal.scroll_by(-8),
        VK_NEXT => state.w10.shortcuts_modal.scroll_by(8),
        VK_BACK => {
            let mut next = state.w10.shortcuts_modal.query.clone();
            let popped = next.pop().is_some();
            if popped {
                state.w10.shortcuts_modal.set_query(next);
            }
            popped
        }
        _ => false,
    }
}

#[cfg(test)]
#[path = "chrome_shortcuts_tests.rs"]
mod tests;
