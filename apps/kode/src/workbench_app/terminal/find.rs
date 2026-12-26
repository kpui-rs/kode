// @author kongweiguang
#![deny(unsafe_code)]

//! Compact `260x28` async terminal find state with generation cancellation.

pub(crate) use crate::workbench_app::chrome::tokens::{
    TERMINAL_FIND_HEIGHT_PX, TERMINAL_FIND_WIDTH_PX,
};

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
    pub(crate) case_sensitive: bool,
    pub(crate) search_gen: u64,
    pub(crate) matches: Vec<TerminalFindMatch>,
    pub(crate) active_idx: usize,
}

impl TerminalFindState {
    /// Starts a new search generation, clearing stale results immediately.
    pub(crate) fn begin_search(&mut self, query: String) -> u64 {
        self.open = true;
        self.query = query;
        self.search_gen = self.search_gen.saturating_add(1);
        self.matches.clear();
        self.active_idx = 0;
        self.search_gen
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
}
