// @author kongweiguang
#![deny(unsafe_code)]

//! Single-owner blocking overlay stack and mutual-exclusion coordinator on `ShellState`.

use super::{ActiveInput, PanelId, PopupKind, ShellState};
use crate::workbench_app::emit::overlays::plugin_consent::PluginPanelStatus;

/// Typed identifier for every shell-owned blocking overlay, modal, picker, or anchored menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum BlockingOverlayKind {
    PluginConsent,
    NewEntryPrompt,
    ExplorerRenamePrompt,
    ExplorerTrashConfirm,
    InteractiveRebase,
    PushPreview,
    Settings,
    QuickOpen,
    RecentFiles,
    FileStructure,
    FloatingPicker,
    FindInFiles,
    CompareBranch,
    Popup,
    OverflowZone,
    TabMenu,
    ExplorerMenu,
    EditorContextMenu,
    StatusbarPicker,
    BreadcrumbDropdown,
    GutterMenu,
    BlamePopover,
    MruOverlay,
}

impl ShellState {
    /// Counts how many shell-owned blocking overlays are currently open.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn active_shell_blocking_count(&self) -> usize {
        let flags = [
            self.settings_open,
            self.open_popup.is_some(),
            self.overflow_zone.is_some(),
            self.new_entry_prompt.is_some(),
            self.w6.quick_open.open,
            self.w6.recent_files.open,
            self.w6.file_structure.open,
            self.w6.floating_picker.open,
            self.w6.find_in_files_open,
            self.w6.rebase_dialog.is_some(),
            self.w6.tab_menu.is_open(),
            self.w6.explorer_menu_target.is_some(),
            self.w6.explorer_rename_prompt.is_some(),
            self.w6.explorer_trash_confirm.is_some(),
            self.plugin_gui.consent_dialog_open,
            self.w6.compare_branch.open,
            self.w6.editor_context_menu.is_some(),
            self.statusbar_picker.open.is_some(),
            self.breadcrumb_dropdown.open,
            self.w6.git_gutter_sync.gutter_menu().is_some(),
            self.w6.git_gutter_sync.blame_popover().is_some(),
            self.w6.tabs_ui.mru_overlay_open,
            self.push_preview_open,
        ];
        flags.into_iter().filter(|open| *open).count()
    }

    /// Returns whether any shell-owned overlay that blocks base-pane pointer/key dispatch is open.
    ///
    /// Anchored non-modal popovers such as `BlamePopover` and `GutterMenu` stay excluded here so
    /// clicking another blame cell or gutter line still reaches `pointer_bridge`, while
    /// `dismiss_other_overlays_except` and `active_shell_blocking_count` enforce single ownership
    /// across every overlay kind.
    #[must_use]
    pub(crate) fn has_shell_blocking_overlay(&self) -> bool {
        self.settings_open
            || self.open_popup.is_some()
            || self.overflow_zone.is_some()
            || self.new_entry_prompt.is_some()
            || self.w6.quick_open.open
            || self.w6.recent_files.open
            || self.w6.file_structure.open
            || self.w6.floating_picker.open
            || self.w6.find_in_files_open
            || self.w6.rebase_dialog.is_some()
            || self.w6.tab_menu.is_open()
            || self.w6.explorer_menu_target.is_some()
            || self.w6.explorer_rename_prompt.is_some()
            || self.w6.explorer_trash_confirm.is_some()
            || self.plugin_gui.consent_dialog_open
    }

    /// Closes every shell-owned blocking overlay except `keep` to enforce single ownership.
    pub(crate) fn dismiss_other_overlays_except(&mut self, keep: BlockingOverlayKind) {
        self.dismiss_modal_overlays_except(keep);
        self.dismiss_picker_and_menu_overlays_except(keep);
        self.clear_stale_overlay_input();
    }

    /// Closes modal/prompt shell overlays except `keep`.
    fn dismiss_modal_overlays_except(&mut self, keep: BlockingOverlayKind) {
        if keep != BlockingOverlayKind::Settings && self.settings_open {
            self.settings_open = false;
            self.settings.open_dropdown = None;
            self.w6.close_settings();
        }
        if keep != BlockingOverlayKind::Popup && self.open_popup.is_some() {
            self.w6.branch_alt_held = false;
            self.branch_flow.reset_popup_nav();
            self.w6.branch_scroll_offset = 0;
            self.w6.close_branch_popup();
            self.w6.close_project_popup();
            self.menu_bar.close();
            self.close_popup();
        }
        if keep != BlockingOverlayKind::OverflowZone {
            self.overflow_zone = None;
        }
        if keep != BlockingOverlayKind::NewEntryPrompt {
            self.new_entry_prompt = None;
        }
        if keep != BlockingOverlayKind::ExplorerRenamePrompt {
            self.w6.explorer_rename_prompt = None;
        }
        if keep != BlockingOverlayKind::ExplorerTrashConfirm {
            self.w6.explorer_trash_confirm = None;
        }
        if keep != BlockingOverlayKind::InteractiveRebase {
            self.w6.rebase_dialog = None;
        }
        if keep != BlockingOverlayKind::PushPreview {
            self.push_preview_open = false;
        }
        if keep != BlockingOverlayKind::PluginConsent && self.plugin_gui.consent_dialog_open {
            self.plugin_gui.consent_dialog_open = false;
            if self.plugin_gui.status == PluginPanelStatus::AwaitingConsent {
                self.plugin_gui.status = PluginPanelStatus::Disabled;
            }
        }
    }

    /// Closes picker and anchored-menu shell overlays except `keep`.
    fn dismiss_picker_and_menu_overlays_except(&mut self, keep: BlockingOverlayKind) {
        if keep != BlockingOverlayKind::QuickOpen && self.w6.quick_open.open {
            self.w6.quick_open.close();
        }
        if keep != BlockingOverlayKind::RecentFiles && self.w6.recent_files.open {
            self.w6.recent_files.close();
        }
        if keep != BlockingOverlayKind::FileStructure && self.w6.file_structure.open {
            self.w6.file_structure.close();
        }
        if keep != BlockingOverlayKind::FloatingPicker && self.w6.floating_picker.open {
            self.w6.floating_picker.open = false;
            self.w6.floating_picker.recorder.cancel();
        }
        if keep != BlockingOverlayKind::FindInFiles {
            self.w6.find_in_files_open = false;
        }
        if keep != BlockingOverlayKind::CompareBranch && self.w6.compare_branch.open {
            self.w6.compare_branch.open = false;
            self.w6.compare_branch.query.clear();
            self.w6.compare_branch.selected_index = 0;
        }
        if keep != BlockingOverlayKind::TabMenu && self.w6.tab_menu.is_open() {
            self.w6.tab_menu.close();
        }
        if keep != BlockingOverlayKind::ExplorerMenu {
            self.w6.explorer_menu_target = None;
        }
        if keep != BlockingOverlayKind::EditorContextMenu {
            self.w6.editor_context_menu = None;
        }
        if keep != BlockingOverlayKind::StatusbarPicker {
            self.statusbar_picker.open = None;
        }
        if keep != BlockingOverlayKind::BreadcrumbDropdown {
            self.breadcrumb_dropdown.open = false;
        }
        if keep != BlockingOverlayKind::GutterMenu {
            self.w6.git_gutter_sync.set_gutter_menu(None);
        }
        if keep != BlockingOverlayKind::BlamePopover {
            self.w6.git_gutter_sync.set_blame_popover(None);
        }
        if keep != BlockingOverlayKind::MruOverlay && self.w6.tabs_ui.mru_overlay_open {
            self.w6.tabs_ui.cancel_mru_overlay();
        }
    }

    /// Ensures no overlay-scoped `ActiveInput` remains active once its owning surface closes.
    pub(crate) fn clear_stale_overlay_input(&mut self) {
        let clear = match self.active_input {
            ActiveInput::BranchFilter | ActiveInput::NewBranch => {
                self.open_popup != Some(PopupKind::Branch)
            }
            ActiveInput::Search
            | ActiveInput::SearchInclude
            | ActiveInput::SearchExclude
            | ActiveInput::SearchReplace => {
                !self.w6.find_in_files_open && !self.is_active(PanelId::Search)
            }
            ActiveInput::EditorFind => !self.w6.find_replace.open && !self.w6.find_open,
            _ => false,
        };
        if clear {
            self.active_input = ActiveInput::Editor;
        }
    }
}
