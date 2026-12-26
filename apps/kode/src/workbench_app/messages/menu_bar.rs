// @author kongweiguang
#![deny(unsafe_code)]

//! Executes the few menu actions that need more than a direct existing workbench route.

use super::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::messages::reduce;
use crate::workbench_app::shell_state::{ActiveInput, MenuBarAction, PopupKind};

/// Closes the expanded menu bar unless the incoming message keeps it open.
pub(super) fn sync_for_message(state: &mut WorkbenchState, message: &WorkbenchMsg) {
    let keep = match message {
        WorkbenchMsg::TogglePopup(PopupKind::Menu) => true,
        WorkbenchMsg::TopMenuAction(raw) => {
            MenuBarAction::from_raw(*raw).is_some_and(MenuBarAction::is_menu_state_action)
        }
        _ => false,
    };
    if !keep {
        state.shell.menu_bar.close();
        if state.shell.open_popup == Some(PopupKind::Menu) {
            state.shell.open_popup = None;
        }
    }
}

/// Toggles a topbar/chrome popup, expanding the menu bar in-place for `PopupKind::Menu`.
pub(super) fn toggle_popup(state: &mut WorkbenchState, popup: PopupKind) -> Result<(), String> {
    if popup == PopupKind::Menu {
        state.shell.close_popup();
        state.shell.overflow_zone = None;
        state.shell.menu_bar.toggle();
        if state.shell.menu_bar.expanded {
            state.shell.open_popup = Some(PopupKind::Menu);
        }
        return Ok(());
    }
    state.shell.menu_bar.close();
    state.shell.overflow_zone = None;
    state.shell.tab_overflow_page = 0;
    state.shell.open_popup = (state.shell.open_popup != Some(popup)).then_some(popup);
    Ok(())
}

/// Applies menu state transitions and delegates edit actions to existing workbench services.
pub(super) fn reduce_menu_bar_action(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    let Some(action) = MenuBarAction::from_raw(raw) else {
        state.shell.menu_bar.close();
        return Ok(());
    };
    match action {
        MenuBarAction::SelectTopLevel(index) => state.shell.menu_bar.select(index),
        MenuBarAction::ToggleOverflow => state.shell.menu_bar.toggle_overflow(),
        MenuBarAction::Undo => {
            state.shell.menu_bar.close();
            reduce::with_controller(state, |controller| {
                let _ = controller.undo_active()?;
                Ok(())
            })?;
        }
        MenuBarAction::Redo => {
            state.shell.menu_bar.close();
            reduce::with_controller(state, |controller| {
                let _ = controller.redo_active()?;
                Ok(())
            })?;
        }
        MenuBarAction::SaveAll => {
            state.shell.menu_bar.close();
            reduce::with_controller(state, |controller| {
                let _ = controller.save_dirty_file_backed_documents()?;
                Ok(())
            })?;
        }
        MenuBarAction::Find => open_find_card(state, false),
        MenuBarAction::Replace => open_find_card(state, true),
        MenuBarAction::FormatDocument => {
            state.shell.menu_bar.close();
            let _ = crate::workbench_app::input::diff_lsp_events::handle_format_document(state);
        }
        MenuBarAction::GoToDefinition => {
            state.shell.menu_bar.close();
            let _ = crate::workbench_app::input::diff_lsp_events::handle_go_to_definition(state);
        }
        MenuBarAction::About => {
            state.shell.menu_bar.close();
            state.shell.notice = Some(crate::workbench_app::i18n::tr("menubar-help-about"));
        }
    }
    Ok(())
}

/// Opens the inline editor Find card and focuses its query or replacement field.
fn open_find_card(state: &mut WorkbenchState, replace: bool) {
    state.shell.menu_bar.close();
    let mut find = std::mem::take(&mut state.shell.w6.find_replace);
    if replace {
        find.open_replace();
    } else {
        find.open_find();
    }
    find.sync_to_w6(state);
    state.shell.w6.find_replace = find;
    state.shell.active_input = ActiveInput::EditorFind;
}
