// @author kongweiguang
#![deny(unsafe_code)]

//! Unified single-transaction `edit_each` multi-cursor editing engine (`Scope::Each/Lines/Once`).

mod delete_line;
mod planners;

use kode_buffer::{ByteOffset, DocumentRevision, Edit, EditTransaction, LineEnding};

use super::{AtomicTextEdit, CursorId, CursorRange, MultiCursorEditOutcome, SelectionSet};
use crate::Language;
use crate::editing_helpers::{comment_prefix_for, map_block_offsets};
use planners::{
    clamp_char_boundary, indent_block, lines_byte_span, merge_line_groups, outdent_block,
    plan_backspace_unit, plan_delete_unit, plan_enter_unit, plan_insert_unit, plan_single_tab_unit,
    split_paste_lines, toggle_comment_block,
};

/// How a multi-cursor edit command groups active selections before applying changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditScope {
    /// Execute once per active cursor/selection.
    Each,
    /// Merge selections touching the same line(s) and execute once per line group.
    Lines,
    /// Execute once on the primary selection while shifting secondary cursors.
    Once,
}

/// Complete multi-cursor editing commands supported by [`SelectionSet::edit_each`].
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MultiCursorCommand {
    /// Insert or replace selection text (supports smart pairs and skip-over when enabled).
    InsertText(String),
    /// Delete backward (selection, empty pair double-delete, soft-tabstop dedent, or char).
    Backspace,
    /// Delete forward (selection or next grapheme/CRLF break).
    DeleteForward,
    /// Insert a newline using target `LineEnding` (with `{|}` 3-line bracket split).
    Enter,
    /// Insert aligned indent at single empty carets or indent covered lines for selections.
    IndentTab,
    /// Outdent covered lines by up to one indent unit.
    OutdentTab,
    /// Toggle language-aware line comments per merged line group.
    ToggleLineComment,
    /// Toggle line comments using explicit `(prefix, suffix)` delimiters per merged line group.
    ToggleLineCommentWith {
        prefix: &'static str,
        suffix: &'static str,
    },
    /// Paste clipboard text, distributing one line per cursor when line count matches cursor count.
    Paste(String),
    /// Duplicate each partial inline selection, or each covered line block when carets are collapsed or full-line.
    Duplicate,
    /// Delete every line touched by active selections in one atomic step without touching the clipboard.
    DeleteLine,
}

/// Configuration controlling how [`SelectionSet::edit_each`] formats edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiCursorEditOptions {
    pub line_ending: LineEnding,
    pub tab_width: usize,
    pub use_tabs: bool,
    pub language: Option<Language>,
    pub auto_pairs: bool,
    pub auto_indent: bool,
}

impl Default for MultiCursorEditOptions {
    fn default() -> Self {
        Self {
            line_ending: LineEnding::Lf,
            tab_width: 4,
            use_tabs: false,
            language: None,
            auto_pairs: true,
            auto_indent: true,
        }
    }
}

impl MultiCursorEditOptions {
    /// Sets the target line ending used by `Enter` and `Paste` normalization.
    #[must_use]
    pub const fn with_line_ending(mut self, line_ending: LineEnding) -> Self {
        self.line_ending = line_ending;
        self
    }

    /// Sets the indentation width in spaces.
    #[must_use]
    pub const fn with_tab_width(mut self, tab_width: usize) -> Self {
        self.tab_width = tab_width;
        self
    }

    /// Chooses tabs over spaces for indentation.
    #[must_use]
    pub const fn with_use_tabs(mut self, use_tabs: bool) -> Self {
        self.use_tabs = use_tabs;
        self
    }

    /// Sets the active source language for comment prefixes and smart pair rules.
    #[must_use]
    pub const fn with_language(mut self, language: Option<Language>) -> Self {
        self.language = language;
        self
    }

    /// Enables or disables smart auto-pair insertion, skip-over, and empty-pair double-delete.
    #[must_use]
    pub const fn with_auto_pairs(mut self, auto_pairs: bool) -> Self {
        self.auto_pairs = auto_pairs;
        self
    }
}

impl MultiCursorEditOutcome {
    /// Converts this outcome into a single atomic `kode_buffer::EditTransaction`.
    #[must_use]
    pub fn to_buffer_transaction(&self, base_revision: DocumentRevision) -> EditTransaction {
        let edits = self
            .edits
            .iter()
            .map(|e| {
                Edit::new(
                    ByteOffset(e.start as u64),
                    ByteOffset(e.end as u64),
                    &e.replacement,
                )
            })
            .collect();
        EditTransaction::new(base_revision, edits, None, None)
    }
}

/// Returns the grouping scope for `command` given the currently active selections.
#[must_use]
pub fn scope_of(command: &MultiCursorCommand, text: &str, selections: &[CursorRange]) -> EditScope {
    match command {
        MultiCursorCommand::OutdentTab
        | MultiCursorCommand::ToggleLineComment
        | MultiCursorCommand::ToggleLineCommentWith { .. }
        | MultiCursorCommand::Duplicate
        | MultiCursorCommand::DeleteLine => EditScope::Lines,
        MultiCursorCommand::IndentTab => {
            let any_multiline_or_nonempty = selections.iter().any(|sel| {
                !sel.is_empty()
                    || text
                        .get(sel.start()..sel.end())
                        .is_some_and(|s| s.contains('\n'))
            });
            if any_multiline_or_nonempty {
                EditScope::Lines
            } else {
                EditScope::Each
            }
        }
        MultiCursorCommand::InsertText(_)
        | MultiCursorCommand::Backspace
        | MultiCursorCommand::DeleteForward
        | MultiCursorCommand::Enter
        | MultiCursorCommand::Paste(_) => EditScope::Each,
    }
}

pub(super) struct PlannedUnit {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) replacement: String,
    pub(super) result_cursor: (usize, usize),
    pub(super) primary_id: CursorId,
    pub(super) is_primary: bool,
}

impl SelectionSet {
    /// Executes `command` across all active selections as one atomic bottom-to-top transaction.
    pub fn edit_each(
        &mut self,
        text: &str,
        command: &MultiCursorCommand,
        options: &MultiCursorEditOptions,
    ) -> MultiCursorEditOutcome {
        let before = self.snapshot();
        let scope = scope_of(command, text, &self.selections);
        let paste_lines = match command {
            MultiCursorCommand::Paste(raw) => {
                split_paste_lines(raw, options.line_ending, self.len())
            }
            _ => None,
        };
        let planned = if matches!(command, MultiCursorCommand::Duplicate) {
            planners::plan_duplicate_units(text, &self.selections, self.primary_idx, options)
        } else if matches!(command, MultiCursorCommand::DeleteLine) {
            delete_line::plan_delete_line_units(text, &self.selections, self.primary_idx)
        } else {
            match scope {
                EditScope::Each => self.plan_each(text, command, options, paste_lines.as_deref()),
                EditScope::Lines => self.plan_lines(text, command, options),
                EditScope::Once => self.plan_once(text, command, options),
            }
        };
        self.apply_planned(text, before, planned)
    }

    fn plan_each(
        &self,
        text: &str,
        command: &MultiCursorCommand,
        options: &MultiCursorEditOptions,
        paste_lines: Option<&[String]>,
    ) -> Vec<PlannedUnit> {
        let mut units = Vec::with_capacity(self.selections.len());
        for (idx, &sel) in self.selections.iter().enumerate() {
            let is_primary = idx == self.primary_idx;
            let unit = match command {
                MultiCursorCommand::InsertText(raw) => {
                    plan_insert_unit(text, sel, raw, options, is_primary)
                }
                MultiCursorCommand::Backspace => plan_backspace_unit(text, sel, options, is_primary),
                MultiCursorCommand::DeleteForward => plan_delete_unit(text, sel, is_primary),
                MultiCursorCommand::Enter => plan_enter_unit(text, sel, options, is_primary),
                MultiCursorCommand::IndentTab => {
                    plan_single_tab_unit(text, sel, options, is_primary)
                }
                MultiCursorCommand::Paste(raw) => {
                    let piece = paste_lines
                        .and_then(|lines| lines.get(idx).map(String::as_str))
                        .map_or_else(
                            || kode_buffer::normalize_line_endings(raw, options.line_ending),
                            str::to_owned,
                        );
                    let len = piece.len();
                    PlannedUnit {
                        start: sel.start(),
                        end: sel.end(),
                        replacement: piece,
                        result_cursor: (len, len),
                        primary_id: sel.id,
                        is_primary,
                    }
                }
                _ => continue,
            };
            units.push(unit);
        }
        units
    }

    fn plan_lines(
        &self,
        text: &str,
        command: &MultiCursorCommand,
        options: &MultiCursorEditOptions,
    ) -> Vec<PlannedUnit> {
        let groups = merge_line_groups(text, &self.selections, self.primary_idx);
        let mut units = Vec::with_capacity(groups.len());
        for (first_line, last_line, group_primary_id, is_primary, group_anchor, group_head) in groups
        {
            let (block_start, block_end) = lines_byte_span(text, first_line, last_line);
            let block = &text[block_start..block_end];
            let rel_anchor = group_anchor.saturating_sub(block_start);
            let rel_head = group_head.saturating_sub(block_start);
            let transformed = match command {
                MultiCursorCommand::IndentTab => Some(indent_block(block, options)),
                MultiCursorCommand::OutdentTab => Some(outdent_block(block, options)),
                MultiCursorCommand::ToggleLineComment => {
                    comment_prefix_for(options.language)
                        .map(|(prefix, suffix)| toggle_comment_block(block, prefix, suffix))
                }
                MultiCursorCommand::ToggleLineCommentWith { prefix, suffix } => {
                    Some(toggle_comment_block(block, prefix, suffix))
                }
                _ => continue,
            };
            let Some((replacement, deltas)) = transformed else {
                units.push(PlannedUnit {
                    start: block_start,
                    end: block_end,
                    replacement: block.to_owned(),
                    result_cursor: (rel_anchor, rel_head),
                    primary_id: group_primary_id,
                    is_primary,
                });
                continue;
            };
            let result_cursor = if replacement == block {
                (rel_anchor, rel_head)
            } else {
                map_block_offsets(block, &replacement, rel_anchor, rel_head, &deltas)
            };
            units.push(PlannedUnit {
                start: block_start,
                end: block_end,
                replacement,
                result_cursor,
                primary_id: group_primary_id,
                is_primary,
            });
        }
        units
    }

    fn plan_once(
        &self,
        text: &str,
        command: &MultiCursorCommand,
        options: &MultiCursorEditOptions,
    ) -> Vec<PlannedUnit> {
        let primary = self.primary();
        let single = Self::from_ranges(vec![(primary.anchor, primary.head)], 0);
        single.plan_each(text, command, options, None)
    }

    fn apply_planned(
        &mut self,
        text: &str,
        before: super::CursorSnapshot,
        mut units: Vec<PlannedUnit>,
    ) -> MultiCursorEditOutcome {
        // Deduplicate/merge overlapping edits in ascending order before reverse application.
        units.sort_by_key(|u| (u.start, u.end));
        let mut merged: Vec<PlannedUnit> = Vec::with_capacity(units.len());
        for unit in units {
            let s = clamp_char_boundary(text, unit.start);
            let e = clamp_char_boundary(text, unit.end).max(s);
            let clamped = PlannedUnit {
                start: s,
                end: e,
                ..unit
            };
            if let Some(prev) = merged.last_mut()
                && clamped.start < prev.end
            {
                if clamped.end > prev.end {
                    prev.end = clamped.end;
                }
                if clamped.is_primary {
                    prev.is_primary = true;
                    prev.primary_id = clamped.primary_id;
                }
                continue;
            }
            merged.push(clamped);
        }

        let mut new_text = text.to_owned();
        let mut edits = Vec::with_capacity(merged.len());
        for unit in merged.iter().rev() {
            let unchanged = text.get(unit.start..unit.end) == Some(unit.replacement.as_str());
            if !unchanged && (unit.start != unit.end || !unit.replacement.is_empty()) {
                new_text.replace_range(unit.start..unit.end, &unit.replacement);
                edits.push(AtomicTextEdit {
                    start: unit.start,
                    end: unit.end,
                    replacement: unit.replacement.clone(),
                });
            }
        }
        edits.reverse();

        if !merged.is_empty() {
            let mut delta: isize = 0;
            let mut next = Vec::with_capacity(merged.len());
            let mut primary_id = self.primary().id;
            for unit in merged {
                let base = (unit.start as isize + delta).max(0) as usize;
                let anchor = base + unit.result_cursor.0;
                let head = base + unit.result_cursor.1;
                if unit.is_primary {
                    primary_id = unit.primary_id;
                }
                next.push(CursorRange::new(unit.primary_id, anchor, head));
                delta += unit.replacement.len() as isize - (unit.end - unit.start) as isize;
            }
            self.selections = next;
            self.normalize(primary_id);
        }

        let after = self.snapshot();
        MultiCursorEditOutcome {
            text: new_text,
            edits,
            before,
            after,
        }
    }
}
