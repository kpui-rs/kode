// @author kongweiguang
#![deny(unsafe_code)]

//! Single-layer dismissal for every overlay class in visual Z-order.

use crate::workbench_app::emit::overlays::plugin_consent::PluginPanelStatus;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId, PopupKind};

use super::resolve::TopmostOverlay;
#[cfg(test)]
use super::resolve::resolve_topmost;

/// Dismisses only the single highest overlay, leaving every lower layer untouched.
#[cfg(test)]
#[allow(
    dead_code,
    reason = "Direct dismissal helper retained for overlay resolution tests"
)]
pub(super) fn dismiss_topmost_overlay(state: &mut WorkbenchState) -> bool {
    resolve_topmost(state).is_some_and(|overlay| dismiss_overlay(state, overlay))
}

/// Dismisses exactly one overlay class, clears dangling overlay inputs, and resets scroll state.
pub(crate) fn dismiss_overlay(state: &mut WorkbenchState, overlay: TopmostOverlay) -> bool {
    let dismissed =
        dismiss_blocking_overlay(state, overlay) || dismiss_transient_overlay(state, overlay);
    clear_stale_overlay_input(state);
    dismissed
}

/// Ensures no overlay-scoped `ActiveInput` remains active once its owning surface is closed.
fn clear_stale_overlay_input(state: &mut WorkbenchState) {
    let active = state.shell.active_input;
    let clear = match active {
        ActiveInput::BranchFilter | ActiveInput::NewBranch => {
            state.shell.open_popup != Some(PopupKind::Branch)
        }
        ActiveInput::Search
        | ActiveInput::SearchInclude
        | ActiveInput::SearchExclude
        | ActiveInput::SearchReplace => {
            !state.shell.w6.find_in_files_open && !state.shell.is_active(PanelId::Search)
        }
        ActiveInput::EditorFind => {
            !state.shell.w6.find_replace.open && !state.shell.w6.find_open
        }
        _ => false,
    };
    if clear {
        state.shell.active_input = ActiveInput::Editor;
    }
}

/// Dismisses one blocking modal class without touching any lower layer.
fn dismiss_blocking_overlay(state: &mut WorkbenchState, overlay: TopmostOverlay) -> bool {
    match overlay {
        TopmostOverlay::CloseConfirm => {
            if let Ok(mut controller) = state.controller.try_borrow_mut() {
                controller.cancel_pending_close();
            }
            true
        }
        TopmostOverlay::DestructiveReset => {
            if let Ok(mut controller) = state.controller.try_borrow_mut() {
                let log = controller.git_log_mut();
                if log.reset_modal().is_some() {
                    log.cancel_reset_modal();
                } else if log.reword_prompt().is_some() {
                    log.cancel_reword_prompt();
                } else if log.stash_modal().is_some() {
                    log.cancel_stash_modal();
                } else {
                    log.cancel_destructive_reset();
                }
            }
            true
        }
        TopmostOverlay::PluginConsent => {
            state.shell.plugin_gui.consent_dialog_open = false;
            if state.shell.plugin_gui.status == PluginPanelStatus::AwaitingConsent {
                state.shell.plugin_gui.status = PluginPanelStatus::Disabled;
            }
            true
        }
        TopmostOverlay::Prompt => {
            if state.shell.new_entry_prompt.take().is_some() {
                return true;
            }
            if state.shell.w6.explorer_rename_prompt.take().is_some() {
                if let Ok(mut c) = state.controller.try_borrow_mut() {
                    c.explorer_ops_mut().cancel_inline_name_input();
                }
                crate::workbench_app::emit::project::explorer::set_inline_name_mirror(None);
                return true;
            }
            state.shell.w6.explorer_trash_confirm.take().is_some()
        }
        TopmostOverlay::RenamePreview => {
            state.lsp_bridge.rename_preview_mut().open = false;
            let _ = state.lsp_bridge.intel_mut().take_pending_rename();
            state.shell.w6.lsp_picker_scroll = 0;
            true
        }
        TopmostOverlay::InteractiveRebase => state.shell.w6.rebase_dialog.take().is_some(),
        TopmostOverlay::KeyRecorder => {
            state.shell.w6.floating_picker.recorder.cancel();
            true
        }
        // Reuse the Wave 10 dismiss helper so its close logic remains the single owner.
        TopmostOverlay::ShortcutsModal | TopmostOverlay::StripeMenu => {
            super::super::chrome_shortcuts::dismiss_top_w10_overlay(state)
        }
        TopmostOverlay::PushPreview => {
            state.shell.push_preview_open = false;
            true
        }
        _ => false,
    }
}

/// Dismisses one transient popup, picker, menu, or passive LSP layer.
#[allow(clippy::too_many_lines, reason = "Exhaustive transient overlay dismiss match")]
fn dismiss_transient_overlay(state: &mut WorkbenchState, overlay: TopmostOverlay) -> bool {
    match overlay {
        TopmostOverlay::Settings => {
            if state.shell.settings.open_dropdown.take().is_some() {
                return true;
            }
            if state.shell.settings.keymap_filter.focused
                && !state.shell.settings.keymap_filter.query.is_empty()
            {
                state.shell.settings.keymap_filter.clear_keeping_focus();
                state.shell.w6.settings_body_scroll = 0;
                return true;
            }
            if !state.shell.settings.font_size_editing
                && !state.shell.settings.search_query.is_empty()
            {
                // First Esc clears the live search filter without discarding draft edits.
                state.shell.settings.search_query.clear();
                state.shell.settings.search_select_all = false;
                return true;
            }
            if !state.shell.settings.keymap_filter.query.is_empty() {
                state.shell.settings.keymap_filter.query.clear();
                state.shell.settings.keymap_filter.select_all = false;
                state.shell.w6.settings_body_scroll = 0;
                return true;
            }
            crate::workbench_app::messages::settings_h3::settings_draft::cancel(state);
            true
        }
        TopmostOverlay::QuickOpen => {
            state.shell.w6.quick_open.close();
            true
        }
        TopmostOverlay::RecentFiles => {
            state.shell.w6.recent_files.close();
            true
        }
        TopmostOverlay::FileStructure => {
            state.shell.w6.file_structure.close();
            true
        }
        TopmostOverlay::FindInFiles => {
            state.shell.w6.find_in_files_open = false;
            true
        }
        TopmostOverlay::FloatingPicker => {
            state.shell.w6.floating_picker.open = false;
            state.shell.w6.floating_picker.recorder.cancel();
            true
        }
        TopmostOverlay::CompareBranch => {
            if !state.shell.w6.compare_branch.query.is_empty() {
                state.shell.w6.compare_branch.query.clear();
                state.shell.w6.compare_branch.selected_index = 0;
            } else {
                crate::workbench_app::emit::overlays::compare_branch::dismiss(state);
            }
            true
        }
        TopmostOverlay::BranchPopup => {
            if state.shell.branch_flow.prompt.take().is_some() {
                state.shell.branch_flow.error = None;
            } else if state.shell.branch_flow.inline_form.take().is_some() {
                state.shell.active_input = ActiveInput::BranchFilter;
            } else if state.shell.new_branch_open {
                state.shell.new_branch_open = false;
                state.shell.new_branch_error = None;
                state.shell.active_input = ActiveInput::BranchFilter;
            } else if !state.shell.branch_filter.is_empty() {
                // First Esc clears the live search so a mistyped filter never closes the popup;
                // a second, already-empty Esc then dismisses the whole overlay.
                state.shell.branch_filter.clear();
                state.shell.branch_flow.selected_row = None;
                state.shell.w6.branch_scroll_offset = 0;
                state.shell.w6.branch_popup_scroll = 0;
            } else {
                state.shell.w6.branch_alt_held = false;
                state.shell.branch_flow.reset_popup_nav();
                state.shell.w6.branch_scroll_offset = 0;
                state.shell.w6.branch_popup_scroll = 0;
                state.shell.close_popup();
            }
            true
        }
        TopmostOverlay::ProjectPopup
        | TopmostOverlay::ExplorerMorePopup
        | TopmostOverlay::TabOverflowPopup => {
            state.shell.w6.project_popup_scroll = 0;
            state.shell.close_popup();
            true
        }
        TopmostOverlay::MenuPopup => {
            state.shell.menu_bar.close();
            state.shell.close_popup();
            true
        }
        TopmostOverlay::ContextMenu => dismiss_context_menu(state),
        TopmostOverlay::LspWorkspaceSymbols => {
            state.lsp_bridge.intel_mut().workspace_symbols.open = false;
            state.shell.w6.lsp_picker_scroll = 0;
            true
        }
        TopmostOverlay::LspCodeActions => {
            state.lsp_bridge.intel_mut().code_actions.open = false;
            state.shell.w6.lsp_picker_scroll = 0;
            true
        }
        TopmostOverlay::LspPeek => {
            state.lsp_bridge.peek_mut().open = false;
            state.shell.w6.lsp_picker_scroll = 0;
            true
        }
        TopmostOverlay::LspCompletion => {
            state.lsp_bridge.request_completion(Vec::new());
            state.shell.w6.lsp_picker_scroll = 0;
            true
        }
        TopmostOverlay::LspSignature => {
            state.lsp_bridge.open_signature_help(Vec::new(), 0);
            true
        }
        TopmostOverlay::LspHover => {
            state.lsp_bridge.clear_pointer_hover();
            true
        }
        _ => false,
    }
}

/// Closes one residual anchored menu or context surface without closing any other layer.
fn dismiss_context_menu(state: &mut WorkbenchState) -> bool {
    if state.shell.overflow_zone.take().is_some() {
        return true;
    }
    if state.shell.w6.tab_menu.is_open() {
        state.shell.w6.tab_menu.close();
        return true;
    }
    if state.shell.w6.explorer_menu_target.take().is_some() {
        return true;
    }
    if state.shell.w6.editor_context_menu.take().is_some() {
        return true;
    }
    if crate::workbench_app::emit::overlays::gutter_menu::close_gutter_menu(state) {
        return true;
    }
    if crate::workbench_app::emit::overlays::blame_popover::close_blame_popover(state) {
        return true;
    }
    if state.shell.w6.tabs_ui.mru_overlay_open {
        state.shell.w6.tabs_ui.cancel_mru_overlay();
        return true;
    }
    if state.shell.statusbar_picker.open.is_some() {
        state.shell.statusbar_picker.open = None;
        return true;
    }
    if state.shell.breadcrumb_dropdown.open {
        state.shell.breadcrumb_dropdown.open = false;
        return true;
    }
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        let log = controller.git_log_mut();
        if log.commit_menu().is_some() {
            log.close_commit_menu();
            return true;
        }
        if log.active_filter_dropdown().is_open() {
            log.close_filter_dropdown();
            return true;
        }
    }
    false
}
