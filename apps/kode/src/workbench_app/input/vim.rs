// @author kongweiguang
#![deny(unsafe_code)]

//! Live Vim modal input routing through `KodeWorkbench::route_input`, Ex command execution,
//! and IME-safe `Insert -> Esc -> Normal` cleanup.

use kode_core::services::{InputDisposition, InputEvent};
use kode_editor::modal::{
    ExCommand, VIM_MODIFIER_ALT, VIM_MODIFIER_CONTROL, VIM_MODIFIER_META, VIM_MODIFIER_SHIFT,
    VimAction, VimInsertPosition, VimMode, VimMotion, VimOperator, VimTextObjectSpec,
    apply_ex_substitute, find_text_object_range, parse_ex_command,
};

use super::cursor_nav::{move_cursor, move_cursor_edge};
use super::filter::editor_owns_input;
use super::{MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT, VK_BACK, VK_ESCAPE, VK_RETURN, ime};
use crate::workbench_app::messages::WorkbenchState;

/// Routes a normalized `KeyInput` through `controller.route_input` when Vim mode is enabled.
///
/// Returns `None` immediately when Vim is disabled or the editor does not own focus so the
/// standard IDE input path pays zero overhead.
pub(super) fn try_handle_vim_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    if !editor_owns_input(state) || !vim_is_enabled(state) {
        return None;
    }
    let event = key_to_input_event(virtual_key, exact_mods)?;
    // On Escape / Ctrl+[ always clear active IME composition state cleanly.
    let is_escape =
        event.key == "Escape" || (event.modifiers & VIM_MODIFIER_CONTROL != 0 && event.key == "[");
    let was_insert = vim_mode(state) == VimMode::Insert;
    let (disposition, action) = {
        let controller = state.controller.try_borrow().ok()?;
        let disp = controller.route_input(&event);
        let act = controller.editor_composition().vim_take_action();
        (disp, act)
    };
    if is_escape {
        ime::clear_ime_state(state, None);
        return Some(true);
    }
    if was_insert && matches!(disposition, InputDisposition::Continue) {
        return None;
    }
    match disposition {
        InputDisposition::Continue => None,
        InputDisposition::Consumed | InputDisposition::Pending => Some(true),
        InputDisposition::Dispatch(_) => {
            if let Some(action) = action {
                execute_vim_action(state, action);
            }
            Some(true)
        }
    }
}

/// Routes plain committed text through `controller.route_input` outside Insert mode.
pub(super) fn try_handle_vim_text(state: &mut WorkbenchState, text: &str) -> Option<bool> {
    if !editor_owns_input(state) || !vim_is_enabled(state) {
        return None;
    }
    if vim_mode(state) == VimMode::Insert {
        return None;
    }
    let mut handled_any = false;
    for ch in text.chars() {
        if ch.is_control() {
            continue;
        }
        let mods = if ch.is_ascii_uppercase() {
            VIM_MODIFIER_SHIFT
        } else {
            0
        };
        let event = InputEvent {
            key: ch.to_string(),
            modifiers: mods,
        };
        let (disp, action) = {
            let Ok(controller) = state.controller.try_borrow() else {
                return Some(handled_any);
            };
            let d = controller.route_input(&event);
            let a = controller.editor_composition().vim_take_action();
            (d, a)
        };
        match disp {
            InputDisposition::Continue => {}
            InputDisposition::Consumed | InputDisposition::Pending => handled_any = true,
            InputDisposition::Dispatch(_) => {
                handled_any = true;
                if let Some(action) = action {
                    execute_vim_action(state, action);
                }
            }
        }
    }
    Some(handled_any)
}

fn vim_is_enabled(state: &WorkbenchState) -> bool {
    state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.editor_composition().vim_enabled())
}

fn vim_mode(state: &WorkbenchState) -> VimMode {
    state.controller.try_borrow().map_or(VimMode::Normal, |c| {
        c.editor_composition().vim_status().mode()
    })
}

fn key_to_input_event(virtual_key: u32, exact_mods: u16) -> Option<InputEvent> {
    let mut mods = 0_u8;
    if exact_mods & MOD_CONTROL != 0 {
        mods |= VIM_MODIFIER_CONTROL;
    }
    if exact_mods & MOD_ALT != 0 {
        mods |= VIM_MODIFIER_ALT;
    }
    if exact_mods & MOD_SHIFT != 0 {
        mods |= VIM_MODIFIER_SHIFT;
    }
    if exact_mods & MOD_META != 0 {
        mods |= VIM_MODIFIER_META;
    }
    let key = match virtual_key {
        VK_ESCAPE => "Escape".to_owned(),
        VK_RETURN => "Enter".to_owned(),
        VK_BACK => "Backspace".to_owned(),
        0x09 => "Tab".to_owned(),
        0xDB => "[".to_owned(),
        0x41..=0x5A => {
            let base = (virtual_key as u8 - 0x41 + b'a') as char;
            if mods & VIM_MODIFIER_SHIFT != 0
                && mods & (VIM_MODIFIER_CONTROL | VIM_MODIFIER_ALT) == 0
            {
                base.to_ascii_uppercase().to_string()
            } else {
                base.to_string()
            }
        }
        0x30..=0x39 => ((virtual_key as u8 - 0x30 + b'0') as char).to_string(),
        _ => return None,
    };
    Some(InputEvent {
        key,
        modifiers: mods,
    })
}

fn execute_vim_action(state: &mut WorkbenchState, action: VimAction) {
    match action {
        VimAction::Motion { motion, count } => apply_motion(state, motion, count.unwrap_or(1)),
        VimAction::Operator {
            operator,
            motion,
            count,
            linewise,
        } => {
            apply_operator(state, operator, motion, count, linewise);
        }
        VimAction::TextObjectOperator { operator, spec, .. } => {
            apply_text_object_operator(state, operator, spec);
        }
        VimAction::EnterInsert(pos) => apply_enter_insert(state, pos),
        VimAction::Undo => {
            let changed = super::with_notice(state, |c| c.undo_active().map(|_| ()));
            if changed { super::editor::edit_entry::sync_mc_from_controller(state); }
        }
        VimAction::Redo => {
            let changed = super::with_notice(state, |c| c.redo_active().map(|_| ()));
            if changed { super::editor::edit_entry::sync_mc_from_controller(state); }
        }
        VimAction::DeleteChar { count, before } => {
            for _ in 0..count.min(256) {
                let res = if before {
                    super::with_notice(state, |c| c.backspace_at_cursor().map(|_| ()))
                } else {
                    super::with_notice(state, |c| c.delete_forward_at_cursor().map(|_| ()))
                };
                if !res {
                    break;
                }
            }
        }
        VimAction::ExCommand(raw) => execute_ex_command(state, &raw),
        _ => {}
    }
}

fn apply_motion(state: &mut WorkbenchState, motion: VimMotion, count: u32) {
    let steps = i64::from(count.clamp(1, 10_000));
    match motion {
        VimMotion::Left => {
            let _ = move_cursor(state, 0, -steps);
        }
        VimMotion::Right => {
            let _ = move_cursor(state, 0, steps);
        }
        VimMotion::Down => {
            let _ = move_cursor(state, steps, 0);
        }
        VimMotion::Up => {
            let _ = move_cursor(state, -steps, 0);
        }
        VimMotion::LineStart | VimMotion::FirstNonBlank => {
            let _ = move_cursor_edge(state, false);
        }
        VimMotion::LineEnd => {
            let _ = move_cursor_edge(state, true);
        }
        VimMotion::HalfPageDown => {
            let _ = move_cursor(state, 12 * steps, 0);
        }
        VimMotion::HalfPageUp => {
            let _ = move_cursor(state, -12 * steps, 0);
        }
        VimMotion::PageDown => {
            let _ = move_cursor(state, 24 * steps, 0);
        }
        VimMotion::PageUp => {
            let _ = move_cursor(state, -24 * steps, 0);
        }
        VimMotion::DocumentStart => {
            let _ = move_cursor(state, -1_000_000, 0);
        }
        VimMotion::DocumentEnd => {
            let _ = move_cursor(state, 1_000_000, 0);
        }
        VimMotion::WordForward | VimMotion::BigWordForward => {
            let _ = move_cursor(state, 0, 4 * steps);
        }
        VimMotion::WordBackward | VimMotion::BigWordBackward => {
            let _ = move_cursor(state, 0, -4 * steps);
        }
        VimMotion::WordEnd | VimMotion::BigWordEnd => {
            let _ = move_cursor(state, 0, 3 * steps);
        }
        _ => {}
    }
}

fn apply_operator(
    state: &mut WorkbenchState,
    operator: VimOperator,
    motion: Option<VimMotion>,
    _count: u32,
    linewise: bool,
) {
    match (operator, motion, linewise) {
        (VimOperator::Delete | VimOperator::Change, None, true) => {
            let _ = super::with_notice(state, |c| c.delete_active_lines().map(|_| ()));
        }
        (VimOperator::Delete | VimOperator::Change, Some(VimMotion::WordForward), false) => {
            let _ = super::with_notice(state, |c| c.delete_forward_at_cursor().map(|_| ()));
        }
        (VimOperator::Delete | VimOperator::Change, Some(VimMotion::LineEnd), false) => {
            let _ = move_cursor_edge(state, true);
        }
        (VimOperator::ToggleComment, _, _) => {
            let _ = super::with_notice(state, |c| c.toggle_line_comment_active().map(|_| ()));
        }
        _ => {}
    }
}

fn apply_text_object_operator(
    state: &mut WorkbenchState,
    operator: VimOperator,
    spec: VimTextObjectSpec,
) {
    if !matches!(operator, VimOperator::Delete | VimOperator::Change) {
        return;
    }
    let _ = super::with_notice(state, |c| {
        let text = c.active_buffer_text()?;
        let cursor = c.active_view_state().offset as usize;
        let Some((start, end)) = find_text_object_range(&text, cursor, spec) else {
            return Ok(());
        };
        if start < end {
            c.select_byte_range(start as u64, end as u64);
            c.replace_selection_or_insert("")?;
        }
        Ok(())
    });
}

fn apply_enter_insert(state: &mut WorkbenchState, pos: VimInsertPosition) {
    match pos {
        VimInsertPosition::AfterCursor => {
            let _ = move_cursor(state, 0, 1);
        }
        VimInsertPosition::LineStart => {
            let _ = move_cursor_edge(state, false);
        }
        VimInsertPosition::LineEnd => {
            let _ = move_cursor_edge(state, true);
        }
        VimInsertPosition::OpenBelow => {
            let _ = move_cursor_edge(state, true);
            let _ = super::with_notice(state, |c| c.insert_text_at_cursor("\n").map(|_| ()));
        }
        VimInsertPosition::OpenAbove => {
            let _ = move_cursor_edge(state, false);
            let _ = super::with_notice(state, |c| c.insert_text_at_cursor("\n").map(|_| ()));
            let _ = move_cursor(state, -1, 0);
        }
        VimInsertPosition::BeforeCursor | _ => {}
    }
}

fn execute_ex_command(state: &mut WorkbenchState, raw: &str) {
    let parsed = match parse_ex_command(raw) {
        Ok(cmd) => cmd,
        Err(err) => {
            state.shell.notice = Some(err);
            return;
        }
    };
    match parsed {
        ExCommand::Write => {
            let _ = super::with_notice(state, |c| c.execute_command("kode.save"));
        }
        ExCommand::Quit { .. } => {
            let _ = super::with_notice(state, |c| c.execute_command("kode.closeTab"));
        }
        ExCommand::WriteQuit => {
            let _ = super::with_notice(state, |c| {
                c.execute_command("kode.save")?;
                c.execute_command("kode.closeTab")
            });
        }
        ExCommand::QuitAll { .. } => {
            state.shell.notice = Some(crate::workbench_app::i18n::tr("editor-vim-qa-requested"));
        }
        ExCommand::EditPath(path) => {
            let _ = super::with_notice(state, |c| c.open_file(&path).map(|_| ()));
        }
        ExCommand::GoToLine(target_line) => {
            let cur = state
                .controller
                .try_borrow()
                .map_or(1, |c| c.cursor_line_1based());
            let delta = target_line as i64 - cur as i64;
            let _ = move_cursor(state, delta, 0);
        }
        ExCommand::Substitute(spec) => {
            let result = super::with_notice(state, |c| {
                let text = c.active_buffer_text()?;
                let (updated, count) = apply_ex_substitute(&text, &spec, c.cursor_line_1based())?;
                if count > 0 {
                    c.select_all_active();
                    c.replace_selection_or_insert(&updated)?;
                }
                Ok(())
            });
            if result && state.shell.notice.is_none() {
                state.shell.notice = Some(crate::workbench_app::i18n::tr("editor-vim-ex-sub-done"));
            }
        }
        ExCommand::Unknown(cmd) => {
            state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
                "editor-vim-unknown-ex",
                &[("cmd", kode_core::i18n::ArgValue::Str(&cmd))],
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::num::NonZeroU32;
    use std::rc::Rc;

    use kpui::prelude::WindowId;

    use super::*;
    use crate::workbench_app::controller::KodeWorkbench;

    fn make_vim_state() -> (WorkbenchState, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "kode-wp-f5-vim-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.rs"), "fn alpha() {}\nfoo bar foo\n").unwrap();
        let mut wb = KodeWorkbench::new(&dir).unwrap();
        wb.open_file("main.rs").unwrap();
        wb.set_vim_enabled(true);
        let state =
            WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::new(1, NonZeroU32::MIN));
        (state, dir)
    }

    #[test]
    fn vim_mode_routed_through_controller_input_pipeline() {
        let (mut state, dir) = make_vim_state();
        assert_eq!(try_handle_vim_text(&mut state, "j"), Some(true));
        assert_eq!(try_handle_vim_text(&mut state, "w"), Some(true));
        // `d`, `i`, `w` forms the `diw` inner-word delete text object and stays in Normal.
        assert_eq!(try_handle_vim_text(&mut state, "d"), Some(true));
        assert_eq!(try_handle_vim_text(&mut state, "i"), Some(true));
        assert_eq!(try_handle_vim_text(&mut state, "w"), Some(true));
        assert_eq!(vim_mode(&state), VimMode::Normal);
        let after_diw = state.controller.borrow().active_buffer_text().unwrap();
        assert!(!after_diw.contains("bar"));
        // Entering Insert with `i` delegates text typing and returns to Normal on Escape.
        assert_eq!(try_handle_vim_text(&mut state, "i"), Some(true));
        assert_eq!(vim_mode(&state), VimMode::Insert);
        assert_eq!(try_handle_vim_text(&mut state, "w"), None);
        assert_eq!(try_handle_vim_key(&mut state, VK_ESCAPE, 0), Some(true));
        assert_eq!(vim_mode(&state), VimMode::Normal);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vim_insert_ime_escape_leaves_zero_residual_preedit() {
        let (mut state, dir) = make_vim_state();
        assert_eq!(try_handle_vim_text(&mut state, "i"), Some(true));
        assert_eq!(vim_mode(&state), VimMode::Insert);
        state.ime_composing = true;
        state.ime_composition = Some(kpui::types::ImeComposition::new(
            "你好".to_owned(),
            0..6,
            vec![(0..6, 0)],
        ));
        assert_eq!(try_handle_vim_key(&mut state, VK_ESCAPE, 0), Some(true));
        assert_eq!(vim_mode(&state), VimMode::Normal);
        assert!(!state.ime_composing);
        assert!(state.ime_composition.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vim_ex_substitute_is_single_undo_transaction() {
        let (mut state, dir) = make_vim_state();
        // Type `:%s/foo/bar/g<Enter>` through the real Vim pipeline.
        assert_eq!(try_handle_vim_text(&mut state, ":%s/foo/bar/g"), Some(true));
        assert_eq!(vim_mode(&state), VimMode::Command);
        assert_eq!(try_handle_vim_key(&mut state, VK_RETURN, 0), Some(true));
        assert_eq!(vim_mode(&state), VimMode::Normal);
        let after = state.controller.borrow().active_buffer_text().unwrap();
        assert_eq!(after, "fn alpha() {}\nbar bar bar\n");
        // Single Undo rolls back the entire Ex substitute atomically.
        assert_eq!(try_handle_vim_text(&mut state, "u"), Some(true));
        let undone = state.controller.borrow().active_buffer_text().unwrap();
        assert_eq!(undone, "fn alpha() {}\nfoo bar foo\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
