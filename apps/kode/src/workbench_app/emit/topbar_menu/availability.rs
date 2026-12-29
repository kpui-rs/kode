// @author kongweiguang
#![deny(unsafe_code)]

//! Availability rules for expanded topbar menu rows.
//!
//! Menu rows must never look clickable while the destination cannot act.  This
//! module keeps every transient precondition in one match so the emitter can
//! render a disabled row with a concrete reason instead of a silent dead click.

use super::items::MenuItemAction;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::MenuBarAction;

/// Returns a localized reason when the action cannot currently execute, else `None`.
#[must_use]
pub(super) fn unavailable_reason(
    context: &RenderContext<'_>,
    action: MenuItemAction,
) -> Option<String> {
    let has_active = context.view.has_active_document;
    let has_repo = context.view.branch != "No repository";
    let lsp_enabled = context.shell.settings.lsp_enabled;
    match action {
        MenuItemAction::MenuBar(MenuBarAction::Undo | MenuBarAction::Redo) if !has_active => {
            Some(tr("common-active-doc-unavailable"))
        }
        MenuItemAction::MenuBar(MenuBarAction::SaveAll) if !has_active => {
            Some(tr("common-active-doc-unavailable"))
        }
        MenuItemAction::MenuBar(MenuBarAction::Find | MenuBarAction::Replace) if !has_active => {
            Some(tr("common-active-doc-unavailable"))
        }
        MenuItemAction::MenuBar(MenuBarAction::FormatDocument) if !has_active => {
            Some(tr("common-active-doc-unavailable"))
        }
        MenuItemAction::MenuBar(MenuBarAction::GoToDefinition) => {
            if !has_active {
                Some(tr("common-active-doc-unavailable"))
            } else if !lsp_enabled {
                Some(tr("settings-lsp-disabled"))
            } else {
                None
            }
        }
        MenuItemAction::Command(
            Command::SaveActive
            | Command::LocateActiveFile
            | Command::TabHistoryBack
            | Command::TabHistoryForward,
        ) if !has_active => Some(tr("common-active-doc-unavailable")),
        MenuItemAction::Command(
            Command::OpenCommit
            | Command::OpenGitLog
            | Command::UpdateProject
            | Command::PushCurrentBranch
            | Command::ToggleBranchPopup,
        ) if !has_repo => Some(tr("git-repo-unavailable")),
        MenuItemAction::BranchWorktrees if !has_repo => Some(tr("git-repo-unavailable")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::emit::topbar_menu::items::{MenuItemAction, menu_items};
    use crate::workbench_app::messages::Command;
    use crate::workbench_app::shell_state::TopLevelMenu;

    #[test]
    fn every_static_action_resolves_to_a_live_destination_or_reason() {
        for menu in TopLevelMenu::ALL {
            for entry in menu_items(menu) {
                assert!(!matches!(
                    entry.action,
                    MenuItemAction::Command(Command::Noop)
                ));
                match entry.action {
                    MenuItemAction::Command(_)
                    | MenuItemAction::MenuBar(_)
                    | MenuItemAction::Panel(_, _)
                    | MenuItemAction::Theme
                    | MenuItemAction::CloseWindow
                    | MenuItemAction::Shortcuts
                    | MenuItemAction::BranchWorktrees => {}
                }
            }
        }
    }

    #[test]
    fn blocker_reason_keys_are_localized_and_non_empty() {
        assert!(!tr("git-repo-unavailable").is_empty());
        assert!(!tr("common-active-doc-unavailable").is_empty());
    }
}
