// @author kongweiguang
#![deny(unsafe_code)]

//! Overlay-target key and text routing helpers for the unified input router.

use super::super::quick_open::QuickOpenInputOutcome;
use super::super::{MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT, VK_ESCAPE};
use super::{TopmostOverlay, is_passive_lsp, route_without_overlay};
use crate::workbench_app::messages::WorkbenchState;
use kpui::platform::PlatformEvent;

pub(super) fn route_overlay_key(
    state: &mut WorkbenchState,
    overlay: TopmostOverlay,
    virtual_key: u32,
    modifiers: u16,
) -> bool {
    let exact = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    match overlay {
        TopmostOverlay::CloseConfirm | TopmostOverlay::PluginConsent => false,
        TopmostOverlay::Prompt => {
            if state.shell.new_entry_prompt.is_some() {
                super::super::editor::handle_prompt_key_down(state, virtual_key)
            } else if state.shell.w6.explorer_rename_prompt.is_some() {
                super::super::explorer_view::handle_inline_name_key(state, virtual_key, modifiers)
                    .unwrap_or_else(|| {
                        super::super::dialog_events::handle_rename_key(state, virtual_key)
                    })
            } else if state.shell.w6.explorer_trash_confirm.is_some() {
                super::super::dialog_events::handle_trash_key(state, virtual_key)
            } else {
                false
            }
        }
        TopmostOverlay::LspCodeActions => {
            if super::super::diff_lsp_events::route_popup_key(state, virtual_key, exact) {
                return true;
            }
            // Treat Code Actions as a passive popover for unhandled editing chords so
            // shortcuts like `Ctrl+/` and `Tab`/`Shift+Tab` reach the editor immediately.
            state.lsp_bridge.intel_mut().code_actions.open = false;
            route_without_overlay(state, virtual_key, exact, modifiers)
        }
        TopmostOverlay::RenamePreview
        | TopmostOverlay::LspWorkspaceSymbols
        | TopmostOverlay::LspPeek => {
            super::super::diff_lsp_events::route_popup_key(state, virtual_key, exact)
        }
        TopmostOverlay::Settings => {
            if super::super::workbench_shortcuts::handle_settings_chord(state, virtual_key, modifiers) {
                return true;
            }
            super::super::settings_search::handle_settings_search_key(state, virtual_key, modifiers)
        }
        TopmostOverlay::QuickOpen => dialog_events_quick_open_key(state, virtual_key, modifiers),
        TopmostOverlay::RecentFiles => {
            super::super::recent_files::handle_recent_files_key(state, virtual_key, modifiers)
        }
        TopmostOverlay::FileStructure => {
            super::super::file_structure::handle_file_structure_key(state, virtual_key, modifiers)
        }
        TopmostOverlay::FindInFiles => route_find_in_files_key(state, virtual_key, exact, modifiers),
        TopmostOverlay::CompareBranch => {
            crate::workbench_app::emit::overlays::compare_branch::handle_key(state, virtual_key)
        }
        TopmostOverlay::BranchPopup => {
            super::super::branch::handle_branch_popup_key(state, virtual_key)
        }
        TopmostOverlay::KeyRecorder => {
            super::super::dialog_events::handle_key_recorder_key(state, virtual_key, modifiers)
        }
        TopmostOverlay::ShortcutsModal => {
            super::super::chrome_shortcuts::handle_shortcuts_modal_key(state, virtual_key)
        }
        TopmostOverlay::StripeMenu if virtual_key == VK_ESCAPE => {
            super::super::chrome_shortcuts::dismiss_top_w10_overlay(state)
        }
        TopmostOverlay::MenuPopup => {
            super::super::topbar_menu_key::handle_menu_bar_key(state, virtual_key, modifiers)
        }
        TopmostOverlay::ContextMenu => {
            super::super::git_log_keys::handle_git_log_filter_popover_key(state, virtual_key, exact)
        }
        TopmostOverlay::LspCompletion | TopmostOverlay::LspSignature | TopmostOverlay::LspHover => {
            if is_passive_lsp(overlay) {
                return route_without_overlay(state, virtual_key, exact, modifiers);
            }
            false
        }
        _ => false,
    }
}

/// Routes a Find in Files modal key, falling through to underlying layers when unhandled.
fn route_find_in_files_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact: u16,
    modifiers: u16,
) -> bool {
    if let Some(handled) = super::super::dialog_events::search_modal::handle_find_in_files_modal_key(
        state,
        virtual_key,
        modifiers,
    ) {
        return handled;
    }
    if let Some(handled) = super::super::dialog_events::search_modal::handle_search_aux_key(
        state,
        virtual_key,
        modifiers,
    ) {
        return handled;
    }
    route_without_overlay(state, virtual_key, exact, modifiers)
}

/// Routes a quick-open key through the shared W8 adapter.
fn dialog_events_quick_open_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> bool {
    match super::super::dialog_events::route_quick_open_key(state, virtual_key, modifiers) {
        QuickOpenInputOutcome::Ignored => false,
        QuickOpenInputOutcome::Handled | QuickOpenInputOutcome::Dismissed => true,
        QuickOpenInputOutcome::Accepted(accepted) => {
            if let Err(err) =
                crate::workbench_app::messages::search_quick_open::apply_quick_open_accept(
                    state, accepted,
                )
            {
                state.shell.notice = Some(err);
            }
            true
        }
    }
}

/// Routes text into the topmost overlay.
pub(super) fn route_overlay_text(
    state: &mut WorkbenchState,
    overlay: TopmostOverlay,
    text: &str,
) -> bool {
    match overlay {
        TopmostOverlay::Prompt => {
            if let Some(prompt) = state.shell.new_entry_prompt.as_mut() {
                let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
                if filtered.is_empty() {
                    return false;
                }
                prompt.error = None;
                prompt.input.push_str(&filtered);
                return true;
            }
            if state.shell.w6.explorer_rename_prompt.is_some() {
                return super::super::explorer_view::handle_inline_name_text(state, text)
                    .unwrap_or_else(|| {
                        super::super::dialog_events::handle_w8_text(state, text).unwrap_or(false)
                    });
            }
            false
        }
        TopmostOverlay::RenamePreview
        | TopmostOverlay::LspWorkspaceSymbols
        | TopmostOverlay::LspCodeActions
        | TopmostOverlay::LspPeek => {
            super::super::diff_lsp_events::route_popup_text(state, text).unwrap_or(false)
        }
        TopmostOverlay::Settings => {
            super::super::settings_search::handle_settings_search_text(state, text)
        }
        TopmostOverlay::QuickOpen => {
            super::super::dialog_events::route_quick_open_text(state, text);
            true
        }
        TopmostOverlay::RecentFiles => super::super::recent_files::handle_recent_files_text(state, text),
        TopmostOverlay::FileStructure => {
            super::super::file_structure::handle_file_structure_text(state, text)
        }
        TopmostOverlay::FindInFiles => {
            super::super::dialog_events::search_modal::handle_find_in_files_modal_text(state, text)
        }
        TopmostOverlay::CompareBranch => {
            crate::workbench_app::emit::overlays::compare_branch::handle_text(state, text)
        }
        TopmostOverlay::BranchPopup => super::super::branch::handle_branch_popup_text(state, text),
        TopmostOverlay::KeyRecorder | TopmostOverlay::ShortcutsModal => {
            if state.w10.shortcuts_modal.is_open() {
                super::super::chrome_shortcuts::handle_shortcuts_text(state, text).is_some()
            } else {
                false
            }
        }
        _ => {
            if state.shell.w6.floating_picker.recorder.active {
                true
            } else {
                super::super::dialog_events::handle_w8_text(state, text).unwrap_or(false)
            }
        }
    }
}

/// Routes text to the focused Explorer filter input.
pub(super) fn route_explorer_filter_text(
    state: &mut WorkbenchState,
    text: &str,
    from_ime: bool,
) -> bool {
    let event = PlatformEvent::TextInput {
        window: state.window_id,
        text: text.to_string(),
        from_ime,
    };
    if let Some(handled) =
        super::super::explorer_filter::try_handle_explorer_filter_event(state, &event)
    {
        return handled;
    }
    false
}
