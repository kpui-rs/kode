// @author kongweiguang
#![deny(unsafe_code)]

//! Domain A advanced editor keybinding helpers split from `input/editor.rs` (`WP-P7-A-EDIT`).

use super::super::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, with_notice};
use crate::workbench_app::messages::WorkbenchState;

const VK_A: u32 = 0x41;
const VK_J: u32 = 0x4A;
const VK_L: u32 = 0x4C;
const VK_U: u32 = 0x55;
const VK_Z: u32 = 0x5A;
const VK_OEM_4: u32 = 0xDB;
const VK_OEM_5: u32 = 0xDC;
const VK_OEM_6: u32 = 0xDD;
const VK_OEM_PLUS: u32 = 0xBB;
const VK_OEM_MINUS: u32 = 0xBD;

/// Routes `Ctrl+Shift+{Z,\,L,J,U,[,]} ` and `Shift+Alt+A` editor shortcuts.
pub(super) fn handle_advanced_chord(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    if exact_mods == (MOD_CONTROL | MOD_SHIFT) {
        return match virtual_key {
            VK_Z => {
                state.shell.suppress_ctrl_char = Some('z');
                Some(with_notice(state, |c| c.redo_active().map(|_| ())))
            }
            VK_J => {
                state.shell.suppress_ctrl_char = Some('j');
                Some(with_notice(state, |c| c.join_lines_active().map(|_| ())))
            }
            VK_U => {
                state.shell.suppress_ctrl_char = Some('u');
                Some(with_notice(state, |c| {
                    c.transform_case_active(kode_editor::edit_core::CaseTransform::Upper)
                }))
            }
            VK_OEM_4 => {
                Some(with_notice(state, |c| {
                    let _ = c.apply_fold_command(
                        crate::workbench_app::controller::fold_layout::FoldCommand::FoldAll,
                    );
                    Ok(())
                }))
            }
            VK_OEM_6 => {
                Some(with_notice(state, |c| {
                    let _ = c.apply_fold_command(
                        crate::workbench_app::controller::fold_layout::FoldCommand::UnfoldAll,
                    );
                    Ok(())
                }))
            }
            VK_OEM_MINUS => Some(with_notice(state, |c| {
                let _ = c.apply_fold_command(
                    crate::workbench_app::controller::fold_layout::FoldCommand::FoldCurrent,
                );
                Ok(())
            })),
            VK_OEM_PLUS => Some(with_notice(state, |c| {
                let _ = c.apply_fold_command(
                    crate::workbench_app::controller::fold_layout::FoldCommand::UnfoldCurrent,
                );
                Ok(())
            })),
            VK_OEM_5 => {
                state.shell.suppress_ctrl_char = Some('\\');
                Some(with_notice(state, |c| {
                    c.jump_to_matching_bracket_active().map(|_| ())
                }))
            }
            VK_L => {
                state.shell.suppress_ctrl_char = Some('l');
                let mut extras = std::mem::take(&mut state.shell.w6.editor_extra_carets);
                let handled = state
                    .controller
                    .try_borrow_mut()
                    .map_err(|_| "editor busy".to_string())
                    .and_then(|mut c| c.select_all_occurrences_active(&mut extras))
                    .is_ok();
                state.shell.w6.editor_extra_carets = extras;
                state.shell.w6.multi_cursor_count =
                    1 + state.shell.w6.editor_extra_carets.len();
                Some(handled)
            }
            _ => None,
        };
    }
    if exact_mods == (MOD_SHIFT | MOD_ALT) && virtual_key == VK_A {
        state.shell.suppress_ctrl_char = Some('a');
        return Some(with_notice(state, |c| {
            c.toggle_block_comment_active().map(|_| ())
        }));
    }
    None
}

/// Handles `Ctrl+D`: adds next occurrence when text is selected, otherwise duplicates the line.
pub(super) fn handle_ctrl_d(state: &mut WorkbenchState) -> bool {
    state.shell.suppress_ctrl_char = Some('d');
    let has_selection = state
        .controller
        .try_borrow()
        .ok()
        .is_some_and(|c| c.active_view_state().selection_range().is_some());
    if has_selection {
        let mut extras = std::mem::take(&mut state.shell.w6.editor_extra_carets);
        let handled = state
            .controller
            .try_borrow_mut()
            .ok()
            .and_then(|mut c| c.add_next_occurrence_active(&mut extras).ok())
            .unwrap_or(false);
        state.shell.w6.editor_extra_carets = extras;
        state.shell.w6.multi_cursor_count = 1 + state.shell.w6.editor_extra_carets.len();
        handled
    } else {
        with_notice(state, |c| c.duplicate_active_line().map(|_| ()))
    }
}
