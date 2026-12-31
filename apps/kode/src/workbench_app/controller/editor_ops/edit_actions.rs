// @author kongweiguang
#![deny(unsafe_code)]

//! Domain A atomic editing actions wired on [`KodeWorkbench`] (`WP-P7-A-EDIT`).
//!
//! Every mutating action routes through `apply_tracked_edit_with_cursor` so each operation
//! lands as a single atomic `UndoTree` revision preserving UTF-8 boundaries.

use kode_buffer::ByteOffset;
use kode_editor::edit_core::{
    ensure_final_newline, surround_selection_with_delimiter, toggle_block_comment,
};
#[cfg(test)]
use kode_editor::edit_core::{CaseTransform, transform_case};
use kode_editor::editing_helpers::find_matching_bracket;
use kode_editor::editing_ops::{
    SortLinesOptions, join_lines, sort_lines, toggle_case_selection, trim_trailing_whitespace,
};

use super::super::KodeWorkbench;
use super::super::cursor::line_end_offset;
use super::history::minimal_byte_diff;

/// Hard safety cap for whole-document pure text transforms (`2 MiB`).
const MAX_EDIT_ACTION_DOC_BYTES: u64 = 2 * 1024 * 1024;

impl KodeWorkbench {
    /// Returns the active document UTF-8 text (bounded by `MAX_LINE_MOVE_BYTES`) for Ex `:s`.
    pub(crate) fn active_buffer_text(&self) -> Result<String, String> {
        let tab = self
            .active_tab()
            .ok_or_else(|| "no active document".to_owned())?;
        if tab.buffer().len() > super::MAX_LINE_MOVE_BYTES {
            return Err("file exceeds 1 MiB Ex substitute limit".to_owned());
        }
        tab.buffer()
            .read_text()
            .map_err(|error| format!("failed to read active buffer: {error}"))
    }

    /// Returns the 1-based cursor line index used by Ex commands (`:s`, `:<line>`).
    pub(crate) const fn cursor_line_1based(&self) -> usize {
        if self.cursor_line == 0 {
            1
        } else {
            self.cursor_line as usize
        }
    }

    /// Toggles language block comments around the active selection (`Shift+Alt+A`).
    pub(crate) fn toggle_block_comment_active(&mut self) -> Result<(), String> {
        let (doc, start, end, lang) = self.read_bounded_doc_and_selection()?;
        let (next, (ns, ne)) = toggle_block_comment(&doc, start, end, lang)
            .ok_or_else(|| "block comment is not supported for this language".to_string())?;
        self.apply_diff_with_selection(&doc, &next, ns, ne)
    }

    /// Applies Unicode-safe `Upper`, `Lower`, or `Title` case transformation to the selection.
    #[cfg(test)]
    pub(crate) fn transform_case_active(&mut self, mode: CaseTransform) -> Result<(), String> {
        let (doc, start, end, _) = self.read_bounded_doc_and_selection()?;
        if start == end {
            return Ok(());
        }
        let (next, (ns, ne)) = transform_case(&doc, start, end, mode);
        if next == doc {
            return Ok(());
        }
        self.apply_diff_with_selection(&doc, &next, ns, ne)
    }

    /// Surrounds the active non-empty selection with a paired delimiter (incl. backticks).
    pub(crate) fn surround_selection_active(&mut self, open_ch: char) -> Result<bool, String> {
        let (doc, start, end, _) = self.read_bounded_doc_and_selection()?;
        let Some((next, (ns, ne))) = surround_selection_with_delimiter(&doc, start, end, open_ch)
        else {
            return Ok(false);
        };
        self.apply_diff_with_selection(&doc, &next, ns, ne)?;
        Ok(true)
    }

    /// Moves the primary caret to the matching `()[]{}` delimiter (`Ctrl+Shift+\`).
    pub(crate) fn jump_to_matching_bracket_active(&mut self) -> Result<bool, String> {
        let (doc, start, _, _) = self.read_bounded_doc_and_selection()?;
        let Some((open, close)) = find_matching_bracket(&doc, start) else {
            return Ok(false);
        };
        let target = if start == open || start == open.saturating_add(1) {
            close
        } else {
            open
        };
        self.place_cursor_at_byte(target as u64, false);
        Ok(true)
    }

    /// Selects the current word (if empty) or adds the next occurrence (`Ctrl+D` multi-cursor)
    /// using the authoritative `SelectionSet`.
    #[cfg(test)]
    pub(crate) fn add_next_occurrence_active(
        &mut self,
        extra_carets: &mut Vec<u64>,
    ) -> Result<bool, String> {
        self.ensure_active_selection_set(extra_carets, &[]);
        let (added, proj) = self.add_next_occurrence_mc()?;
        *extra_carets = proj.extra_carets;
        Ok(added)
    }

    /// Selects every occurrence of the active selection or word under caret (`Ctrl+Shift+L`)
    /// using the authoritative `SelectionSet`.
    #[cfg(test)]
    pub(crate) fn select_all_occurrences_active(
        &mut self,
        extra_carets: &mut Vec<u64>,
    ) -> Result<usize, String> {
        self.ensure_active_selection_set(extra_carets, &[]);
        let (count, proj) = self.select_all_occurrences_mc()?;
        *extra_carets = proj.extra_carets;
        Ok(count)
    }

    /// Toggles selection (or word under caret) between `UPPERCASE` and `lowercase` atomically.
    pub(crate) fn toggle_case_active(&mut self) -> Result<(), String> {
        let (doc, start, end, _) = self.read_bounded_doc_and_selection()?;
        let (next, (ns, ne)) = toggle_case_selection(&doc, start, end);
        if next == doc {
            return Ok(());
        }
        self.apply_diff_with_selection(&doc, &next, ns, ne)
    }

    /// Joins the selected lines (or current + next line) in one undo step.
    pub(crate) fn join_lines_active(&mut self) -> Result<(), String> {
        let (doc, s_line, e_line) = self.read_bounded_doc_and_lines()?;
        let next = join_lines(&doc, s_line, e_line);
        self.apply_whole_doc_diff(&doc, &next)
    }

    /// Sorts the selected multi-line range (or whole document when single-line) in one undo step.
    pub(crate) fn sort_lines_active(&mut self, options: SortLinesOptions) -> Result<(), String> {
        let (doc, s_line, e_line) = self.read_bounded_doc_and_lines()?;
        let (start, end) = if s_line < e_line {
            (s_line, e_line)
        } else {
            (0, usize::MAX)
        };
        let next = sort_lines(&doc, start, end, options);
        self.apply_whole_doc_diff(&doc, &next)
    }

    /// Trims trailing spaces and tabs across the active document in one undo step.
    pub(crate) fn trim_trailing_whitespace_active(&mut self) -> Result<(), String> {
        let (doc, _, _, _) = self.read_bounded_doc_and_selection()?;
        let next = trim_trailing_whitespace(&doc);
        self.apply_whole_doc_diff(&doc, &next)
    }

    /// Ensures the active non-empty document ends with its dominant line ending.
    pub(crate) fn ensure_final_newline_active(&mut self) -> Result<(), String> {
        let (doc, _, _, _) = self.read_bounded_doc_and_selection()?;
        let eol = if doc.contains("\r\n") { "\r\n" } else { "\n" };
        let next = ensure_final_newline(&doc, eol);
        self.apply_whole_doc_diff(&doc, &next)
    }

    /// Reverts a 1-based Git gutter hunk by replacing `start_line..=end_line` with `removed_lines`.
    ///
    /// Preserves the document's dominant line ending and lands as a single undoable transaction.
    pub(crate) fn revert_line_hunk_active(
        &mut self,
        start_line: u64,
        end_line: u64,
        removed_lines: &[String],
        added_line_count: usize,
    ) -> Result<bool, String> {
        let (doc, _, _, _) = self.read_bounded_doc_and_selection()?;
        let eol = if doc.contains("\r\n") { "\r\n" } else { "\n" };
        let had_trailing_nl = doc.ends_with('\n');
        let mut lines: Vec<String> = doc.lines().map(str::to_owned).collect();
        let insert_idx = start_line.saturating_sub(1) as usize;
        let remove_len = if added_line_count > 0 {
            added_line_count
        } else if end_line >= start_line && start_line > 0 {
            (end_line - start_line + 1) as usize
        } else {
            0
        };
        let safe_start = insert_idx.min(lines.len());
        let safe_end = safe_start.saturating_add(remove_len).min(lines.len());
        lines.splice(safe_start..safe_end, removed_lines.iter().cloned());
        let mut next = lines.join(eol);
        if had_trailing_nl && !lines.is_empty() {
            next.push_str(eol);
        }
        if next == doc {
            return Ok(false);
        }
        self.apply_whole_doc_diff(&doc, &next)?;
        Ok(true)
    }

    fn read_bounded_doc_and_selection(
        &self,
    ) -> Result<(String, usize, usize, Option<kode_editor::Language>), String> {
        let tab = self
            .active_tab()
            .ok_or_else(|| "no active document".to_string())?;
        let buffer = tab.buffer();
        let len = buffer.len();
        if len > MAX_EDIT_ACTION_DOC_BYTES {
            return Err("document exceeds 2 MiB interactive edit-action limit".to_string());
        }
        let bytes = buffer
            .read_range(ByteOffset(0), ByteOffset(len))
            .map_err(|e| format!("read failed: {e}"))?;
        let doc =
            String::from_utf8(bytes).map_err(|_| "document is not valid UTF-8".to_string())?;
        let vs = self.active_view_state();
        let (s, e) = vs.selection_range().unwrap_or((vs.offset, vs.offset));
        let s = (s as usize).min(doc.len());
        let e = (e as usize).min(doc.len());
        let lang = kode_editor::Language::from_path(tab.display_path());
        Ok((doc, s, e, lang))
    }

    fn read_bounded_doc_and_lines(&self) -> Result<(String, usize, usize), String> {
        let (doc, start, end, _) = self.read_bounded_doc_and_selection()?;
        let tab = self
            .active_tab()
            .ok_or_else(|| "no active document".to_string())?;
        let buffer = tab.buffer();
        let s_line = buffer
            .offset_to_line_col(ByteOffset(start as u64))
            .map_or(0, |p| p.line as usize);
        let e_byte = if end > start {
            end.saturating_sub(1)
        } else {
            end
        };
        let e_line = buffer
            .offset_to_line_col(ByteOffset(e_byte as u64))
            .map_or(s_line, |p| p.line as usize);
        let _ = line_end_offset;
        Ok((doc, s_line, e_line))
    }

    fn apply_whole_doc_diff(&mut self, before: &str, after: &str) -> Result<(), String> {
        if before == after {
            return Ok(());
        }
        let (ds, de, inserted) = minimal_byte_diff(before, after);
        self.apply_tracked_edit_with_cursor(ByteOffset(ds), ByteOffset(de), inserted, true, None)
    }

    fn apply_diff_with_selection(
        &mut self,
        before: &str,
        after: &str,
        sel_start: usize,
        sel_end: usize,
    ) -> Result<(), String> {
        if before == after {
            return Ok(());
        }
        let (ds, de, inserted) = minimal_byte_diff(before, after);
        self.apply_tracked_edit_with_cursor(
            ByteOffset(ds),
            ByteOffset(de),
            inserted,
            true,
            Some(sel_end as u64),
        )?;
        self.select_byte_range(sel_start as u64, sel_end as u64);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::controller::fold_layout::FoldCommand;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_wb(name: &str, body: &str) -> (std::path::PathBuf, KodeWorkbench) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-p7-edit-act-{name}-{nanos}"));
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        fs::write(dir.join("main.rs"), body).unwrap_or_else(|e| panic!("write: {e}"));
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        wb.open_file("main.rs")
            .unwrap_or_else(|e| panic!("open: {e}"));
        (dir, wb)
    }

    #[test]
    fn block_comment_case_surround_and_bracket_jump_work_atomically() {
        let (dir, mut wb) = make_wb("atomic", "fn f() { let val = 1; }\n");
        wb.select_byte_range(13, 16);
        wb.toggle_block_comment_active()
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            wb.active_buffer_text().unwrap_or_default(),
            "fn f() { let /* val */ = 1; }\n"
        );
        wb.undo_active().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            wb.active_buffer_text().unwrap_or_default(),
            "fn f() { let val = 1; }\n"
        );

        wb.select_byte_range(13, 16);
        wb.transform_case_active(CaseTransform::Upper)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            wb.active_buffer_text().unwrap_or_default(),
            "fn f() { let VAL = 1; }\n"
        );

        wb.select_byte_range(13, 16);
        assert!(
            wb.surround_selection_active('(')
                .unwrap_or_else(|e| panic!("{e}"))
        );
        assert_eq!(
            wb.active_buffer_text().unwrap_or_default(),
            "fn f() { let (VAL) = 1; }\n"
        );

        wb.place_cursor_at_byte(13, false);
        assert!(
            wb.jump_to_matching_bracket_active()
                .unwrap_or_else(|e| panic!("{e}"))
        );
        assert_eq!(wb.active_view_state().offset, 17);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn occurrences_join_sort_trim_and_final_newline_round_trip() {
        let (dir, mut wb) = make_wb("multi", "foo bar\nfoo baz  \nalpha\n");
        let mut extras = Vec::new();
        wb.select_byte_range(0, 3);
        assert!(
            wb.add_next_occurrence_active(&mut extras)
                .unwrap_or_else(|e| panic!("{e}"))
        );
        assert_eq!(extras, vec![3]);
        assert_eq!(
            wb.select_all_occurrences_active(&mut extras)
                .unwrap_or_else(|e| panic!("{e}")),
            2
        );
        wb.trim_trailing_whitespace_active()
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            wb.active_buffer_text().unwrap_or_default(),
            "foo bar\nfoo baz\nalpha\n"
        );
        wb.select_byte_range(0, 15);
        wb.join_lines_active().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            wb.active_buffer_text().unwrap_or_default(),
            "foo bar foo baz\nalpha\n"
        );
        wb.select_byte_range(0, 22);
        wb.sort_lines_active(SortLinesOptions::default())
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            wb.active_buffer_text().unwrap_or_default(),
            "alpha\nfoo bar foo baz\n"
        );
        wb.ensure_final_newline_active()
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(wb.apply_fold_command(FoldCommand::FoldAll));
        assert!(wb.apply_fold_command(FoldCommand::FoldLevel(2)));
        assert!(wb.apply_fold_command(FoldCommand::UnfoldAll));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn revert_line_hunk_restores_removed_lines_and_is_undoable() {
        let (dir, mut wb) = make_wb("hunk", "line1\nnew_a\nnew_b\nline4\n");
        let removed = vec!["old_line2".to_owned()];
        assert!(
            wb.revert_line_hunk_active(2, 3, &removed, 2)
                .unwrap_or_else(|e| panic!("{e}"))
        );
        assert_eq!(
            wb.active_buffer_text().unwrap_or_default(),
            "line1\nold_line2\nline4\n"
        );
        wb.undo_active().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            wb.active_buffer_text().unwrap_or_default(),
            "line1\nnew_a\nnew_b\nline4\n"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn join_toggle_case_sort_and_multicursor_delete_line_undo_in_one_step() {
        use kpui::platform::PlatformEvent;
        use kpui::prelude::WindowId;
        use std::cell::RefCell;
        use std::rc::Rc;

        let (dir, wb) = make_wb("w54-ops", "charlie\n  alpha\nbravo\n");
        let mut state = crate::workbench_app::messages::WorkbenchState::new(
            Rc::new(RefCell::new(wb)),
            WindowId::INVALID,
        );
        state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::Editor;
        let key = |vk: u32, mods: u16| PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: vk,
            pressed: true,
            modifiers: mods,
        };
        let cs = 1_u16 | 2_u16;

        // Ctrl+Shift+J joins current + next line and Ctrl+Z reverts in one step.
        state.controller.borrow_mut().place_cursor_at_byte(0, false);
        assert!(crate::workbench_app::input::handle_platform_event(&mut state, &key(0x4A, cs)));
        assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "charlie alpha\nbravo\n");
        assert!(crate::workbench_app::input::handle_platform_event(&mut state, &key(0x5A, 2)));
        assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "charlie\n  alpha\nbravo\n");

        // Ctrl+Shift+U cycles word under caret lower -> UPPER -> lower, single-step undoable.
        state.controller.borrow_mut().place_cursor_at_byte(2, false);
        assert!(crate::workbench_app::input::handle_platform_event(&mut state, &key(0x55, cs)));
        assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "CHARLIE\n  alpha\nbravo\n");
        assert!(crate::workbench_app::input::handle_platform_event(&mut state, &key(0x55, cs)));
        assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "charlie\n  alpha\nbravo\n");
        assert!(crate::workbench_app::input::handle_platform_event(&mut state, &key(0x5A, 2)));
        assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "CHARLIE\n  alpha\nbravo\n");
        assert!(crate::workbench_app::input::handle_platform_event(&mut state, &key(0x5A, 2)));
        assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "charlie\n  alpha\nbravo\n");

        // Whole-doc sort when no multi-line selection (LF trailing newline preserved).
        state.controller.borrow_mut().place_cursor_at_byte(0, false);
        state.controller.borrow_mut().sort_lines_active(SortLinesOptions::default()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "  alpha\nbravo\ncharlie\n");
        state.controller.borrow_mut().sort_lines_active(SortLinesOptions { descending: true, ..SortLinesOptions::default() }).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "charlie\nbravo\n  alpha\n");
        assert!(crate::workbench_app::input::handle_platform_event(&mut state, &key(0x5A, 2)));
        assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "  alpha\nbravo\ncharlie\n");

        // Multi-cursor Ctrl+Y deletes both touched lines without clobbering clipboard in one undo step.
        state.controller.borrow_mut().place_cursor_at_byte(1, false);
        state.shell.w6.editor_extra_carets = vec![15];
        state.shell.w6.multi_cursor_count = 2;
        state.pending_commands.clear();
        assert!(crate::workbench_app::input::handle_platform_event(&mut state, &key(0x59, 2)));
        assert!(state.pending_commands.is_empty(), "Ctrl+Y must never touch the clipboard");
        assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "bravo\n");
        assert!(crate::workbench_app::input::handle_platform_event(&mut state, &key(0x5A, 2)));
        assert_eq!(state.controller.borrow().active_buffer_text().unwrap_or_default(), "  alpha\nbravo\ncharlie\n");

        drop(state);
        let _ = fs::remove_dir_all(&dir);
    }
}
