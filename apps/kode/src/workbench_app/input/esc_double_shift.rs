// @author kongweiguang
#![deny(unsafe_code)]

//! Live `DoubleShiftDetector` and 8-layer `Esc` priority hook wired into `input.rs`.

use std::time::{SystemTime, UNIX_EPOCH};

use super::dialog_events;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::picker::{EscContext, EscLayer, resolve_esc_target};
use crate::workbench_app::quick_open::QuickOpenMode;
use crate::workbench_app::shell_state::ActiveInput;

/// Win32 virtual key codes for generic, left, and right Shift keys.
const VK_SHIFT: u32 = 0x10;
const VK_LSHIFT: u32 = 0xA0;
const VK_RSHIFT: u32 = 0xA1;

/// Returns `true` when `virtual_key` identifies a Shift modifier key.
#[must_use]
pub(super) const fn is_shift_vk(virtual_key: u32) -> bool {
    matches!(virtual_key, VK_SHIFT | VK_LSHIFT | VK_RSHIFT)
}

/// Returns a millisecond timestamp for `DoubleShiftDetector` gap enforcement.
#[must_use]
pub(super) fn event_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Feeds Shift key-down/up through `DoubleShiftDetector`, opening Quick Open on clean double tap.
///
/// Strictly suppressed during active IME composition, interleaved key/mouse events, or >400ms gaps.
pub(crate) fn handle_shift_key_event(
    state: &mut WorkbenchState,
    virtual_key: u32,
    pressed: bool,
    now_ms: u64,
) -> bool {
    if !is_shift_vk(virtual_key) {
        if pressed {
            state.shell.w6.double_shift.on_other_key_or_mouse();
        }
        return false;
    }
    let composing = state.ime_composing;
    if pressed {
        state.shell.w6.double_shift.on_shift_down(now_ms, composing);
        return false;
    }
    if state.shell.w6.double_shift.on_shift_up(now_ms, composing)
        && !super::has_blocking_overlay(state)
    {
        crate::workbench_app::messages::search_quick_open::open_quick_open(
            state,
            QuickOpenMode::All,
        );
        return true;
    }
    false
}

/// Cancels any pending `DoubleShift` tap sequence on pointer or focus blur activity.
pub(super) fn note_non_shift_activity(state: &mut WorkbenchState) {
    state.shell.w6.double_shift.on_other_key_or_mouse();
}

/// Builds an `EscContext` snapshot matching the current live `WorkbenchState`.
#[must_use]
pub(super) fn current_esc_context(state: &WorkbenchState) -> EscContext {
    let menu_modal_or_tooltip_open = state.shell.settings_open
        || state.shell.open_popup.is_some()
        || state.shell.overflow_zone.is_some()
        || state.shell.new_entry_prompt.is_some()
        || state.shell.w6.tab_menu.is_open()
        || state.shell.w6.explorer_menu_target.is_some()
        || state.shell.w6.explorer_rename_prompt.is_some()
        || state.shell.w6.explorer_trash_confirm.is_some()
        || state.w10.shortcuts_modal.is_open()
        || state.w10.stripe_menu.is_open()
        || state
            .controller
            .try_borrow()
            .is_ok_and(|c| c.pending_close_report().is_some());
    let find_or_ex_open = state.shell.w6.find_open
        || state.shell.w6.find_replace.open
        || state.shell.w6.find_in_files_open;
    let active_tool_window_focused = state.shell.active_input != ActiveInput::Editor;
    let vim_insert_mode = state.controller.try_borrow().is_ok_and(|c| {
        c.editor_composition().vim_enabled() && c.editor_composition().vim_badge_label() == Some("INSERT")
    });
    EscContext {
        ime_composing: state.ime_composing,
        recording_key_chord: state.shell.w6.floating_picker.recorder.active,
        menu_modal_or_tooltip_open,
        picker_open: state.shell.w6.quick_open.open || state.shell.w6.floating_picker.open,
        find_or_ex_open,
        has_multi_cursors: state.shell.w6.multi_cursor_count > 1,
        vim_insert_mode,
        active_tool_window_focused,
    }
}

/// Dispatches `Esc` through the frozen 8-layer priority stack (`kode/10` section 4.4).
pub(crate) fn dispatch_esc_priority(state: &mut WorkbenchState) -> bool {
    let ctx = current_esc_context(state);
    match resolve_esc_target(&ctx) {
        Some(EscLayer::Ime) => false,
        Some(EscLayer::KeyChordRecorder) => {
            state.shell.w6.floating_picker.recorder.active = false;
            true
        }
        Some(EscLayer::ActiveOverlay | EscLayer::Picker) => dialog_events::dismiss_overlays(state),
        Some(EscLayer::FindOrEx) => {
            state.shell.w6.find_replace.close();
            state.shell.w6.close_find();
            state.shell.w6.find_in_files_open = false;
            state.shell.active_input = ActiveInput::Editor;
            true
        }
        Some(EscLayer::MultiCursor) => {
            state.shell.w6.multi_cursor_count = 1;
            state.shell.w6.editor_extra_carets.clear();
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                let offset = c.active_view_state().offset;
                c.select_byte_range(offset, offset);
            }
            true
        }
        Some(EscLayer::VimInsert | EscLayer::ActiveToolWindow) | None => {
            dialog_events::dismiss_overlays(state)
        }
    }
}
