// @author kongweiguang
#![deny(unsafe_code)]

//! Unified pointer-bridge input routing and small geometry helpers.

use kpui::platform::PlatformEvent;
use kpui::prelude::{CaptureRequest, EventCtx, LocalNodeKey, NodeKey, Point, Px, Rect};

use super::WorkbenchState;
use super::editor::pointer::session;
use super::ime;
use super::pointer_bridge::PointerBridgeState;
use crate::workbench_app::shell_state::ActiveInput;

const TAB_RAIL_KEY: NodeKey = NodeKey::from_str("kode/editor/tabbar").child(1);
const VK_LSHIFT: u32 = 0xA0;
const VK_RSHIFT: u32 = 0xA1;
const VK_LCONTROL: u32 = 0xA2;
const VK_RCONTROL: u32 = 0xA3;
const VK_LMENU: u32 = 0xA4;
const VK_RMENU: u32 = 0xA5;
const VK_SHIFT: u32 = 0x10;
const VK_CONTROL: u32 = 0x11;
const VK_MENU: u32 = 0x12;

pub(super) fn handle_input_event_routed(
    state: &mut WorkbenchState,
    bridge: &mut PointerBridgeState,
    event: &PlatformEvent,
    ctx: &EventCtx<'_>,
) -> (bool, CaptureRequest) {
    if let PlatformEvent::KeyInput {
        virtual_key,
        pressed,
        ..
    } = event
    {
        match *virtual_key {
            VK_SHIFT | VK_LSHIFT | VK_RSHIFT => bridge.shift_held = *pressed,
            VK_CONTROL | VK_LCONTROL | VK_RCONTROL => bridge.ctrl_held = *pressed,
            VK_MENU | VK_LMENU | VK_RMENU => bridge.alt_held = *pressed,
            _ => {}
        }
    }
    match event {
        PlatformEvent::ImeComposition { composition, .. } => {
            ime::apply_ime_text(state, Some(&mut bridge.editor), composition);
            (true, CaptureRequest::Keep)
        }
        PlatformEvent::ImeCompositionUpdate { state: comp, .. } => {
            ime::apply_ime_update(state, Some(&mut bridge.editor), comp);
            (true, CaptureRequest::Keep)
        }
        PlatformEvent::KeyInput {
            pressed: true,
            virtual_key,
            modifiers,
            ..
        } => {
            if ime::ime_should_consume_key(state, *virtual_key, *modifiers) {
                return (false, CaptureRequest::Keep);
            }
            let target = super::routing::resolve_input_target(state);
            let editor_owned = matches!(
                target,
                super::routing::InputTarget::TextSink(ActiveInput::Editor)
            );
            if editor_owned && !state.shell.settings_open {
                let mods = kode_editor::selection_gesture::PointerGestureModifiers {
                    shift: bridge.shift_held,
                    alt: bridge.alt_held,
                };
                if let Some((rebuild, capture)) = session::intercept_editor_key(
                    state,
                    &mut bridge.editor,
                    *virtual_key,
                    *modifiers,
                    mods,
                ) {
                    let _ = ctx;
                    return (rebuild, capture);
                }
            }
            (
                super::routing::handle_platform_input(state, event),
                CaptureRequest::Keep,
            )
        }
        PlatformEvent::KeyInput { .. } | PlatformEvent::TextInput { .. } => {
            let changed = super::routing::handle_platform_input(state, event);
            if changed && !bridge.editor.secondary_carets.is_empty() {
                bridge.editor.secondary_carets = state.shell.w6.editor_extra_carets.clone();
            }
            let _ = ctx;
            (changed, CaptureRequest::Keep)
        }
        _ => (false, CaptureRequest::Keep),
    }
}

pub(super) fn rect_contains(rect: Rect<Px>, pt: Point<Px>) -> bool {
    pt.x.0 >= rect.origin.x.0
        && pt.x.0 < rect.origin.x.0 + rect.size.width.0
        && pt.y.0 >= rect.origin.y.0
        && pt.y.0 < rect.origin.y.0 + rect.size.height.0
}

/// Resolves which open tab header contains `pt` using committed layout bounds.
pub(super) fn resolve_tab_hit(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
) -> Option<u64> {
    let ids = state.controller.try_borrow().ok()?.live_tab_view_ids();
    ids.into_iter().find(|&id| {
        ctx.node_bounds(LocalNodeKey::semantic(TAB_RAIL_KEY.child(id)))
            .is_some_and(|bounds| rect_contains(bounds, pt))
    })
}

#[cfg(test)]
pub(super) fn handle_text_with_ime_for_test(
    state: &mut WorkbenchState,
    text: &str,
    _ime_composing: bool,
) -> bool {
    let event = PlatformEvent::TextInput {
        window: state.window_id,
        text: text.to_string(),
    };
    super::routing::handle_platform_input(state, &event)
}

#[cfg(test)]
pub(super) fn handle_key_event_for_test(
    state: &mut WorkbenchState,
    _bridge: &mut PointerBridgeState,
    event: &PlatformEvent,
    _virtual_key: u32,
    _modifiers: u16,
) -> bool {
    super::routing::handle_platform_input(state, event)
}

/// Collects the currently visible 1-based physical line numbers for pointer hit resolution.
pub(super) fn visible_editor_line_numbers(state: &WorkbenchState) -> Vec<u64> {
    let Ok(controller) = state.controller.try_borrow() else {
        return Vec::new();
    };
    let view_state = controller.active_view_state();
    let total = controller.active_line_count();
    let start = view_state.scroll_line.min(total.saturating_sub(1));
    let max_lines = controller.visible_lines_count().max(1);
    (start..total.min(start.saturating_add(max_lines)))
        .map(|idx| idx.saturating_add(1))
        .collect()
}
