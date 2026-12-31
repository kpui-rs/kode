// @author kongweiguang
#![deny(unsafe_code)]

//! Unified editor editing entrypoints routing through `SelectionSet::edit_each`, `WrapMode::Word`,
//! smart pairs, Tab/Shift+Tab indent/outdent, and non-coalescing IME phrase commits.

use kode_editor::multicursor::MultiCursorCommand;

use super::super::{VK_BACK, VK_ESCAPE, VK_RETURN, with_notice};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

/// Resolves the active `tab_size` setting (2, 4, or 8).
pub(super) const fn active_tab_width(state: &WorkbenchState) -> usize {
    match state.shell.settings.tab_size {
        2 => 2,
        8 => 8,
        _ => 4,
    }
}

/// Computes the active word-wrap column budget when `word_wrap` is enabled.
pub(super) fn active_wrap_columns(state: &WorkbenchState) -> Option<usize> {
    state.shell.settings.word_wrap.then(|| {
        crate::workbench_app::emit::editor_columns_for(
            state.shell.viewport_width,
            crate::workbench_app::shell_state::SideDockVisibility {
                left: state.shell.left.open,
                right: state.shell.right.open,
            },
        )
    })
}

/// Synchronizes a multi-cursor projection tuple into the read-only `shell.w6` display mirrors.
pub(crate) fn sync_mc_projection(
    state: &mut WorkbenchState,
    proj: (usize, Vec<u64>, Vec<(u64, u64)>),
) {
    state.shell.w6.multi_cursor_count = proj.0.max(1);
    state.shell.w6.editor_extra_carets = proj.1;
    state.shell.w6.editor_extra_selections = proj.2;
}

/// Pulls the controller's authoritative `SelectionSet` projection into `shell.w6` mirrors.
pub(crate) fn sync_mc_from_controller(state: &mut WorkbenchState) {
    let Ok(controller) = state.controller.try_borrow() else {
        return;
    };
    let proj = controller.active_multicursor_projection().into_tuple();
    drop(controller);
    sync_mc_projection(state, proj);
}

/// Returns whether multiple cursors or secondary selections are active in shell state.
pub(super) fn has_multi_cursors(state: &WorkbenchState) -> bool {
    state.shell.w6.multi_cursor_count > 1
        || !state.shell.w6.editor_extra_carets.is_empty()
        || !state.shell.w6.editor_extra_selections.is_empty()
}

/// Execution mode flags for [`dispatch_multicursor_command`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct McDispatchFlags {
    pub(super) auto_pairs: bool,
    pub(super) non_coalescing: bool,
}

impl McDispatchFlags {
    pub(super) const EDIT_ATOMIC: Self = Self {
        auto_pairs: true,
        non_coalescing: true,
    };
    pub(super) const LITERAL_ATOMIC: Self = Self {
        auto_pairs: false,
        non_coalescing: true,
    };
}

/// Target edge and selection mode for Home/End navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineEdgeMove {
    Home,
    End,
    ExtendHome,
    ExtendEnd,
}

/// Executes one `MultiCursorCommand` through `SelectionSet::edit_each` as a single atomic Undo step.
pub(super) fn dispatch_multicursor_command(
    state: &mut WorkbenchState,
    command: MultiCursorCommand,
    flags: McDispatchFlags,
) -> bool {
    let tab_width = active_tab_width(state);
    let indent_use_tabs = state.shell.statusbar_picker.indent_use_tabs;
    let extra_carets = state.shell.w6.editor_extra_carets.clone();
    let extra_sels = state.shell.w6.editor_extra_selections.clone();
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| {
            c.ensure_active_selection_set(&extra_carets, &extra_sels);
            let mut opts = c.multicursor_edit_options(tab_width, flags.auto_pairs);
            if let Some(use_tabs) = indent_use_tabs {
                opts = opts.with_use_tabs(use_tabs);
            }
            c.apply_multicursor_command_tuple(&command, &opts, flags.non_coalescing)
        });
    match result {
        Ok(proj) => {
            sync_mc_projection(state, proj);
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                state.shell.editor_scroll_line = c.active_view_state().scroll_line;
                c.mark_active_dirty_for_auto_save(state.shell.settings.auto_save);
            }
            crate::workbench_app::messages::search_quick_open::record_current_edit_location(state);
            true
        }
        Err(error) => {
            state.shell.notice = Some(error);
            true
        }
    }
}

/// Inserts committed editor text atomically across primary and secondary carets.
///
/// Bracket auto-close and skip-over are strictly disabled when `from_ime` is true, and IME
/// commits always land via `commit_atomic_non_coalescing` so each commit is its own Undo step.
pub(crate) fn handle_editor_text_char(
    state: &mut WorkbenchState,
    text: &str,
    from_ime: bool,
) -> bool {
    if has_multi_cursors(state) && !text.is_empty() {
        return dispatch_multicursor_command(
            state,
            MultiCursorCommand::InsertText(text.to_owned()),
            McDispatchFlags {
                auto_pairs: !from_ime,
                non_coalescing: from_ime,
            },
        );
    }
    let mut chars = text.chars();
    let changed = if let (Some(ch), None) = (chars.next(), chars.next())
        && !ch.is_control()
    {
        with_notice(state, |c| c.insert_char_with_pairs(ch, from_ime).map(|_| ()))
    } else if from_ime {
        with_notice(state, |c| c.replace_selection_or_insert_from_ime(text))
    } else {
        with_notice(state, |c| c.replace_selection_or_insert(text))
    };
    if changed {
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            c.mark_active_dirty_for_auto_save(state.shell.settings.auto_save);
        }
        if !from_ime && let Some(ch) = text.chars().next() && text.chars().count() == 1 && !ch.is_control() {
            super::super::diff_lsp_events::async_aux::on_editor_char_for_lsp(state, ch, std::time::Instant::now());
        }
        crate::workbench_app::messages::search_quick_open::record_current_edit_location(state);
    }
    changed
}

/// Inserts a newline using language-aware indentation and `{|}` 3-line bracket splitting.
pub(crate) fn handle_editor_enter(state: &mut WorkbenchState) -> bool {
    if has_multi_cursors(state) {
        return dispatch_multicursor_command(
            state,
            MultiCursorCommand::Enter,
            McDispatchFlags::EDIT_ATOMIC,
        );
    }
    let tab_width = active_tab_width(state);
    with_notice(state, |c| c.insert_newline_auto_indent(tab_width))
}

/// Deletes backward across all active cursors (including empty-pair double-delete).
pub(crate) fn handle_editor_backspace(state: &mut WorkbenchState) -> bool {
    if has_multi_cursors(state) {
        return dispatch_multicursor_command(
            state,
            MultiCursorCommand::Backspace,
            McDispatchFlags::EDIT_ATOMIC,
        );
    }
    let changed = with_notice(state, |c| c.backspace_at_cursor().map(|_| ()));
    if changed {
        super::super::diff_lsp_events::async_aux::on_editor_backspace_for_lsp(state);
    }
    changed
}

/// Deletes forward across all active cursors.
pub(crate) fn handle_editor_delete(state: &mut WorkbenchState) -> bool {
    if has_multi_cursors(state) {
        return dispatch_multicursor_command(
            state,
            MultiCursorCommand::DeleteForward,
            McDispatchFlags::EDIT_ATOMIC,
        );
    }
    with_notice(state, |c| c.delete_forward_at_cursor().map(|_| ()))
}

/// Deletes every line touched by active cursor(s) in one undo step without clobbering the clipboard.
pub(super) fn handle_delete_line(state: &mut WorkbenchState) -> bool {
    if has_multi_cursors(state) {
        return dispatch_multicursor_command(
            state,
            MultiCursorCommand::DeleteLine,
            McDispatchFlags::LITERAL_ATOMIC,
        );
    }
    with_notice(state, |c| c.delete_active_lines().map(|_| ()))
}

/// Handles `Tab` (indent) and `Shift+Tab` (outdent) honoring `tab_size` and buffer indentation.
pub(crate) fn handle_editor_tab(state: &mut WorkbenchState, shift: bool) -> bool {
    let cmd = if shift {
        MultiCursorCommand::OutdentTab
    } else {
        MultiCursorCommand::IndentTab
    };
    dispatch_multicursor_command(state, cmd, McDispatchFlags::LITERAL_ATOMIC)
}

/// Handles `Ctrl+]` (indent lines) and `Ctrl+[` (outdent lines).
pub(super) fn handle_indent_chord(state: &mut WorkbenchState, outdent: bool) -> bool {
    let tab_width = active_tab_width(state);
    let indent_use_tabs = state.shell.statusbar_picker.indent_use_tabs;
    let extra_carets = state.shell.w6.editor_extra_carets.clone();
    let extra_sels = state.shell.w6.editor_extra_selections.clone();
    let res = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "editor busy".to_string())
        .and_then(|mut c| {
            c.ensure_active_selection_set(&extra_carets, &extra_sels);
            let mut opts = c.multicursor_edit_options(tab_width, false);
            if let Some(use_tabs) = indent_use_tabs {
                opts = opts.with_use_tabs(use_tabs);
            }
            let cmd = if outdent {
                MultiCursorCommand::OutdentTab
            } else {
                MultiCursorCommand::IndentTab
            };
            c.apply_multicursor_command_tuple(&cmd, &opts, true)
        });
    match res {
        Ok(proj) => {
            sync_mc_projection(state, proj);
            true
        }
        Err(error) => {
            state.shell.notice = Some(error);
            true
        }
    }
}

/// Moves or extends cursor(s) vertically/horizontally honoring `WrapMode::Word` when enabled.
pub(crate) fn handle_editor_nav(
    state: &mut WorkbenchState,
    delta_line: i64,
    delta_col: i64,
    extend: bool,
) -> bool {
    if has_multi_cursors(state) {
        let extra_carets = state.shell.w6.editor_extra_carets.clone();
        let extra_sels = state.shell.w6.editor_extra_selections.clone();
        let res = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "editor busy".to_string())
            .and_then(|mut c| {
                c.ensure_active_selection_set(&extra_carets, &extra_sels);
                c.move_multicursor_all_tuple(delta_line, delta_col, None, extend)
            });
        if let Ok(proj) = res {
            sync_mc_projection(state, proj);
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                state.shell.editor_scroll_line = c.active_view_state().scroll_line;
                c.mark_active_dirty_for_auto_save(state.shell.settings.auto_save);
            }
            return true;
        }
    }
    let wrap_cols = active_wrap_columns(state);
    let tab_width = active_tab_width(state);
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return false;
    };
    if delta_line != 0 {
        if let Some(cols) = wrap_cols {
            c.move_cursor_visual_vertical(delta_line, extend, cols, tab_width);
        } else if extend {
            c.extend_cursor_selection(delta_line, 0);
        } else {
            c.move_cursor(delta_line, 0);
        }
    } else if extend {
        c.extend_cursor_selection(0, delta_col);
    } else {
        c.move_cursor(0, delta_col);
    }
    if wrap_cols.is_some() {
        c.lock_active_scroll_col_for_wrap();
    }
    state.shell.editor_scroll_line = c.active_view_state().scroll_line;
    true
}

/// Moves or extends cursor(s) to Smart Home or visual segment End.
pub(crate) fn handle_editor_line_edge(state: &mut WorkbenchState, edge: LineEdgeMove) -> bool {
    let (to_end, extend) = match edge {
        LineEdgeMove::Home => (false, false),
        LineEdgeMove::End => (true, false),
        LineEdgeMove::ExtendHome => (false, true),
        LineEdgeMove::ExtendEnd => (true, true),
    };
    if has_multi_cursors(state) {
        let extra_carets = state.shell.w6.editor_extra_carets.clone();
        let extra_sels = state.shell.w6.editor_extra_selections.clone();
        let res = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "editor busy".to_string())
            .and_then(|mut c| {
                c.ensure_active_selection_set(&extra_carets, &extra_sels);
                c.move_multicursor_all_tuple(0, 0, Some(to_end), extend)
            });
        if let Ok(proj) = res {
            sync_mc_projection(state, proj);
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                state.shell.editor_scroll_line = c.active_view_state().scroll_line;
                c.mark_active_dirty_for_auto_save(state.shell.settings.auto_save);
            }
            return true;
        }
    }
    let wrap_cols = active_wrap_columns(state);
    let tab_width = active_tab_width(state);
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return false;
    };
    match edge {
        LineEdgeMove::Home => c.move_wrapped_home(wrap_cols, tab_width),
        LineEdgeMove::End => c.move_wrapped_end(wrap_cols, tab_width),
        LineEdgeMove::ExtendHome => c.extend_wrapped_home(wrap_cols, tab_width),
        LineEdgeMove::ExtendEnd => c.extend_wrapped_end(wrap_cols, tab_width),
    }
    if wrap_cols.is_some() {
        c.lock_active_scroll_col_for_wrap();
    }
    state.shell.editor_scroll_line = c.active_view_state().scroll_line;
    true
}

/// Target edge and selection mode for document-boundary (`Ctrl+Home`/`Ctrl+End`) navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DocEdgeMove {
    Start,
    End,
    ExtendStart,
    ExtendEnd,
}

/// Jumps or extends selection to BOF (`offset 0`) or EOF (`buffer.len()`), collapsing multi-cursor.
///
/// Uses `place_cursor_at_byte` to unfold target regions and preserve the primary anchor when
/// extending, then recomputes visual-row scroll when soft wrap is enabled.
pub(crate) fn handle_editor_doc_edge(state: &mut WorkbenchState, edge: DocEdgeMove) -> bool {
    let (to_end, extend) = match edge {
        DocEdgeMove::Start => (false, false),
        DocEdgeMove::End => (true, false),
        DocEdgeMove::ExtendStart => (false, true),
        DocEdgeMove::ExtendEnd => (true, true),
    };
    if has_multi_cursors(state) {
        let proj = state
            .controller
            .try_borrow_mut()
            .ok()
            .map(|mut c| c.collapse_multicursor_mc().into_tuple());
        if let Some(proj) = proj {
            sync_mc_projection(state, proj);
        }
    }
    let wrap_cols = active_wrap_columns(state);
    let tab_width = active_tab_width(state);
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return false;
    };
    let target = if to_end {
        c.active_tab().map_or(0, |tab| tab.buffer().len())
    } else {
        0
    };
    c.place_cursor_at_byte(target, extend);
    if wrap_cols.is_some() {
        c.set_active_cursor_offset_for_wrap(target, None, wrap_cols, tab_width);
        c.lock_active_scroll_col_for_wrap();
    }
    state.shell.editor_scroll_line = c.active_view_state().scroll_line;
    true
}

/// Triggers silent file-backed auto-save when the window loses focus and `files.autoSave` is on.
pub(crate) fn handle_focus_lost_auto_save(state: &mut WorkbenchState) {
    if !state.shell.settings.auto_save {
        return;
    }
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        let _ = controller.auto_save_dirty_file_backed();
    }
}

/// Handles Escape, Backspace, and Enter inside the inline New File / New Folder prompt.
pub(crate) fn handle_prompt_key_down(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        VK_ESCAPE => {
            state.shell.new_entry_prompt = None;
            true
        }
        VK_BACK => {
            if let Some(prompt) = state.shell.new_entry_prompt.as_mut() {
                prompt.error = None;
                return prompt.input.pop().is_some();
            }
            false
        }
        VK_RETURN => {
            let Some(prompt) = state.shell.new_entry_prompt.clone() else {
                return false;
            };
            let result = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_string())
                .and_then(|mut c| c.create_entry(&prompt.base_dir, &prompt.input, prompt.is_dir));
            match result {
                Ok(_) => {
                    state.shell.new_entry_prompt = None;
                    state.shell.active_input = ActiveInput::Editor;
                }
                Err(error) => {
                    if let Some(active) = state.shell.new_entry_prompt.as_mut() {
                        active.error = Some(error);
                    }
                }
            }
            true
        }
        _ => false,
    }
}
