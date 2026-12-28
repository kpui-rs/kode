// @author kongweiguang
#![deny(unsafe_code)]

//! Authoritative topmost-overlay resolver that isolates wheel and dismissal events.

#[path = "overlay_dispatch/dismiss.rs"]
mod dismiss;
#[path = "overlay_dispatch/resolve.rs"]
mod resolve;
#[path = "overlay_dispatch/scroll.rs"]
mod scroll;

use kpui::platform::PlatformEvent;

use crate::workbench_app::messages::WorkbenchState;

pub(crate) use self::dismiss::dismiss_overlay;
pub(crate) use self::resolve::{TopmostOverlay, resolve_topmost};

const VK_BACK: u32 = 0x08;
const VK_ESCAPE: u32 = 0x1B;

/// Handles wheel, `Esc`, and Git Log refs-filter keys for the current topmost overlay.
///
/// Returns `Some(handled)` when an overlay owns the event so callers never fall through to the
/// Editor/Explorer wheel routing underneath it.
pub(super) fn try_handle_topmost_overlay(
    state: &mut WorkbenchState,
    event: &PlatformEvent,
) -> Option<bool> {
    if let Some(overlay) = resolve_topmost(state) {
        return dispatch_overlay_event(state, overlay, event);
    }
    handle_git_log_refs_filter(state, event)
}

/// Dispatches one event to the owning overlay, or `None` to keep the normal routing alive.
fn dispatch_overlay_event(
    state: &mut WorkbenchState,
    overlay: TopmostOverlay,
    event: &PlatformEvent,
) -> Option<bool> {
    match event {
        PlatformEvent::PointerWheel { delta, .. } => {
            Some(scroll::dispatch_wheel(state, overlay, delta.y.0))
        }
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: true,
            ..
        } => dispatch_overlay_key(state, overlay, *virtual_key),
        _ => None,
    }
}

/// Routes a key-down event into the topmost overlay without stealing its normal editors.
fn dispatch_overlay_key(
    state: &mut WorkbenchState,
    overlay: TopmostOverlay,
    virtual_key: u32,
) -> Option<bool> {
    if virtual_key == VK_ESCAPE {
        return Some(dismiss_overlay(state, overlay));
    }
    match overlay {
        // Blocking modals own keyboard focus completely so nothing reaches the Editor below.
        TopmostOverlay::CloseConfirm | TopmostOverlay::PluginConsent => Some(false),
        _ => None,
    }
}

/// Routes typing, Backspace, and `Esc` into the focused Git Log refs filter when active.
fn handle_git_log_refs_filter(state: &mut WorkbenchState, event: &PlatformEvent) -> Option<bool> {
    if !state.shell.w6.git_log_refs_filter_focused {
        return None;
    }
    match event {
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: true,
            ..
        } => {
            match *virtual_key {
                VK_ESCAPE => state.shell.w6.close_git_log_refs_filter(),
                VK_BACK => {
                    state.shell.w6.git_log_refs_filter.pop();
                }
                _ => {}
            }
            Some(true)
        }
        PlatformEvent::TextInput { text, .. } => {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if !filtered.is_empty() {
                state.shell.w6.git_log_refs_filter.push_str(&filtered);
            }
            Some(true)
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "overlay_dispatch/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "overlay_dispatch/branch_esc_tests.rs"]
mod branch_esc_tests;
