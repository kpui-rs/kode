// @author kongweiguang
#![deny(unsafe_code)]

//! Domain A advanced editor keybinding helpers split from `input/editor.rs` (`WP-P7-A-EDIT`).

use super::super::keymap::{FocusScope, ResolvedKeyAction, resolve_chord};
use super::super::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_DOWN, VK_UP, with_notice};
use super::edit_entry;
use crate::workbench_app::emit::bottom::problems::collapse_diagnostic_message;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::lsp::sync::DiagnosticSeverityKind;
use crate::workbench_app::lsp::sync::hover_query::DiagnosticHoverInfo;
use crate::workbench_app::messages::WorkbenchState;

const VK_F2: u32 = 0x71;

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
        0x25 | 0x27 => {
            if !state
                .controller
                .try_borrow()
                .is_ok_and(|c| c.split_layout().split_active)
            {
                return None;
            }
            let forward = virtual_key == 0x27;
            Some(with_notice(state, |c| {
                if forward {
                    c.focus_next_pane()
                } else {
                    c.focus_prev_pane()
                }
            }))
        }
        _ => None,
    }
}

fn handle_ctrl_shift_chord(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    match virtual_key {
        VK_Z => {
            state.shell.suppress_ctrl_char = Some('z');
            let handled = with_notice(state, |c| c.redo_active().map(|_| ()));
            if handled {
                edit_entry::sync_mc_from_controller(state);
            }
            Some(handled)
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
        VK_OEM_4 => fold_cmd(state, '[', crate::workbench_app::controller::fold_layout::FoldCommand::FoldAll),
        VK_OEM_6 => fold_cmd(state, ']', crate::workbench_app::controller::fold_layout::FoldCommand::UnfoldAll),
        VK_OEM_MINUS => fold_cmd(state, '-', crate::workbench_app::controller::fold_layout::FoldCommand::FoldCurrent),
        VK_OEM_PLUS => fold_cmd(state, '=', crate::workbench_app::controller::fold_layout::FoldCommand::UnfoldCurrent),
        VK_OEM_5 => {
            state.shell.suppress_ctrl_char = Some('\\');
            Some(with_notice(state, |c| {
                c.jump_to_matching_bracket_active().map(|_| ())
            }))
        }
        VK_L => handle_select_all_occurrences_with_suppress(state, 'l'),
        _ => None,
    }
}

fn fold_cmd(
    state: &mut WorkbenchState,
    suppress_ch: char,
    cmd: crate::workbench_app::controller::fold_layout::FoldCommand,
) -> Option<bool> {
    // Prevent Windows from forwarding a translated character for Ctrl+Shift fold chords.
    state.shell.suppress_ctrl_char = Some(suppress_ch);
    Some(with_notice(state, |c| {
        let _ = c.apply_fold_command(cmd);
        Ok(())
    }))
}

pub(in crate::workbench_app::input) fn handle_select_all_occurrences_with_suppress(
    state: &mut WorkbenchState,
    suppress_ch: char,
) -> Option<bool> {
    state.shell.suppress_ctrl_char = Some(suppress_ch);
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
    state.shell.suppress_ctrl_char = Some('d');
    match resolve_chord(
        state.shell.w6.keymap_preset,
        &state.shell.w6.keymap_overrides,
        FocusScope::Editor,
        "Ctrl+D",
    ) {
        Some(ResolvedKeyAction::DuplicateLine) => {
            if edit_entry::has_multi_cursors(state) {
                edit_entry::dispatch_multicursor_command(
                    state,
                    kode_editor::multicursor::MultiCursorCommand::Duplicate,
                    edit_entry::McDispatchFlags::LITERAL_ATOMIC,
                )
            } else {
                with_notice(state, |c| c.duplicate_active_line().map(|_| ()))
            }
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

/// Routes Editor-scoped `F2` / `Shift+F2` to Next/Previous Diagnostic jump, preserving
/// keymap presets that explicitly bind `F2` to symbol Rename (such as the VS Code preset).
///
/// Explorer `F2` file rename and Git Log `F2` commit-message edit route earlier in
/// `route_panel_key` and never invoke this handler.
pub(in crate::workbench_app::input) fn handle_diagnostic_jump_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
) -> Option<bool> {
    if virtual_key != VK_F2 {
        return None;
    }
    if exact_mods == 0 {
        if resolve_chord(
            state.shell.w6.keymap_preset,
            &state.shell.w6.keymap_overrides,
            FocusScope::Editor,
            "F2",
        ) == Some(ResolvedKeyAction::Rename)
        {
            return Some(super::super::diff_lsp_events::handle_rename_preview(state));
        }
        return Some(jump_diagnostic(state, true));
    }
    if exact_mods == MOD_SHIFT {
        return Some(jump_diagnostic(state, false));
    }
    None
}

/// Selects the next or previous diagnostic prioritizing Errors whenever any error exists.
///
/// Returns `(selected_index_in_pool, pool_len, &DiagnosticHoverInfo)` after sorting by
/// `(line, start_col)` and wrapping smoothly at both ends of the file.
#[must_use]
pub(crate) fn select_diagnostic_jump_target(
    diags: &[DiagnosticHoverInfo],
    current_line_1based: u64,
    current_col_byte: u64,
    forward: bool,
) -> Option<(usize, usize, DiagnosticHoverInfo)> {
    if diags.is_empty() {
        return None;
    }
    let has_errors = diags
        .iter()
        .any(|d| d.severity == DiagnosticSeverityKind::Error);
    let mut pool: Vec<&DiagnosticHoverInfo> = diags
        .iter()
        .filter(|d| !has_errors || d.severity == DiagnosticSeverityKind::Error)
        .collect();
    pool.sort_by_key(|d| (d.line, d.start_col));
    let cur = (current_line_1based, current_col_byte);
    let idx = if forward {
        pool.iter()
            .position(|d| (d.line, d.start_col) > cur)
            .unwrap_or(0)
    } else {
        pool.iter()
            .rposition(|d| (d.line, d.start_col) < cur)
            .unwrap_or(pool.len() - 1)
    };
    Some((idx, pool.len(), pool[idx].clone()))
}

/// Jumps the active editor caret to the next (`forward=true`) or previous diagnostic and
/// vertically centers the viewport, showing a subtle status notice when none exist.
pub(crate) fn jump_diagnostic(state: &mut WorkbenchState, forward: bool) -> bool {
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    let diags = controller.active_doc_diagnostics();
    let cur_offset = controller.active_view_state().offset;
    let (cur_line, cur_col_byte) = controller.active_tab().map_or((1, 0), |tab| {
        let buf = tab.buffer();
        let line_idx = buf
            .offset_to_line_col(kode_buffer::ByteOffset(cur_offset))
            .map_or(0, |lc| lc.line);
        let line_start = buf
            .line_to_offset(line_idx)
            .unwrap_or(kode_buffer::ByteOffset::ZERO)
            .0;
        (line_idx + 1, cur_offset.saturating_sub(line_start))
    });
    let Some((idx, total, target)) =
        select_diagnostic_jump_target(&diags, cur_line, cur_col_byte, forward)
    else {
        drop(controller);
        state.shell.notice = Some(tr("cmd-problems-none-in-file"));
        return true;
    };
    let offset = controller.active_tab().map_or(0, |tab| {
        let buf = tab.buffer();
        let zero_line = target
            .line
            .saturating_sub(1)
            .min(buf.line_count().saturating_sub(1));
        let line_start = buf
            .line_to_offset(zero_line)
            .unwrap_or(kode_buffer::ByteOffset::ZERO)
            .0;
        let next_start = buf
            .line_to_offset(zero_line.saturating_add(1))
            .map_or(buf.len(), |o| o.0);
        line_start.saturating_add(target.start_col.min(next_start.saturating_sub(line_start)))
    });
    controller.clear_active_selection();
    controller.set_active_cursor_offset(offset);
    controller.center_active_cursor_in_viewport();
    drop(controller);
    let msg = collapse_diagnostic_message(&target.message);
    let notice = match target.source_code_badge() {
        Some(badge) => format!("[{badge}] {msg} ({}/{total})", idx + 1),
        None => format!("{msg} ({}/{total})", idx + 1),
    };
    state.shell.notice = Some(notice);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diag(line: u64, start_col: u64, severity: DiagnosticSeverityKind, msg: &str) -> DiagnosticHoverInfo {
        DiagnosticHoverInfo {
            line,
            start_col,
            end_col: start_col + 3,
            severity,
            source: Some("rustc".to_owned()),
            code: Some("E0308".to_owned()),
            message: msg.to_owned(),
        }
    }

    #[test]
    fn f2_prioritizes_errors_first_and_wraps_forward_and_backward() {
        let diags = vec![
            diag(2, 0, DiagnosticSeverityKind::Warning, "warn-1"),
            diag(5, 4, DiagnosticSeverityKind::Error, "err-1"),
            diag(12, 2, DiagnosticSeverityKind::Error, "err-2"),
            diag(20, 0, DiagnosticSeverityKind::Info, "info-1"),
        ];
        // Forward from top skips warning and lands on first error.
        let (idx, total, t) = select_diagnostic_jump_target(&diags, 1, 0, true)
            .unwrap_or_else(|| panic!("expected target"));
        assert_eq!((idx, total, t.line, t.start_col), (0, 2, 5, 4));
        // Forward from err-1 lands on err-2.
        let (idx, _, t) = select_diagnostic_jump_target(&diags, 5, 4, true)
            .unwrap_or_else(|| panic!("expected target"));
        assert_eq!((idx, t.line), (1, 12));
        // Forward past err-2 wraps cleanly to err-1.
        let (idx, _, t) = select_diagnostic_jump_target(&diags, 12, 2, true)
            .unwrap_or_else(|| panic!("expected target"));
        assert_eq!((idx, t.line), (0, 5));
        // Backward from err-1 wraps cleanly to err-2.
        let (idx, _, t) = select_diagnostic_jump_target(&diags, 5, 4, false)
            .unwrap_or_else(|| panic!("expected target"));
        assert_eq!((idx, t.line), (1, 12));
    }

    #[test]
    fn f2_cycles_warnings_when_no_errors_exist_and_returns_none_when_empty() {
        let warnings = vec![
            diag(3, 1, DiagnosticSeverityKind::Warning, "w1"),
            diag(9, 0, DiagnosticSeverityKind::Info, "i1"),
        ];
        let (idx, total, t) = select_diagnostic_jump_target(&warnings, 3, 1, true)
            .unwrap_or_else(|| panic!("expected target"));
        assert_eq!((idx, total, t.line), (1, 2, 9));
        let (idx, _, t) = select_diagnostic_jump_target(&warnings, 1, 0, false)
            .unwrap_or_else(|| panic!("expected target"));
        assert_eq!((idx, t.line), (1, 9));
        assert!(select_diagnostic_jump_target(&[], 1, 0, true).is_none());
    }

    #[test]
    fn ctrl_shift_fold_shortcuts_toggle_regions_without_breaking_ctrl_ui_zoom() {
        use kpui::platform::PlatformEvent;
        use kpui::prelude::WindowId;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-w40-fold-keys-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let src = "fn outer() {\n    if true {\n        let a = 1;\n        let b = 2;\n    }\n}\n";
        std::fs::write(dir.join("fold.rs"), src).unwrap_or_else(|e| panic!("write: {e}"));
        let mut wb = crate::workbench_app::controller::KodeWorkbench::new(&dir)
            .unwrap_or_else(|e| panic!("wb: {e}"));
        wb.open_file("fold.rs").unwrap_or_else(|e| panic!("open: {e}"));
        let _ = wb.flush_deferred_analysis();
        wb.place_cursor_at_byte(src.find("let a").unwrap_or(0) as u64, false);
        let mut state = WorkbenchState::new(
            std::rc::Rc::new(std::cell::RefCell::new(wb)),
            WindowId::INVALID,
        );
        state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::Editor;
        let key_ev = |vk: u32, mods: u16| PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: vk,
            pressed: true,
            modifiers: mods,
        };
        let cs = MOD_CONTROL | MOD_SHIFT;

        // Ctrl+Shift+- folds enclosing `if` region.
        assert!(super::super::super::handle_platform_event(&mut state, &key_ev(VK_OEM_MINUS, cs)));
        assert_eq!(state.shell.suppress_ctrl_char, Some('-'));
        assert!(state.controller.borrow().active_folding().is_line_hidden(2));
        assert!(!state.controller.borrow().active_folding().is_line_hidden(1));

        // Ctrl+Shift+= unfolds enclosing `if` region.
        assert!(super::super::super::handle_platform_event(&mut state, &key_ev(VK_OEM_PLUS, cs)));
        assert_eq!(state.shell.suppress_ctrl_char, Some('='));
        assert!(!state.controller.borrow().active_folding().is_line_hidden(2));

        // Ctrl+Shift+[ folds all regions; Ctrl+Shift+] unfolds all regions.
        assert!(super::super::super::handle_platform_event(&mut state, &key_ev(VK_OEM_4, cs)));
        assert_eq!(state.shell.suppress_ctrl_char, Some('['));
        assert!(state.controller.borrow().active_folding().is_line_hidden(1));
        assert!(state.controller.borrow().active_folding().is_line_hidden(2));
        assert!(super::super::super::handle_platform_event(&mut state, &key_ev(VK_OEM_6, cs)));
        assert_eq!(state.shell.suppress_ctrl_char, Some(']'));
        assert!(!state.controller.borrow().active_folding().is_line_hidden(1));
        assert!(!state.controller.borrow().active_folding().is_line_hidden(2));

        // Plain Ctrl+= / Ctrl+- / Ctrl+0 still drive Global UI Zoom without regression.
        assert!(super::super::super::handle_platform_event(&mut state, &key_ev(VK_OEM_PLUS, MOD_CONTROL)));
        assert_eq!(state.shell.w6.ui_zoom_pct, Some(110));
        assert!(super::super::super::handle_platform_event(&mut state, &key_ev(VK_OEM_MINUS, MOD_CONTROL)));
        assert_eq!(state.shell.w6.ui_zoom_pct, None);
        assert!(super::super::super::handle_platform_event(&mut state, &key_ev(VK_OEM_PLUS, MOD_CONTROL)));
        assert_eq!(state.shell.w6.ui_zoom_pct, Some(110));
        assert!(super::super::super::handle_platform_event(&mut state, &key_ev(0x30, MOD_CONTROL)));
        assert_eq!(state.shell.w6.ui_zoom_pct, None);

        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
