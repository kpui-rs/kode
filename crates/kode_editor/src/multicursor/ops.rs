// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-cursor occurrence matching, line splitting, box selection, and reverse atomic batches.

use super::{
    AtomicTextEdit, CursorId, CursorRange, MAX_MULTI_CURSORS, MultiCursorEditOutcome,
    SelectionSet,
};

impl SelectionSet {
    /// `Alt+J`: appends the next occurrence of the primary selected text (wrapping to start).
    pub fn append_next_occurrence(&mut self, text: &str) -> Option<(usize, usize)> {
        self.add_next_occurrence(text, false)
    }

    /// `Ctrl+D`: selects the word under the primary caret if empty, or adds the next occurrence.
    ///
    /// When `whole_word` is `true`, candidate matches must begin and end on word boundaries.
    pub fn add_next_occurrence(&mut self, text: &str, whole_word: bool) -> Option<(usize, usize)> {
        let primary = self.primary();
        if primary.is_empty() {
            let (ws, we) = crate::editing_helpers::word_bounds_at(text, primary.head);
            if ws >= we || self.selections.len() >= MAX_MULTI_CURSORS {
                return None;
            }
            self.push_undo();
            let id = primary.id;
            if let Some(slot) = self.selections.get_mut(self.primary_idx) {
                slot.anchor = ws;
                slot.head = we;
            }
            self.normalize(id);
            return Some((ws, we));
        }
        let (p_start, p_end) = primary.ordered();
        let needle = text.get(p_start..p_end)?;
        if needle.is_empty() || self.selections.len() >= MAX_MULTI_CURSORS {
            return None;
        }
        let search_from = p_end.min(text.len());
        let candidate = find_next_free(text, needle, search_from, whole_word, &self.selections)
            .or_else(|| find_next_free(text, needle, 0, whole_word, &self.selections))?;
        let _ = self.add_range(candidate.0, candidate.1);
        Some(candidate)
    }

    /// `Ctrl+Alt+Shift+J`: selects all non-overlapping matches up to `MAX_MULTI_CURSORS`.
    ///
    /// Returns `(selected_count, truncated)`.
    pub fn select_all_occurrences(&mut self, text: &str) -> (usize, bool) {
        self.select_all_occurrences_with_word(text, false)
    }

    /// Selects all non-overlapping occurrences, optionally enforcing word boundaries.
    ///
    /// When the primary selection is collapsed, selects the word at the caret with `whole_word = true`.
    pub fn select_all_occurrences_with_word(
        &mut self,
        text: &str,
        whole_word: bool,
    ) -> (usize, bool) {
        let primary = self.primary();
        let (p_start, p_end, effective_whole_word) = if primary.is_empty() {
            let (ws, we) = crate::editing_helpers::word_bounds_at(text, primary.head);
            if ws >= we {
                return (self.len(), false);
            }
            (ws, we, true)
        } else {
            let (s, e) = primary.ordered();
            (s, e, whole_word)
        };
        let Some(needle) = text.get(p_start..p_end) else {
            return (self.len(), false);
        };
        if needle.is_empty() {
            return (self.len(), false);
        }
        let mut ranges = Vec::new();
        let mut truncated = false;
        let mut cursor = 0usize;
        while let Some(rel) = text.get(cursor..).and_then(|s| s.find(needle)) {
            let start = cursor + rel;
            let end = start + needle.len();
            if effective_whole_word && !is_whole_word_match(text, start, end) {
                cursor = next_char_boundary(text, start);
                continue;
            }
            if ranges.len() >= MAX_MULTI_CURSORS {
                truncated = true;
                break;
            }
            ranges.push((start, end));
            cursor = end;
        }
        if ranges.is_empty() {
            return (self.len(), false);
        }
        self.push_undo();
        let primary_hint = ranges
            .iter()
            .position(|&(s, e)| s == p_start && e == p_end)
            .unwrap_or(0);
        let fresh = Self::from_ranges(ranges, primary_hint);
        self.selections = fresh.selections;
        self.primary_idx = fresh.primary_idx;
        self.next_id = fresh.next_id;
        (self.selections.len(), truncated)
    }

    /// `Shift+Alt+I`: splits the primary selection into one caret at the end of every line.
    pub fn split_into_line_cursors(&mut self, text: &str) -> usize {
        let (start, end) = self.primary().ordered();
        let slice = text.get(start..end).unwrap_or("");
        let mut line_ends = Vec::new();
        let mut pos = start;
        for part in slice.split('\n') {
            let trimmed = part.strip_suffix('\r').unwrap_or(part);
            line_ends.push((pos + trimmed.len(), pos + trimmed.len()));
            pos += part.len() + 1;
            if line_ends.len() >= MAX_MULTI_CURSORS {
                break;
            }
        }
        if line_ends.is_empty() {
            return self.len();
        }
        self.push_undo();
        let primary_hint = line_ends.len() - 1;
        let fresh = Self::from_ranges(line_ends, primary_hint);
        self.selections = fresh.selections;
        self.primary_idx = fresh.primary_idx;
        self.next_id = fresh.next_id;
        self.selections.len()
    }

    /// `Shift+Alt+Drag`: builds rectangular column selections across `[start_line..=end_line]`.
    pub fn column_box_select(
        &mut self,
        text: &str,
        start_line: usize,
        end_line: usize,
        anchor_col_chars: usize,
        head_col_chars: usize,
    ) -> usize {
        let (lo, hi) = (start_line.min(end_line), start_line.max(end_line));
        let mut ranges = Vec::new();
        let mut offset = 0usize;
        for (line_idx, raw_line) in text.split('\n').enumerate() {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            if line_idx >= lo && line_idx <= hi {
                let a = char_col_to_byte(line, anchor_col_chars);
                let h = char_col_to_byte(line, head_col_chars);
                ranges.push((offset + a, offset + h));
                if ranges.len() >= MAX_MULTI_CURSORS {
                    break;
                }
            }
            if line_idx > hi {
                break;
            }
            offset += raw_line.len() + 1;
        }
        if ranges.is_empty() {
            return self.len();
        }
        self.push_undo();
        let primary_hint = if end_line >= start_line {
            ranges.len() - 1
        } else {
            0
        };
        let fresh = Self::from_ranges(ranges, primary_hint);
        self.selections = fresh.selections;
        self.primary_idx = fresh.primary_idx;
        self.next_id = fresh.next_id;
        self.selections.len()
    }

    /// Applies one atomic reverse-order edit across all cursors, packaging one `UndoGroup`.
    pub fn apply_insert(&mut self, text: &str, insertion: &str) -> MultiCursorEditOutcome {
        self.apply_batch(text, |range| (range.start(), range.end(), insertion.to_owned()))
    }

    /// Applies atomic reverse-order backward deletion across all cursors without panicking.
    pub fn apply_delete_backward(&mut self, text: &str) -> MultiCursorEditOutcome {
        self.apply_batch(text, |range| {
            if !range.is_empty() {
                return (range.start(), range.end(), String::new());
            }
            let start = prev_char_boundary(text, range.head);
            (start, range.head, String::new())
        })
    }

    /// Applies an arbitrary reverse-order per-cursor replacement as one atomic undoable batch.
    pub fn apply_batch<F>(&mut self, text: &str, mut edit_for: F) -> MultiCursorEditOutcome
    where
        F: FnMut(CursorRange) -> (usize, usize, String),
    {
        let before = self.snapshot();
        let mut raw_edits: Vec<(usize, usize, usize, String)> = self
            .selections
            .iter()
            .enumerate()
            .map(|(idx, &range)| {
                let (s, e, rep) = edit_for(range);
                let cs = clamp_char_boundary(text, s);
                let ce = clamp_char_boundary(text, e).max(cs);
                (idx, cs, ce, rep)
            })
            .collect();
        // Sort ascending first so overlapping delete ranges merge safely before reverse mutation.
        raw_edits.sort_by_key(|&(_, s, e, _)| (s, e));
        let mut merged: Vec<(usize, usize, usize, String)> = Vec::with_capacity(raw_edits.len());
        for (idx, s, e, rep) in raw_edits {
            if let Some(prev) = merged.last_mut()
                && s <= prev.2
            {
                prev.2 = prev.2.max(e);
                if rep.len() > prev.3.len() {
                    prev.3 = rep;
                }
                if idx == self.primary_idx {
                    prev.0 = idx;
                }
                continue;
            }
            merged.push((idx, s, e, rep));
        }

        let mut new_text = text.to_owned();
        let mut edits = Vec::with_capacity(merged.len());
        for &(_, s, e, ref rep) in merged.iter().rev() {
            new_text.replace_range(s..e, rep);
            edits.push(AtomicTextEdit {
                start: s,
                end: e,
                replacement: rep.clone(),
            });
        }
        edits.reverse();

        let mut delta: isize = 0;
        let mut next_selections = Vec::with_capacity(merged.len());
        let mut primary_id = self.primary().id;
        for (idx, s, e, rep) in merged {
            let new_pos = (s as isize + delta + rep.len() as isize).max(0) as usize;
            let orig_id = self.selections.get(idx).map_or(CursorId(1), |c| c.id);
            if idx == self.primary_idx {
                primary_id = orig_id;
            }
            next_selections.push(CursorRange::caret(orig_id, new_pos));
            delta += rep.len() as isize - (e - s) as isize;
        }
        self.selections = next_selections;
        self.normalize(primary_id);
        let after = self.snapshot();
        MultiCursorEditOutcome {
            text: new_text,
            edits,
            before,
            after,
        }
    }
}

fn find_next_free(
    text: &str,
    needle: &str,
    start_from: usize,
    whole_word: bool,
    existing: &[CursorRange],
) -> Option<(usize, usize)> {
    let mut offset = start_from.min(text.len());
    while let Some(rel) = text.get(offset..).and_then(|s| s.find(needle)) {
        let s = offset + rel;
        let e = s + needle.len();
        let word_ok = !whole_word || is_whole_word_match(text, s, e);
        if word_ok && !existing.iter().any(|c| s < c.end() && e > c.start()) {
            return Some((s, e));
        }
        offset = next_char_boundary(text, s);
    }
    None
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn is_whole_word_match(text: &str, start: usize, end: usize) -> bool {
    let left_ok = text
        .get(..start)
        .and_then(|s| s.chars().next_back())
        .is_none_or(|c| !is_word_char(c));
    let right_ok = text
        .get(end..)
        .and_then(|s| s.chars().next())
        .is_none_or(|c| !is_word_char(c));
    left_ok && right_ok
}

fn next_char_boundary(text: &str, offset: usize) -> usize {
    let mut pos = offset.saturating_add(1).min(text.len());
    while pos < text.len() && !text.is_char_boundary(pos) {
        pos += 1;
    }
    pos
}

fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut pos = offset.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

fn prev_char_boundary(text: &str, offset: usize) -> usize {
    let mut pos = clamp_char_boundary(text, offset);
    if pos == 0 {
        return 0;
    }
    pos -= 1;
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

fn char_col_to_byte(line: &str, col_chars: usize) -> usize {
    line.char_indices()
        .nth(col_chars)
        .map_or(line.len(), |(byte_idx, _)| byte_idx)
}
