// @author kongweiguang
#![deny(unsafe_code)]

//! Read-only editing analysis helpers split from `edit_core.rs` (`WP-P7-A-EDIT`):
//! - Rainbow bracket depth scanning (`0..6`) skipping strings and comments
//! - Occurrence search (`Ctrl+D` / `Ctrl+Shift+L`)
//! - Find-in-Selection scope filter and Replace preview snippets
//! - Large-file (`> 1 GiB`) read-only and encoding guard (`UTF-8` / `BOM` / `GBK`)

use crate::find::{MatchSpan, ReplacePlan};

/// Maximum bytes scanned by `compute_rainbow_brackets` so huge files never stall a frame.
pub const MAX_RAINBOW_SCAN_BYTES: usize = 256 * 1024;
/// Number of cyclic rainbow bracket depth slots (`0..RAINBOW_DEPTH_COUNT`).
pub const RAINBOW_DEPTH_COUNT: u8 = 6;
/// Byte threshold above which files open in read-only chunked view (`1 GiB`).
pub const LARGE_FILE_READ_ONLY_BYTES: u64 = 1024 * 1024 * 1024;

/// Bracket occurrence tagged with cyclic rainbow nesting depth (`0..6`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RainbowBracketSpan {
    pub byte_offset: usize,
    pub depth: u8,
    pub matched: bool,
}

/// Scans `text` (bounded to [`MAX_RAINBOW_SCAN_BYTES`]) and assigns cyclic depth colors to `()[]{}`.
///
/// Skips string literals and `//` / `/* */` comments heuristically so unmatched quotes inside
/// comments never corrupt brace coloring.
#[must_use]
pub fn compute_rainbow_brackets(text: &str) -> Vec<RainbowBracketSpan> {
    let limit = super::clamp_char_boundary(text, text.len().min(MAX_RAINBOW_SCAN_BYTES));
    let mut scanner = BracketScanner::default();
    scanner.scan(&text.as_bytes()[..limit]);
    scanner.spans
}

#[derive(Default)]
struct BracketScanner {
    spans: Vec<RainbowBracketSpan>,
    stack: Vec<(u8, usize)>,
    in_line_comment: bool,
    in_block_comment: bool,
    string_quote: Option<u8>,
}

impl BracketScanner {
    fn scan(&mut self, bytes: &[u8]) {
        let mut i = 0_usize;
        while i < bytes.len() {
            i += self.step(bytes, i);
        }
    }

    fn step(&mut self, bytes: &[u8], i: usize) -> usize {
        let b = bytes[i];
        let next = bytes.get(i + 1).copied();
        if self.in_line_comment {
            if b == b'\n' {
                self.in_line_comment = false;
            }
            return 1;
        }
        if self.in_block_comment {
            return if b == b'*' && next == Some(b'/') {
                self.in_block_comment = false;
                2
            } else {
                1
            };
        }
        if let Some(q) = self.string_quote {
            if b == b'\\' {
                return 2;
            }
            if b == q {
                self.string_quote = None;
            }
            return 1;
        }
        if b == b'/' && next == Some(b'/') {
            self.in_line_comment = true;
            return 2;
        }
        if b == b'/' && next == Some(b'*') {
            self.in_block_comment = true;
            return 2;
        }
        if b == b'"' || b == b'`' {
            self.string_quote = Some(b);
            return 1;
        }
        self.push_bracket(i, b);
        1
    }

    fn push_bracket(&mut self, i: usize, b: u8) {
        match b {
            b'(' | b'[' | b'{' => {
                let depth = (self.stack.len() as u8) % RAINBOW_DEPTH_COUNT;
                let idx = self.spans.len();
                self.spans.push(RainbowBracketSpan {
                    byte_offset: i,
                    depth,
                    matched: false,
                });
                self.stack.push((b, idx));
            }
            b')' | b']' | b'}' => {
                let expected = match b {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                if let Some(&(open, open_idx)) = self.stack.last()
                    && open == expected
                {
                    self.stack.pop();
                    let depth = self.spans[open_idx].depth;
                    self.spans[open_idx].matched = true;
                    self.spans.push(RainbowBracketSpan {
                        byte_offset: i,
                        depth,
                        matched: true,
                    });
                } else {
                    self.spans.push(RainbowBracketSpan {
                        byte_offset: i,
                        depth: 0,
                        matched: false,
                    });
                }
            }
            _ => {}
        }
    }
}

/// Finds the next occurrence of `needle` after `after_byte`, wrapping to offset `0`.
#[must_use]
pub fn next_occurrence_range(text: &str, needle: &str, after_byte: usize) -> Option<(usize, usize)> {
    if needle.is_empty() || text.is_empty() {
        return None;
    }
    let start = super::clamp_char_boundary(text, after_byte);
    if let Some(rel) = text[start..].find(needle) {
        let s = start + rel;
        return Some((s, s + needle.len()));
    }
    let rel = text[..start].find(needle)?;
    Some((rel, rel + needle.len()))
}

/// Collects up to `max_count` non-overlapping occurrences of `needle` (`Ctrl+Shift+L`).
#[must_use]
pub fn all_occurrence_ranges(text: &str, needle: &str, max_count: usize) -> Vec<(usize, usize)> {
    if needle.is_empty() || text.is_empty() || max_count == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut pos = 0_usize;
    while out.len() < max_count && pos <= text.len() {
        let Some(rel) = text[pos..].find(needle) else {
            break;
        };
        let s = pos + rel;
        let e = s + needle.len();
        out.push((s, e));
        pos = e;
    }
    out
}

/// Filters Find matches to those completely contained inside `[sel_start..sel_end]`.
#[must_use]
pub fn filter_spans_in_selection(
    spans: &[MatchSpan],
    sel_start: u64,
    sel_end: u64,
) -> Vec<MatchSpan> {
    let lo = sel_start.min(sel_end);
    let hi = sel_start.max(sel_end);
    spans
        .iter()
        .copied()
        .filter(|span| span.start_byte >= lo && span.end_byte <= hi)
        .collect()
}

/// One before/after snippet displayed in the Replace Preview panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplacePreviewItem {
    pub start_byte: usize,
    pub end_byte: usize,
    pub before: String,
    pub after: String,
}

/// Produces human-readable before/after preview entries for a planned [`ReplacePlan`].
#[must_use]
pub fn preview_replace_plan(source: &str, plan: &ReplacePlan) -> Vec<ReplacePreviewItem> {
    plan.edits
        .iter()
        .filter_map(|edit| {
            let before = source.get(edit.start_byte..edit.end_byte)?;
            Some(ReplacePreviewItem {
                start_byte: edit.start_byte,
                end_byte: edit.end_byte,
                before: before.to_owned(),
                after: edit.replacement.clone(),
            })
        })
        .collect()
}

/// Encoding and read-only safety classification computed when opening a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetectedEncoding {
    Utf8,
    Utf8Bom,
    Utf16LeBom,
    Utf16BeBom,
    GbkOrLegacy,
}

/// Result of inspecting file byte size and a header sample before opening in the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LargeFileGuard {
    pub read_only_chunked: bool,
    pub encoding: DetectedEncoding,
}

/// Flags files larger than `1 GiB` for read-only chunked viewing and detects BOM / GBK vs UTF-8.
#[must_use]
pub fn classify_large_file(file_bytes: u64, sample: &[u8]) -> LargeFileGuard {
    let encoding = if sample.starts_with(&[0xEF, 0xBB, 0xBF]) {
        DetectedEncoding::Utf8Bom
    } else if sample.starts_with(&[0xFF, 0xFE]) {
        DetectedEncoding::Utf16LeBom
    } else if sample.starts_with(&[0xFE, 0xFF]) {
        DetectedEncoding::Utf16BeBom
    } else if std::str::from_utf8(sample).is_ok() {
        DetectedEncoding::Utf8
    } else {
        DetectedEncoding::GbkOrLegacy
    };
    LargeFileGuard {
        read_only_chunked: file_bytes > LARGE_FILE_READ_ONLY_BYTES,
        encoding,
    }
}
