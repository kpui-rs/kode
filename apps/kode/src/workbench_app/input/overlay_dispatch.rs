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
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;

/// Handles wheel, `Esc`, tag-prompt typing, and Git Log refs-filter keys for the topmost overlay.
///
/// Returns `Some(handled)` when an overlay owns the event so callers never fall through to the
/// Editor/Explorer wheel routing underneath it.
pub(super) fn try_handle_topmost_overlay(
    state: &mut WorkbenchState,
    event: &PlatformEvent,
) -> Option<bool> {
    if let Some(handled) = handle_git_log_modal(state, event) {
        return Some(handled);
    }
    if let Some(handled) = handle_git_log_tag_prompt(state, event) {
        return Some(handled);
    }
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

/// Handles `KeyInput` for the inline `New Tag…` prompt before normal keyboard routing.
pub(super) fn handle_git_log_tag_prompt_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
) -> Option<bool> {
    let prompt_open = state
        .controller
        .try_borrow()
        .ok()
        .is_some_and(|c| c.git_log().tag_prompt().is_some());
    if !prompt_open {
        return None;
    }
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        match virtual_key {
            VK_ESCAPE => c.git_log_mut().cancel_tag_prompt(),
            VK_BACK => c.git_log_mut().tag_prompt_pop_char(),
            VK_RETURN => match c.git_log_mut().confirm_tag_prompt() {
                Ok(notice) | Err(notice) => state.shell.notice = Some(notice),
            },
            _ => {}
        }
    }
    Some(true)
}

/// Handles `TextInput` for the inline `New Tag…` prompt before normal text routing.
pub(super) fn handle_git_log_tag_prompt_text(state: &mut WorkbenchState, text: &str) -> bool {
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return false;
    };
    if c.git_log().tag_prompt().is_none() {
        return false;
    }
    c.git_log_mut().tag_prompt_push_text(text);
    true
}

/// Routes typing, Backspace, Enter, and `Esc` into the Reset or Reword Git Log modals.
fn handle_git_log_modal(state: &mut WorkbenchState, event: &PlatformEvent) -> Option<bool> {
    match event {
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: true,
            ..
        } => super::git_log_keys::handle_git_log_modal_key(state, *virtual_key),
        PlatformEvent::TextInput { text, .. } => {
            super::git_log_keys::handle_git_log_modal_text(state, text).then_some(true)
        }
        _ => None,
    }
}

/// Routes typing, Backspace, Enter, and `Esc` into the inline Git Log `New Tag…` prompt.
fn handle_git_log_tag_prompt(state: &mut WorkbenchState, event: &PlatformEvent) -> Option<bool> {
    match event {
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: true,
            ..
        } => handle_git_log_tag_prompt_key(state, *virtual_key),
        PlatformEvent::TextInput { text, .. } => {
            handle_git_log_tag_prompt_text(state, text).then_some(true)
        }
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

/// Returns whether any blocking modal, popup, or picker currently owns keyboard focus.
pub(super) fn has_blocking_overlay(state: &WorkbenchState) -> bool {
    let pending_close = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.pending_close_report().is_some());
    pending_close
        || state.w10.shortcuts_modal.is_open()
        || state.w10.stripe_menu.is_open()
        || state.shell.has_shell_blocking_overlay()
}

/// Counts all active blocking overlay owners across shell state, Wave 10 overlays, and close modal.
#[cfg(test)]
pub(super) fn active_blocking_owners(state: &WorkbenchState) -> usize {
    let pending_close = usize::from(
        state
            .controller
            .try_borrow()
            .is_ok_and(|c| c.pending_close_report().is_some()),
    );
    let w10_count = usize::from(state.w10.shortcuts_modal.is_open())
        + usize::from(state.w10.stripe_menu.is_open());
    pending_close + w10_count + state.shell.active_shell_blocking_count()
}

/// Dismisses every blocking overlay owner except `keep` to enforce single-owner mutual exclusion.
#[cfg(test)]
pub(super) fn dismiss_other_overlays_except(
    state: &mut WorkbenchState,
    keep: crate::workbench_app::shell_state::BlockingOverlayKind,
) {
    if state.w10.shortcuts_modal.is_open() {
        let _ = super::chrome_shortcuts::dismiss_top_w10_overlay(state);
    }
    if state.w10.stripe_menu.is_open() {
        let _ = super::chrome_shortcuts::dismiss_top_w10_overlay(state);
    }
    state.shell.dismiss_other_overlays_except(keep);
}

#[cfg(test)]
#[path = "overlay_dispatch/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "overlay_dispatch/branch_esc_tests.rs"]
mod branch_esc_tests;

#[cfg(test)]
#[path = "overlay_dispatch/stack_tests.rs"]
mod stack_tests;
