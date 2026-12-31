// @author kongweiguang
#![deny(unsafe_code)]

//! Visual Z-order resolver identifying the single topmost active overlay.

use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PopupKind;

/// One overlay class ordered strictly by visual Z-order (highest first).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TopmostOverlay {
    CloseConfirm,
    DestructiveReset,
    PluginConsent,
    Prompt,
    RenamePreview,
    InteractiveRebase,
    KeyRecorder,
    ShortcutsModal,
    StripeMenu,
    PushPreview,
    Settings,
    QuickOpen,
    RecentFiles,
    FileStructure,
    FindInFiles,
    FloatingPicker,
    CompareBranch,
    BranchPopup,
    ProjectPopup,
    MenuPopup,
    ExplorerMorePopup,
    TabOverflowPopup,
    ContextMenu,
    LspWorkspaceSymbols,
    LspCodeActions,
    LspPeek,
    LspCompletion,
    LspSignature,
    LspHover,
}

/// Resolves the current topmost overlay strictly from live presentation state.
#[allow(clippy::too_many_lines, reason = "Flat Z-order decision table matching paint order")]
pub(crate) fn resolve_topmost(state: &WorkbenchState) -> Option<TopmostOverlay> {
    if let Some(overlay) = resolve_blocking_overlay(state) {
        return Some(overlay);
    }
    resolve_transient_overlay(state)
}

/// Resolves blocking modals and dialogs that sit above every transient popup.
fn resolve_blocking_overlay(state: &WorkbenchState) -> Option<TopmostOverlay> {
    if state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.pending_close_report().is_some())
    {
        return Some(TopmostOverlay::CloseConfirm);
    }
    if state.controller.try_borrow().is_ok_and(|c| {
        let log = c.git_log();
        log.destructive_guard().is_some()
            || log.reset_modal().is_some()
            || log.reword_prompt().is_some()
            || log.stash_modal().is_some()
    }) {
        return Some(TopmostOverlay::DestructiveReset);
    }
    if state.shell.plugin_gui.consent_dialog_open {
        return Some(TopmostOverlay::PluginConsent);
    }
    if state.shell.new_entry_prompt.is_some()
        || state.shell.w6.explorer_rename_prompt.is_some()
        || state.shell.w6.explorer_trash_confirm.is_some()
    {
        return Some(TopmostOverlay::Prompt);
    }
    if state.lsp_bridge.rename_preview().open {
        return Some(TopmostOverlay::RenamePreview);
    }
    if state.shell.w6.rebase_dialog.is_some() {
        return Some(TopmostOverlay::InteractiveRebase);
    }
    if state.shell.w6.floating_picker.recorder.active {
        return Some(TopmostOverlay::KeyRecorder);
    }
    if state.w10.shortcuts_modal.is_open() {
        return Some(TopmostOverlay::ShortcutsModal);
    }
    if state.w10.stripe_menu.is_open() {
        return Some(TopmostOverlay::StripeMenu);
    }
    if state.shell.push_preview_open {
        return Some(TopmostOverlay::PushPreview);
    }
    None
}

/// Resolves transient pickers, popups, menus, and passive LSP overlays in paint order.
fn resolve_transient_overlay(state: &WorkbenchState) -> Option<TopmostOverlay> {
    if state.shell.settings_open {
        return Some(TopmostOverlay::Settings);
    }
    if state.shell.w6.quick_open.open {
        return Some(TopmostOverlay::QuickOpen);
    }
    if state.shell.w6.recent_files.open {
        return Some(TopmostOverlay::RecentFiles);
    }
    if state.shell.w6.file_structure.open {
        return Some(TopmostOverlay::FileStructure);
    }
    if state.shell.w6.find_in_files_open {
        return Some(TopmostOverlay::FindInFiles);
    }
    if state.shell.w6.floating_picker.open {
        return Some(TopmostOverlay::FloatingPicker);
    }
    if state.shell.w6.compare_branch.open {
        return Some(TopmostOverlay::CompareBranch);
    }
    if let Some(kind) = state.shell.open_popup {
        return Some(match kind {
            PopupKind::Branch => TopmostOverlay::BranchPopup,
            PopupKind::Project => TopmostOverlay::ProjectPopup,
            PopupKind::Menu => TopmostOverlay::MenuPopup,
            PopupKind::ExplorerMore => TopmostOverlay::ExplorerMorePopup,
            PopupKind::TabOverflow => TopmostOverlay::TabOverflowPopup,
        });
    }
    if has_context_menu(state) {
        return Some(TopmostOverlay::ContextMenu);
    }
    if state.lsp_bridge.intel().workspace_symbols.open {
        return Some(TopmostOverlay::LspWorkspaceSymbols);
    }
    if state.lsp_bridge.intel().code_actions.open {
        return Some(TopmostOverlay::LspCodeActions);
    }
    if state.lsp_bridge.peek().open {
        return Some(TopmostOverlay::LspPeek);
    }
    if state.lsp_bridge.completion().is_open() {
        return Some(TopmostOverlay::LspCompletion);
    }
    if state.lsp_bridge.signature_help().open {
        return Some(TopmostOverlay::LspSignature);
    }
    if state.lsp_bridge.active_hover().is_some() {
        return Some(TopmostOverlay::LspHover);
    }
    None
}

/// Detects any residual anchored menu or context surface that must consume wheel input.
fn has_context_menu(state: &WorkbenchState) -> bool {
    state.shell.overflow_zone.is_some()
        || state.shell.w6.tab_menu.is_open()
        || state.shell.w6.explorer_menu_target.is_some()
        || state.shell.w6.editor_context_menu.is_some()
        || crate::workbench_app::emit::overlays::gutter_menu::is_gutter_menu_open(state)
        || crate::workbench_app::emit::overlays::blame_popover::is_blame_popover_open(state)
        || state.shell.w6.tabs_ui.mru_overlay_open
        || state.shell.statusbar_picker.open.is_some()
        || state.shell.breadcrumb_dropdown.open
        || state.controller.try_borrow().is_ok_and(|c| {
            let log = c.git_log();
            log.commit_menu().is_some() || log.active_filter_dropdown().is_open()
        })
}

#[cfg(test)]
#[allow(dead_code, reason = "Overlay classes are exhaustively tested in tests.rs")]
pub(super) fn resolve_topmost_for_test(state: &WorkbenchState) -> Option<TopmostOverlay> {
    resolve_topmost(state)
}
