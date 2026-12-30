// @author kongweiguang
#![deny(unsafe_code)]

//! Route registration and reducer for terminal context menu, rename, close/paste confirms, and splits.

use kpui::kernel::RegisterError;
use kpui::platform::PlatformCommand;
use kpui::prelude::{AppSetup, Route, ValueState};

use super::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::emit::overlays::terminal_menu::TerminalContextAction;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};
use crate::workbench_app::terminal::layout_state::SplitAxis;

/// Raw route tag toggling the terminal context menu overlay open/closed.
pub(crate) const RAW_TOGGLE_MENU: u64 = 100;
/// Raw route tag dismissing the terminal context menu overlay.
pub(crate) const RAW_CLOSE_MENU: u64 = 101;
/// Raw route tag splitting the active terminal side-by-side (`Split Right`).
pub(crate) const RAW_SPLIT_VERTICAL: u64 = 102;
/// Raw route tag splitting the active terminal top-and-bottom (`Split Down`).
pub(crate) const RAW_SPLIT_HORIZONTAL: u64 = 103;
/// Raw route tag opening the interactive terminal find bar.
pub(crate) const RAW_FIND_OPEN: u64 = 104;
/// Raw route tag stepping to the previous terminal find match.
pub(crate) const RAW_FIND_PREV: u64 = 105;
/// Raw route tag stepping to the next terminal find match.
pub(crate) const RAW_FIND_NEXT: u64 = 106;
/// Raw route tag closing the terminal find bar.
pub(crate) const RAW_FIND_CLOSE: u64 = 107;
/// Raw route tag toggling the inline shell profile picker bar.
pub(crate) const RAW_TOGGLE_PROFILE_MENU: u64 = 108;
/// Raw route tag toggling case-sensitive search (`Aa`) in terminal find.
pub(crate) const RAW_FIND_TOGGLE_CASE: u64 = 109;
/// Raw route tag toggling regex search (`.*`) in terminal find.
pub(crate) const RAW_FIND_TOGGLE_REGEX: u64 = 110;
/// Raw route tag confirming a pending per-tab terminal close dialog.
pub(crate) const RAW_CONFIRM_CLOSE_OK: u64 = 111;
/// Raw route tag canceling a pending per-tab terminal close dialog.
pub(crate) const RAW_CONFIRM_CLOSE_CANCEL: u64 = 112;
/// Raw route tag confirming a pending multiline terminal paste dialog.
pub(crate) const RAW_CONFIRM_PASTE_OK: u64 = 113;
/// Raw route tag canceling a pending multiline terminal paste dialog.
pub(crate) const RAW_CONFIRM_PASTE_CANCEL: u64 = 114;
/// Raw route tag toggling "Don't ask again for this session" in the paste dialog.
pub(crate) const RAW_CONFIRM_PASTE_TOGGLE_SUPPRESS: u64 = 115;
/// Raw route tag restarting the active terminal shell in the same tab and working directory.
pub(crate) const RAW_RESTART_SESSION: u64 = 116;
/// Raw route tag snapping the active terminal mirror back to live bottom output.
pub(crate) const RAW_SCROLL_TO_BOTTOM: u64 = 117;
/// Raw route tag clearing retained scrollback history on the active terminal mirror.
pub(crate) const RAW_CLEAR_SCROLLBACK: u64 = 118;
/// Raw route tag opening Settings directly on the Terminal configuration page.
pub(crate) const RAW_OPEN_TERMINAL_SETTINGS: u64 = 119;
/// Base raw tag for `TerminalContextAction::ALL[idx]` menu dispatch.
pub(crate) const RAW_ACTION_BASE: u64 = 200;
/// Base raw tag for launching discovered shell profile `idx`.
pub(crate) const RAW_PROFILE_BASE: u64 = 300;
/// Base raw tag for closing the terminal session whose raw id follows the base.
pub(crate) const RAW_CLOSE_SESSION_BASE: u64 = 400;
/// Base raw tag for opening inline rename on the session whose raw id follows the base.
pub(crate) const RAW_RENAME_SESSION_BASE: u64 = 1_000_000;
/// Base raw tag for resetting split divider `idx` back to `0.5` on double-click.
pub(crate) const RAW_RESET_SPLIT_BASE: u64 = 2_000_000;
/// Base raw tag for opening the context menu scoped to a specific split terminal session.
pub(crate) const RAW_OPEN_MENU_FOR_SESSION_BASE: u64 = 3_000_000;

/// Registers the single multiplexed `Route<u64>` backing terminal context menu actions.
pub(super) fn register_terminal_g1_route(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<Route<u64>, RegisterError> {
    setup.route(WorkbenchMsg::TerminalG1Action)
}

/// Closes the terminal context menu overlay without disturbing active PTY sessions.
pub(super) fn close_menu(state: &WorkbenchState) {
    let _ = super::reduce::with_controller(state, |c| {
        c.terminal_slot_mut().set_menu_open(false);
        Ok(())
    });
}

/// Dispatches one terminal context menu, rename, close/paste confirmation, split, or find action.
pub(super) fn reduce_terminal_g1(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    if reduce_terminal_bar_action(state, raw)? {
        return Ok(());
    }
    if reduce_terminal_dialog_action(state, raw)? {
        return Ok(());
    }
    if reduce_terminal_menu_toggle(state, raw)? {
        return Ok(());
    }
    reduce_terminal_indexed_action(state, raw)
}

/// Handles opening, closing, and leaf-scoped toggling of the terminal context menu overlay.
fn reduce_terminal_menu_toggle(state: &mut WorkbenchState, raw: u64) -> Result<bool, String> {
    match raw {
        RAW_TOGGLE_MENU => {
            let mut opened = false;
            super::reduce::with_controller(state, |c| {
                let next = !c.terminal_slot_mut().is_menu_open();
                c.terminal_slot_mut().set_menu_open(next);
                opened = next;
                Ok(())
            })?;
            if opened {
                state.shell.active_input = ActiveInput::Terminal;
            }
            Ok(true)
        }
        RAW_CLOSE_MENU => {
            close_menu(state);
            Ok(true)
        }
        open_raw if open_raw >= RAW_OPEN_MENU_FOR_SESSION_BASE => {
            let id = kode_terminal::TerminalSessionId::new(open_raw - RAW_OPEN_MENU_FOR_SESSION_BASE);
            state.shell.active_input = ActiveInput::Terminal;
            super::reduce::with_controller(state, |c| {
                let slot = c.terminal_slot_mut();
                let _ = slot.switch_session(id);
                slot.set_menu_open(true);
                Ok(())
            })?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Dispatches indexed terminal split, rename, close, profile, and context menu actions.
fn reduce_terminal_indexed_action(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    match raw {
        reset_raw if reset_raw >= RAW_RESET_SPLIT_BASE => {
            let idx = (reset_raw - RAW_RESET_SPLIT_BASE) as usize;
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().reset_split_ratio(idx);
                Ok(())
            })?;
            Ok(())
        }
        rename_raw if rename_raw >= RAW_RENAME_SESSION_BASE => {
            let id = kode_terminal::TerminalSessionId::new(rename_raw - RAW_RENAME_SESSION_BASE);
            state.shell.active_input = ActiveInput::Terminal;
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().begin_rename_session(id);
                Ok(())
            })?;
            Ok(())
        }
        close_raw if close_raw >= RAW_CLOSE_SESSION_BASE => {
            let id = kode_terminal::TerminalSessionId::new(close_raw - RAW_CLOSE_SESSION_BASE);
            state.shell.active_input = ActiveInput::Terminal;
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().request_close_session(id);
                Ok(())
            })?;
            Ok(())
        }
        profile_raw if profile_raw >= RAW_PROFILE_BASE => {
            let idx = (profile_raw - RAW_PROFILE_BASE) as usize;
            let jsonc = state.shell.settings.jsonc_source.clone();
            state.shell.active_input = ActiveInput::Terminal;
            super::reduce::with_controller(state, |c| {
                c.terminal_slot_mut().apply_env_from_jsonc(&jsonc);
                let _ = c.terminal_slot_mut().open_shell_profile(idx);
                Ok(())
            })?;
            Ok(())
        }
        action_raw if action_raw >= RAW_ACTION_BASE => {
            let idx = (action_raw - RAW_ACTION_BASE) as usize;
            close_menu(state);
            let Some(&(action, _)) = TerminalContextAction::ALL.get(idx) else {
                return Ok(());
            };
            dispatch_context_action(state, action)
        }
        _ => Ok(()),
    }
}

fn reduce_terminal_dialog_action(state: &mut WorkbenchState, raw: u64) -> Result<bool, String> {
    match raw {
        RAW_CONFIRM_CLOSE_OK => {
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().confirm_pending_close();
                Ok(())
            })?;
            Ok(true)
        }
        RAW_CONFIRM_CLOSE_CANCEL => {
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().cancel_pending_close();
                Ok(())
            })?;
            Ok(true)
        }
        RAW_CONFIRM_PASTE_OK => {
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().confirm_pending_paste();
                Ok(())
            })?;
            Ok(true)
        }
        RAW_CONFIRM_PASTE_CANCEL => {
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().cancel_pending_paste();
                Ok(())
            })?;
            Ok(true)
        }
        RAW_CONFIRM_PASTE_TOGGLE_SUPPRESS => {
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().toggle_pending_paste_suppress();
                Ok(())
            })?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn reduce_terminal_bar_action(state: &mut WorkbenchState, raw: u64) -> Result<bool, String> {
    match raw {
        RAW_SPLIT_VERTICAL | RAW_SPLIT_HORIZONTAL => {
            state.shell.active_input = ActiveInput::Terminal;
            let axis = if raw == RAW_SPLIT_VERTICAL {
                SplitAxis::Vertical
            } else {
                SplitAxis::Horizontal
            };
            let jsonc = state.shell.settings.jsonc_source.clone();
            super::reduce::with_controller(state, |c| {
                c.terminal_slot_mut().apply_env_from_jsonc(&jsonc);
                c.terminal_slot_mut().split_active(axis);
                Ok(())
            })?;
            Ok(true)
        }
        RAW_FIND_OPEN => {
            state.shell.bottom.open = true;
            state.shell.bottom.active = PanelId::Terminal;
            state.shell.active_input = ActiveInput::Terminal;
            super::reduce::with_controller(state, |c| {
                let query = c.terminal_slot().selected_text().unwrap_or_default();
                c.terminal_slot_mut().open_find_with_query(query);
                Ok(())
            })?;
            Ok(true)
        }
        RAW_FIND_PREV | RAW_FIND_NEXT | RAW_FIND_CLOSE => {
            super::reduce::with_controller(state, |c| {
                match raw {
                    RAW_FIND_PREV => {
                        let _ = c.terminal_slot_mut().find_prev_match();
                    }
                    RAW_FIND_NEXT => {
                        let _ = c.terminal_slot_mut().find_next_match();
                    }
                    _ => c.terminal_slot_mut().close_find(),
                }
                Ok(())
            })?;
            Ok(true)
        }
        RAW_FIND_TOGGLE_CASE => {
            super::reduce::with_controller(state, |c| {
                c.terminal_slot_mut().toggle_find_case_sensitive();
                Ok(())
            })?;
            Ok(true)
        }
        RAW_FIND_TOGGLE_REGEX => {
            super::reduce::with_controller(state, |c| {
                c.terminal_slot_mut().toggle_find_regex();
                Ok(())
            })?;
            Ok(true)
        }
        RAW_TOGGLE_PROFILE_MENU => {
            super::reduce::with_controller(state, |c| {
                c.terminal_slot_mut().toggle_profile_menu();
                Ok(())
            })?;
            Ok(true)
        }
        _ => reduce_terminal_session_action(state, raw),
    }
}

/// Handles header toolbar actions for restarting the active session or adjusting scrollback.
fn reduce_terminal_session_action(state: &mut WorkbenchState, raw: u64) -> Result<bool, String> {
    match raw {
        RAW_RESTART_SESSION => {
            restart_active_terminal(state)?;
            Ok(true)
        }
        RAW_SCROLL_TO_BOTTOM => {
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().snap_active_to_bottom();
                Ok(())
            })?;
            Ok(true)
        }
        RAW_CLEAR_SCROLLBACK => {
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().clear_active_scrollback();
                Ok(())
            })?;
            Ok(true)
        }
        RAW_OPEN_TERMINAL_SETTINGS => {
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().close_profile_menu();
                Ok(())
            })?;
            super::settings_h3::settings_draft::open(state);
            super::settings_h3::settings_draft::select_legacy(state, 2);
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Applies configured environment overrides and restarts the active shell session in place.
fn restart_active_terminal(state: &mut WorkbenchState) -> Result<(), String> {
    let jsonc = state.shell.settings.jsonc_source.clone();
    state.shell.active_input = ActiveInput::Terminal;
    super::reduce::with_controller(state, |c| {
        c.terminal_slot_mut().apply_env_from_jsonc(&jsonc);
        c.terminal_slot_mut().restart_active().map(|_| ())
    })
}

fn dispatch_context_action(
    state: &mut WorkbenchState,
    action: TerminalContextAction,
) -> Result<(), String> {
    match action {
        TerminalContextAction::Copy
        | TerminalContextAction::Paste
        | TerminalContextAction::Find
        | TerminalContextAction::ClearBuffer => dispatch_edit_action(state, action),
        TerminalContextAction::SplitRight
        | TerminalContextAction::SplitDown
        | TerminalContextAction::RenameSession
        | TerminalContextAction::Restart
        | TerminalContextAction::CloseSession => dispatch_layout_action(state, action),
    }
}

fn dispatch_edit_action(
    state: &mut WorkbenchState,
    action: TerminalContextAction,
) -> Result<(), String> {
    match action {
        TerminalContextAction::Copy => {
            let mut copied = None;
            super::reduce::with_controller(state, |c| {
                copied = c.terminal_slot_mut().selected_text();
                Ok(())
            })?;
            if let Some(text) = copied {
                state
                    .pending_commands
                    .push(PlatformCommand::SetClipboardText { text });
            }
        }
        TerminalContextAction::Paste => {
            state
                .pending_commands
                .push(PlatformCommand::RequestClipboardText {
                    window: state.window_id,
                });
        }
        TerminalContextAction::Find => {
            state.shell.bottom.open = true;
            state.shell.bottom.active = PanelId::Terminal;
            state.shell.active_input = ActiveInput::Terminal;
            super::reduce::with_controller(state, |c| {
                let query = c.terminal_slot().selected_text().unwrap_or_default();
                c.terminal_slot_mut().open_find_with_query(query);
                Ok(())
            })?;
        }
        TerminalContextAction::ClearBuffer => {
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().clear_active_buffer();
                Ok(())
            })?;
        }
        _ => {}
    }
    Ok(())
}

fn dispatch_layout_action(
    state: &mut WorkbenchState,
    action: TerminalContextAction,
) -> Result<(), String> {
    let jsonc = state.shell.settings.jsonc_source.clone();
    match action {
        TerminalContextAction::SplitRight => {
            state.shell.active_input = ActiveInput::Terminal;
            super::reduce::with_controller(state, |c| {
                c.terminal_slot_mut().apply_env_from_jsonc(&jsonc);
                c.terminal_slot_mut().split_active(SplitAxis::Vertical);
                Ok(())
            })?;
        }
        TerminalContextAction::SplitDown => {
            state.shell.active_input = ActiveInput::Terminal;
            super::reduce::with_controller(state, |c| {
                c.terminal_slot_mut().apply_env_from_jsonc(&jsonc);
                c.terminal_slot_mut().split_active(SplitAxis::Horizontal);
                Ok(())
            })?;
        }
        TerminalContextAction::RenameSession => {
            state.shell.active_input = ActiveInput::Terminal;
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().begin_rename_active();
                Ok(())
            })?;
        }
        TerminalContextAction::Restart => {
            restart_active_terminal(state)?;
        }
        TerminalContextAction::CloseSession => {
            super::reduce::with_controller(state, |c| {
                let _ = c.terminal_slot_mut().request_close_active();
                Ok(())
            })?;
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn header_and_menu_restart_routes_invoke_restart_active() {
        let base = std::env::temp_dir().join(format!("kode_w24_g1_route_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&base);
        let controller = crate::workbench_app::controller::KodeWorkbench::new(&base)
            .unwrap_or_else(|e| panic!("open workspace failed: {e}"));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(controller)), kpui::types::WindowId::INVALID);

        let header_err = reduce_terminal_g1(&mut state, RAW_RESTART_SESSION);
        assert_eq!(header_err, Err("no active terminal session".to_string()));

        let restart_idx = TerminalContextAction::ALL
            .iter()
            .position(|(a, _)| *a == TerminalContextAction::Restart)
            .unwrap_or_else(|| panic!("Restart action missing from menu"));
        let menu_err = reduce_terminal_g1(&mut state, RAW_ACTION_BASE + restart_idx as u64);
        assert_eq!(menu_err, Err("no active terminal session".to_string()));
        assert_eq!(state.shell.active_input, ActiveInput::Terminal);
        let _ = std::fs::remove_dir_all(&base);
    }
}
