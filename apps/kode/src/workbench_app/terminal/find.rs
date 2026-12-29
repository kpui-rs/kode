// @author kongweiguang
#![deny(unsafe_code)]

//! Compact `260x28` async terminal find state with generation cancellation, regex, and cursor ops.

pub(crate) use crate::workbench_app::chrome::tokens::{
    TERMINAL_FIND_HEIGHT_PX, TERMINAL_FIND_WIDTH_PX,
};

use super::dialogs::{clamp_char_boundary, next_char_boundary, prev_char_boundary};
use super::find_regex::find_regex_matches;

/// Matching options shared across literal and regex terminal scrollback scans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FindScanMode {
    pub(crate) case_sensitive: bool,
    pub(crate) regex: bool,
}

/// One match span inside a logical terminal row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TerminalFindMatch {
    pub(crate) abs_row: u64,
    pub(crate) start_col: usize,
    pub(crate) end_col: usize,
}

/// Generation-fenced search overlay state for the active terminal session.
#[derive(Clone, Debug, Default)]
pub(crate) struct TerminalFindState {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) cursor_byte: usize,
    pub(crate) case_sensitive: bool,
    pub(crate) regex_enabled: bool,
    pub(crate) regex_error: Option<String>,
    pub(crate) search_gen: u64,
    pub(crate) matches: Vec<TerminalFindMatch>,
    pub(crate) active_idx: usize,
}

impl TerminalFindState {
    /// Starts a new search generation, clearing stale results immediately.
    pub(crate) fn begin_search(&mut self, query: String) -> u64 {
        self.open = true;
        self.cursor_byte = query.len();
        self.query = query;
        self.regex_error = None;
        self.search_gen = self.search_gen.saturating_add(1);
        self.matches.clear();
        self.active_idx = 0;
        self.search_gen
    }

    /// Starts a new search generation while preserving an explicit cursor byte position.
    pub(crate) fn begin_search_keep_cursor(&mut self, query: String, cursor_byte: usize) -> u64 {
        let generation = self.begin_search(query);
        self.cursor_byte = clamp_char_boundary(&self.query, cursor_byte);
        generation
    }

    /// Toggles case-sensitive matching and returns the updated setting.
    pub(crate) fn toggle_case_sensitive(&mut self) -> bool {
        self.case_sensitive = !self.case_sensitive;
        self.case_sensitive
    }

    /// Toggles regex matching and returns the updated setting.
    pub(crate) fn toggle_regex(&mut self) -> bool {
        self.regex_enabled = !self.regex_enabled;
        self.regex_error = None;
        self.regex_enabled
    }

    /// Inserts non-control text at `cursor_byte` (supporting typing and clipboard paste).
    pub(crate) fn insert_text_at_cursor(&mut self, text: &str) -> bool {
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if filtered.is_empty() {
            return false;
        }
        let pos = clamp_char_boundary(&self.query, self.cursor_byte);
        self.query.insert_str(pos, &filtered);
        self.cursor_byte = pos + filtered.len();
        true
    }

    /// Deletes the Unicode scalar immediately before `cursor_byte`.
    pub(crate) fn backspace_at_cursor(&mut self) -> bool {
        let pos = clamp_char_boundary(&self.query, self.cursor_byte);
        let Some(prev) = prev_char_boundary(&self.query, pos) else {
            return false;
        };
        self.query.drain(prev..pos);
        self.cursor_byte = prev;
        true
    }

    /// Deletes the Unicode scalar immediately after `cursor_byte`.
    pub(crate) fn delete_at_cursor(&mut self) -> bool {
        let pos = clamp_char_boundary(&self.query, self.cursor_byte);
        let Some(next) = next_char_boundary(&self.query, pos) else {
            return false;
        };
        self.query.drain(pos..next);
        true
    }

    /// Moves the find input cursor one Unicode scalar left.
    pub(crate) fn move_cursor_left(&mut self) {
        if let Some(prev) = prev_char_boundary(&self.query, self.cursor_byte) {
            self.cursor_byte = prev;
        }
    }

    /// Moves the find input cursor one Unicode scalar right.
    pub(crate) fn move_cursor_right(&mut self) {
        if let Some(next) = next_char_boundary(&self.query, self.cursor_byte) {
            self.cursor_byte = next;
        }
    }

    /// Moves the find input cursor to byte `0`.
    pub(crate) fn move_cursor_home(&mut self) {
        self.cursor_byte = 0;
    }

    /// Moves the find input cursor to the end of `query`.
    pub(crate) fn move_cursor_end(&mut self) {
        self.cursor_byte = self.query.len();
    }

    /// Commits results only when `gen` matches the active generation.
    pub(crate) fn apply_results(&mut self, search_gen: u64, matches: Vec<TerminalFindMatch>) -> bool {
        if search_gen != self.search_gen {
            return false;
        }
        self.matches = matches;
        self.active_idx = 0;
        true
    }

    /// Advances to the next match with wraparound.
    pub(crate) fn select_next(&mut self) -> Option<TerminalFindMatch> {
        if self.matches.is_empty() {
            return None;
        }
        self.active_idx = (self.active_idx + 1) % self.matches.len();
        self.matches.get(self.active_idx).copied()
    }

    /// Moves to the previous match with wraparound.
    pub(crate) fn select_prev(&mut self) -> Option<TerminalFindMatch> {
        if self.matches.is_empty() {
            return None;
        }
        self.active_idx = if self.active_idx == 0 {
            self.matches.len() - 1
        } else {
            self.active_idx - 1
        };
        self.matches.get(self.active_idx).copied()
    }

    /// Returns visible matches intersecting `[first_abs_row, first_abs_row + row_count)` paired
    /// with whether each entry is the active match.
    #[must_use]
    pub(crate) fn visible_matches(
        &self,
        first_abs_row: u64,
        row_count: usize,
    ) -> Vec<(TerminalFindMatch, bool)> {
        if !self.open || self.matches.is_empty() || row_count == 0 {
            return Vec::new();
        }
        let end_row = first_abs_row.saturating_add(row_count as u64);
        self.matches
            .iter()
            .enumerate()
            .filter(|(_, m)| m.abs_row >= first_abs_row && m.abs_row < end_row)
            .map(|(idx, &m)| (m, idx == self.active_idx))
            .collect()
    }

    /// Runs a literal (case-sensitive or ASCII-insensitive) scan across indexed rows.
    #[must_use]
    pub(crate) fn scan_lines(
        query: &str,
        case_sensitive: bool,
        lines: &[(u64, &str)],
    ) -> Vec<TerminalFindMatch> {
        if query.is_empty() {
            return Vec::new();
        }
        let needle = if case_sensitive {
            query.to_owned()
        } else {
            query.to_ascii_lowercase()
        };
        let mut out = Vec::new();
        for &(abs_row, line) in lines {
            let haystack = if case_sensitive {
                line.to_owned()
            } else {
                line.to_ascii_lowercase()
            };
            let mut offset = 0_usize;
            while let Some(pos) = haystack[offset..].find(&needle) {
                let start_col = offset + pos;
                let end_col = start_col + needle.len();
                out.push(TerminalFindMatch {
                    abs_row,
                    start_col,
                    end_col,
                });
                offset = end_col.max(start_col + 1);
            }
        }
        out
    }

    /// Runs either literal or Thompson-NFA regex scanning across indexed rows.
    pub(crate) fn scan_lines_with_mode(
        query: &str,
        mode: FindScanMode,
        lines: &[(u64, &str)],
    ) -> Result<Vec<TerminalFindMatch>, String> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        if !mode.regex {
            return Ok(Self::scan_lines(query, mode.case_sensitive, lines));
        }
        let mut out = Vec::new();
        for &(abs_row, line) in lines {
            let spans = find_regex_matches(query, mode.case_sensitive, line)?;
            for (start_col, end_col) in spans {
                out.push(TerminalFindMatch {
                    abs_row,
                    start_col,
                    end_col,
                });
            }
        }
        Ok(out)
    }
}
