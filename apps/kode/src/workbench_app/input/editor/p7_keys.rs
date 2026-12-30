// @author kongweiguang
#![deny(unsafe_code)]

//! Domain A advanced editor keybinding helpers split from `input/editor.rs` (`WP-P7-A-EDIT`).

use super::super::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_DOWN, VK_UP, with_notice};
use super::edit_entry;
use crate::workbench_app::messages::WorkbenchState;

const VK_A: u32 = 0x41;
const VK_D: u32 = 0x44;
const VK_I: u32 = 0x49;
const VK_J: u32 = 0x4A;
const VK_K: u32 = 0x4B;
const VK_L: u32 = 0x4C;
const VK_U: u32 = 0x55;
const VK_Z: u32 = 0x5A;
const VK_OEM_4: u32 = 0xDB;
const VK_OEM_5: u32 = 0xDC;
const VK_OEM_6: u32 = 0xDD;
const VK_OEM_PLUS: u32 = 0xBB;
const VK_OEM_MINUS: u32 = 0xBD;

/// Routes `Ctrl+Shift+{Z,\,L,J,K,D,U,[,],-,+}`, `Ctrl+Alt+{Up,Down}`, and `Shift+Alt+{A,I}`.
pub(super) fn handle_advanced_chord(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    if exact_mods == (MOD_CONTROL | MOD_ALT) {
        return handle_ctrl_alt_chord(state, virtual_key);
    }
    if exact_mods == (MOD_CONTROL | MOD_SHIFT) {
        return handle_ctrl_shift_chord(state, virtual_key);
    }
    if exact_mods == (MOD_SHIFT | MOD_ALT) {
        return handle_shift_alt_chord(state, virtual_key);
    }
    None
}

fn handle_ctrl_alt_chord(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_UP | VK_DOWN => {
            let down = virtual_key == VK_DOWN;
            let tab_w = edit_entry::active_tab_width(state);
            let extra_c = state.shell.w6.editor_extra_carets.clone();
            let extra_s = state.shell.w6.editor_extra_selections.clone();
            let res = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "editor busy".to_string())
                .and_then(|mut c| {
                    c.ensure_active_selection_set(&extra_c, &extra_s);
                    c.add_cursor_vertically_mc_tuple(down, tab_w)
                });
            match res {
                Ok((_, proj)) => {
                    edit_entry::sync_mc_projection(state, proj);
                    Some(true)
                }
                Err(_) => Some(false),
            }
        }
        _ => None,
    }
}

fn handle_ctrl_shift_chord(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_Z => {
            state.shell.suppress_ctrl_char = Some('z');
            Some(with_notice(state, |c| c.redo_active().map(|_| ())))
        }
        VK_D => {
            state.shell.suppress_ctrl_char = Some('d');
            Some(with_notice(state, |c| {
                c.duplicate_active_line().map(|_| ())
            }))
        }
        VK_J => {
            state.shell.suppress_ctrl_char = Some('j');
            Some(with_notice(state, |c| c.join_lines_active().map(|_| ())))
        }
        VK_K => {
            state.shell.suppress_ctrl_char = Some('k');
            Some(with_notice(state, |c| c.delete_active_lines().map(|_| ())))
        }
        VK_U => {
            state.shell.suppress_ctrl_char = Some('u');
            Some(with_notice(state, |c| {
                c.transform_case_active(kode_editor::edit_core::CaseTransform::Upper)
            }))
        }
        VK_OEM_4 => fold_cmd(state, crate::workbench_app::controller::fold_layout::FoldCommand::FoldAll),
        VK_OEM_6 => fold_cmd(state, crate::workbench_app::controller::fold_layout::FoldCommand::UnfoldAll),
        VK_OEM_MINUS => fold_cmd(state, crate::workbench_app::controller::fold_layout::FoldCommand::FoldCurrent),
        VK_OEM_PLUS => fold_cmd(state, crate::workbench_app::controller::fold_layout::FoldCommand::UnfoldCurrent),
        VK_OEM_5 => {
            state.shell.suppress_ctrl_char = Some('\\');
            Some(with_notice(state, |c| {
                c.jump_to_matching_bracket_active().map(|_| ())
            }))
        }
        VK_L => handle_select_all_occurrences(state),
        _ => None,
    }
}

fn fold_cmd(
    state: &mut WorkbenchState,
    cmd: crate::workbench_app::controller::fold_layout::FoldCommand,
) -> Option<bool> {
    Some(with_notice(state, |c| {
        let _ = c.apply_fold_command(cmd);
        Ok(())
    }))
}

fn handle_select_all_occurrences(state: &mut WorkbenchState) -> Option<bool> {
    state.shell.suppress_ctrl_char = Some('l');
    let extra_c = state.shell.w6.editor_extra_carets.clone();
    let extra_s = state.shell.w6.editor_extra_selections.clone();
    let res = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "editor busy".to_string())
        .and_then(|mut c| {
            c.ensure_active_selection_set(&extra_c, &extra_s);
            c.select_all_occurrences_mc_tuple()
        });
    match res {
        Ok((_, proj)) => {
            edit_entry::sync_mc_projection(state, proj);
            Some(true)
        }
        Err(_) => Some(false),
    }
}

fn handle_shift_alt_chord(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_UP => Some(with_notice(state, |c| c.move_active_lines_up().map(|_| ()))),
        VK_DOWN => Some(with_notice(state, |c| {
            c.move_active_lines_down().map(|_| ())
        })),
        VK_A => {
            state.shell.suppress_ctrl_char = Some('a');
            Some(with_notice(state, |c| {
                c.toggle_block_comment_active().map(|_| ())
            }))
        }
        VK_I => {
            let extra_c = state.shell.w6.editor_extra_carets.clone();
            let extra_s = state.shell.w6.editor_extra_selections.clone();
            let res = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "editor busy".to_string())
                .and_then(|mut c| {
                    c.ensure_active_selection_set(&extra_c, &extra_s);
                    c.add_cursors_to_line_ends_mc_tuple()
                });
            match res {
                Ok((_, proj)) => {
                    edit_entry::sync_mc_projection(state, proj);
                    Some(true)
                }
                Err(_) => Some(false),
            }
        }
        _ => None,
    }
}

/// Handles `Ctrl+D` according to the active keymap preset and user overrides in Editor scope.
///
/// The default desktop preset duplicates the active line or selection; VS Code preset selects
/// the next occurrence; Eclipse preset deletes the line. Commit/Git Log `Ctrl+D` routes earlier
/// and never reaches this handler.
pub(super) fn handle_ctrl_d(state: &mut WorkbenchState) -> bool {
    use super::super::keymap::{FocusScope, ResolvedKeyAction, resolve_chord};
    state.shell.suppress_ctrl_char = Some('d');
    match resolve_chord(
        state.shell.w6.keymap_preset,
        &state.shell.w6.keymap_overrides,
        FocusScope::Editor,
        "Ctrl+D",
    ) {
        Some(ResolvedKeyAction::DuplicateLine) => {
            with_notice(state, |c| c.duplicate_active_line().map(|_| ()))
        }
        Some(ResolvedKeyAction::DeleteLine) => {
            with_notice(state, |c| c.delete_active_lines().map(|_| ()))
        }
        _ => {
            let extra_c = state.shell.w6.editor_extra_carets.clone();
            let extra_s = state.shell.w6.editor_extra_selections.clone();
            let res = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "editor busy".to_string())
                .and_then(|mut c| {
                    c.ensure_active_selection_set(&extra_c, &extra_s);
                    c.add_next_occurrence_mc_tuple()
                });
            match res {
                Ok((added, proj)) => {
                    edit_entry::sync_mc_projection(state, proj);
                    added
                }
                Err(_) => false,
            }
        }
    }
}
