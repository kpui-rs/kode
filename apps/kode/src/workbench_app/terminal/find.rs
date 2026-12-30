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
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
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

    /// Returns the currently selected match while the find overlay is open.
    #[must_use]
    pub(crate) fn active_match(&self) -> Option<TerminalFindMatch> {
        if !self.open {
            return None;
        }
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

    /// Runs a literal (case-sensitive or Unicode case-folded) scan across indexed rows.
    ///
    /// Case-insensitive matching maps each lowercased span back to exact UTF-8 byte boundaries
    /// in the original row so multi-byte expansions (such as `'İ'` -> `"i\u{0307}"`) never shift
    /// or invalidate highlight slices.
    #[must_use]
    pub(crate) fn scan_lines(
        query: &str,
        case_sensitive: bool,
        lines: &[(u64, &str)],
    ) -> Vec<TerminalFindMatch> {
        if query.is_empty() {
            return Vec::new();
        }
        if case_sensitive {
            let mut out = Vec::new();
            for &(abs_row, line) in lines {
                let mut offset = 0_usize;
                while let Some(pos) = line[offset..].find(query) {
                    let start_byte = offset + pos;
                    let end_byte = start_byte + query.len();
                    out.push(TerminalFindMatch {
                        abs_row,
                        start_byte,
                        end_byte,
                    });
                    offset = end_byte.max(
                        next_char_boundary(line, start_byte).unwrap_or(line.len()),
                    );
                }
            }
            return out;
        }
        let needle = query.to_lowercase();
        let mut out = Vec::new();
        for &(abs_row, line) in lines {
            let (folded, span_map) = fold_line_with_byte_map(line);
            let mut offset = 0_usize;
            while offset <= folded.len() {
                let Some(pos) = folded[offset..].find(&needle) else {
                    break;
                };
                let f_start = offset + pos;
                let f_end = f_start + needle.len();
                if let Some((start_byte, end_byte)) = map_folded_span(&span_map, f_start, f_end)
                    && out.last().is_none_or(|prev: &TerminalFindMatch| {
                        prev.abs_row != abs_row || start_byte >= prev.end_byte
                    })
                {
                    out.push(TerminalFindMatch {
                        abs_row,
                        start_byte,
                        end_byte,
                    });
                }
                let next_min = next_char_boundary(&folded, f_start).unwrap_or(folded.len());
                offset = f_end.max(next_min);
                if offset == f_start {
                    break;
                }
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
            for (start_byte, end_byte) in spans {
                out.push(TerminalFindMatch {
                    abs_row,
                    start_byte,
                    end_byte,
                });
            }
        }
        Ok(out)
    }
}

/// Maps one source character's lowercased UTF-8 byte range back to its original byte range.
#[derive(Clone, Copy)]
struct FoldSpan {
    folded_start: usize,
    folded_end: usize,
    orig_start: usize,
    orig_end: usize,
}

/// Lowercases `line` via Unicode case-folding while recording original UTF-8 byte boundaries.
fn fold_line_with_byte_map(line: &str) -> (String, Vec<FoldSpan>) {
    let mut folded = String::with_capacity(line.len());
    let mut spans = Vec::with_capacity(line.chars().count());
    for (orig_start, ch) in line.char_indices() {
        let orig_end = orig_start + ch.len_utf8();
        let folded_start = folded.len();
        for lower in ch.to_lowercase() {
            folded.push(lower);
        }
        let folded_end = folded.len();
        spans.push(FoldSpan {
            folded_start,
            folded_end,
            orig_start,
            orig_end,
        });
    }
    (folded, spans)
}

/// Projects a non-empty byte span `[f_start, f_end)` inside the folded buffer back to `line`.
fn map_folded_span(spans: &[FoldSpan], f_start: usize, f_end: usize) -> Option<(usize, usize)> {
    if f_start >= f_end || spans.is_empty() {
        return None;
    }
    let start_idx = spans
        .binary_search_by(|s| {
            if s.folded_end <= f_start {
                std::cmp::Ordering::Less
            } else if s.folded_start > f_start {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .ok()?;
    let last_byte = f_end - 1;
    let end_idx = spans
        .binary_search_by(|s| {
            if s.folded_end <= last_byte {
                std::cmp::Ordering::Less
            } else if s.folded_start > last_byte {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .ok()?;
    let orig_start = spans[start_idx].orig_start;
    let orig_end = spans[end_idx].orig_end;
    (orig_start < orig_end).then_some((orig_start, orig_end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_find_performs_unicode_case_folding_with_exact_orig_byte_spans() {
        let lines = [
            (0_u64, "CAF\u{00C9} and caf\u{00E9}"),
            (1_u64, "\u{00DC}ber \u{00FC}ber \u{03A9}mega"),
            (2_u64, "\u{0130}stanbul test"),
            (3_u64, "\u{212A}elvin kelvin"),
        ];
        let cafe = TerminalFindState::scan_lines("caf\u{00E9}", false, &lines);
        assert_eq!(cafe.len(), 2);
        assert_eq!(&lines[0].1[cafe[0].start_byte..cafe[0].end_byte], "CAF\u{00C9}");
        assert_eq!(&lines[0].1[cafe[1].start_byte..cafe[1].end_byte], "caf\u{00E9}");

        let uber = TerminalFindState::scan_lines("\u{00FC}ber", false, &lines);
        assert_eq!(uber.len(), 2);
        assert_eq!(&lines[1].1[uber[0].start_byte..uber[0].end_byte], "\u{00DC}ber");
        assert_eq!(&lines[1].1[uber[1].start_byte..uber[1].end_byte], "\u{00FC}ber");

        let omega = TerminalFindState::scan_lines("\u{03C9}mega", false, &lines);
        assert_eq!(omega.len(), 1);
        assert_eq!(&lines[1].1[omega[0].start_byte..omega[0].end_byte], "\u{03A9}mega");

        let istanbul = TerminalFindState::scan_lines("\u{0130}stanbul", false, &lines);
        assert_eq!(istanbul.len(), 1);
        assert_eq!(
            &lines[2].1[istanbul[0].start_byte..istanbul[0].end_byte],
            "\u{0130}stanbul"
        );

        let kelvin = TerminalFindState::scan_lines("kelvin", false, &lines);
        assert_eq!(kelvin.len(), 2);
        assert_eq!(
            &lines[3].1[kelvin[0].start_byte..kelvin[0].end_byte],
            "\u{212A}elvin"
        );
        assert_eq!(
            &lines[3].1[kelvin[1].start_byte..kelvin[1].end_byte],
            "kelvin"
        );
    }
}
