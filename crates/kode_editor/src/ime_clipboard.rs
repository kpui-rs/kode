// @author kongweiguang
#![deny(unsafe_code)]

//! UTF-16 IME composition state and smart whole-line / multi-cursor clipboard planning.
//!
//! Keeps uncommitted IME preedit text strictly outside the undo stack until explicit commit,
//! maps signed UTF-16 replacement ranges safely across CJK and emoji surrogate pairs, and
//! models whole-line copy/cut/paste plus multi-cursor distribution.

#[cfg(test)]
mod tests;

use std::ops::Range;
use std::path::PathBuf;

/// One UTF-8 byte replacement produced by IME commit or smart clipboard operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextReplacement {
    /// Byte start inside the original document snapshot.
    pub start_byte: usize,
    /// Byte end inside the original document snapshot.
    pub end_byte: usize,
    /// Replacement UTF-8 string.
    pub text: String,
    /// Resulting caret byte position after applying edits in descending order.
    pub caret_byte: usize,
}

/// Active uncommitted IME preedit buffer isolated from document mutations and undo history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImeCompositionState {
    preedit_text: String,
    cursor_utf16: Range<usize>,
    anchor_byte: usize,
}

impl ImeCompositionState {
    /// Returns an inactive IME composition state.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            preedit_text: String::new(),
            cursor_utf16: 0..0,
            anchor_byte: 0,
        }
    }

    /// Returns `true` when uncommitted preedit text is active.
    #[must_use]
    pub fn is_active(&self) -> bool {
        !self.preedit_text.is_empty()
    }

    /// Returns the uncommitted preedit text shown inline at `anchor_byte`.
    #[must_use]
    pub fn preedit_text(&self) -> &str {
        &self.preedit_text
    }

    /// Returns the selected caret range within `preedit_text` in UTF-16 code units.
    #[must_use]
    pub fn cursor_utf16(&self) -> Range<usize> {
        self.cursor_utf16.clone()
    }

    /// Returns the document UTF-8 byte offset where the composition anchors.
    #[must_use]
    pub const fn anchor_byte(&self) -> usize {
        self.anchor_byte
    }

    /// Updates uncommitted preedit text without touching document content or undo history.
    pub fn update_preedit(&mut self, anchor_byte: usize, text: impl Into<String>, cursor_utf16: Range<usize>) {
        let text = text.into();
        let max_u16 = text.encode_utf16().count();
        let start = cursor_utf16.start.min(max_u16);
        let end = cursor_utf16.end.min(max_u16).max(start);
        self.anchor_byte = anchor_byte;
        self.preedit_text = text;
        self.cursor_utf16 = start..end;
    }

    /// Clears the uncommitted composition and returns the committed UTF-8 text if non-empty.
    pub fn commit(&mut self, committed: impl Into<String>) -> String {
        self.preedit_text.clear();
        self.cursor_utf16 = 0..0;
        committed.into()
    }

    /// Cancels composition without emitting any buffer edit.
    pub fn cancel(&mut self) {
        self.preedit_text.clear();
        self.cursor_utf16 = 0..0;
    }
}

/// Converts a UTF-8 byte offset inside `text` to a UTF-16 code unit offset (clamped).
#[must_use]
pub fn utf8_byte_to_utf16_offset(text: &str, byte_offset: usize) -> usize {
    let clamped = floor_char_boundary(text, byte_offset.min(text.len()));
    text[..clamped].encode_utf16().count()
}

/// Converts a UTF-16 code unit offset inside `text` to a valid UTF-8 byte boundary (clamped).
#[must_use]
pub fn utf16_to_utf8_byte_offset(text: &str, utf16_offset: usize) -> usize {
    let mut seen_u16 = 0_usize;
    for (byte_idx, ch) in text.char_indices() {
        let width = ch.len_utf16();
        if seen_u16.saturating_add(width) > utf16_offset {
            return byte_idx;
        }
        seen_u16 = seen_u16.saturating_add(width);
    }
    text.len()
}

/// Maps a platform IME signed `relative_utf16_range` around `caret_byte` to a UTF-8 byte edit.
#[must_use]
pub fn resolve_relative_utf16_replace(
    doc_text: &str,
    caret_byte: usize,
    relative_utf16_range: Range<isize>,
    replacement: &str,
) -> TextReplacement {
    let caret_u16 = utf8_byte_to_utf16_offset(doc_text, caret_byte);
    let max_u16 = doc_text.encode_utf16().count();
    let start_u16 = caret_u16.saturating_add_signed(relative_utf16_range.start).min(max_u16);
    let end_u16 = caret_u16
        .saturating_add_signed(relative_utf16_range.end)
        .min(max_u16)
        .max(start_u16);
    let start_byte = utf16_to_utf8_byte_offset(doc_text, start_u16);
    let end_byte = utf16_to_utf8_byte_offset(doc_text, end_u16);
    TextReplacement {
        start_byte,
        end_byte,
        text: replacement.to_owned(),
        caret_byte: start_byte.saturating_add(replacement.len()),
    }
}

/// Metadata attached to one copied/cut segment for smart whole-line and multi-cursor paste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardEntry {
    /// Copied UTF-8 payload.
    pub text: String,
    /// `true` when produced by a full-line or empty-selection line copy/cut.
    pub is_entire_line: bool,
    /// Leading whitespace byte length of the first copied line.
    pub first_line_indent: usize,
    /// Optional source file path.
    pub file_path: Option<PathBuf>,
    /// Optional inclusive zero-based source line range.
    pub line_range: Option<(u64, u64)>,
}

/// Planned copy/cut payload along with the byte ranges to delete when cutting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyCutPlan {
    /// One entry per selection in ascending byte order.
    pub entries: Vec<ClipboardEntry>,
    /// Combined clipboard text joined by `\n` (empty when nothing copied).
    pub combined_text: String,
    /// Disjoint byte ranges to delete when executing a cut.
    pub cut_ranges: Vec<Range<usize>>,
}

/// Computes smart copy/cut entries: empty selections capture their entire line including newline.
#[must_use]
pub fn plan_copy_or_cut(
    doc_text: &str,
    selections: &[Range<usize>],
    file_path: Option<PathBuf>,
) -> CopyCutPlan {
    let mut entries = Vec::with_capacity(selections.len());
    let mut cut_ranges = Vec::with_capacity(selections.len());
    for raw in selections {
        let start = floor_char_boundary(doc_text, raw.start.min(doc_text.len()));
        let end = floor_char_boundary(doc_text, raw.end.min(doc_text.len())).max(start);
        if start == end {
            let line_start = line_start_at(doc_text, start);
            let line_end = line_end_with_newline(doc_text, start);
            let slice = &doc_text[line_start..line_end];
            let text = if slice.ends_with('\n') {
                slice.to_owned()
            } else {
                format!("{slice}\n")
            };
            entries.push(ClipboardEntry {
                first_line_indent: leading_indent_len(slice),
                text,
                is_entire_line: true,
                file_path: file_path.clone(),
                line_range: None,
            });
            cut_ranges.push(line_start..line_end);
        } else {
            let slice = &doc_text[start..end];
            entries.push(ClipboardEntry {
                first_line_indent: leading_indent_len(slice),
                text: slice.to_owned(),
                is_entire_line: false,
                file_path: file_path.clone(),
                line_range: None,
            });
            cut_ranges.push(start..end);
        }
    }
    let combined_text = entries
        .iter()
        .map(|entry| entry.text.as_str())
        .collect::<Vec<_>>()
        .join("");
    CopyCutPlan {
        entries,
        combined_text,
        cut_ranges,
    }
}

/// Plans smart paste edits in descending byte order to keep offsets valid across multi-cursors.
///
/// - When `entries.len() == selections.len()`, distributes entry `i` to selection `i`.
/// - When pasting a single entire-line entry onto an empty selection, inserts before line start.
/// - Otherwise pastes the concatenated clipboard payload into every selection.
#[must_use]
pub fn plan_paste(
    doc_text: &str,
    selections: &[Range<usize>],
    entries: &[ClipboardEntry],
) -> Vec<TextReplacement> {
    if selections.is_empty() || entries.is_empty() {
        return Vec::new();
    }
    let distribute = entries.len() == selections.len();
    let combined = entries
        .iter()
        .map(|entry| entry.text.as_str())
        .collect::<String>();
    let mut edits = Vec::with_capacity(selections.len());
    for (idx, raw) in selections.iter().enumerate() {
        let start = floor_char_boundary(doc_text, raw.start.min(doc_text.len()));
        let end = floor_char_boundary(doc_text, raw.end.min(doc_text.len())).max(start);
        let (payload, is_line) = if distribute {
            (entries[idx].text.as_str(), entries[idx].is_entire_line)
        } else {
            (combined.as_str(), entries.iter().all(|e| e.is_entire_line))
        };
        if start == end && is_line {
            let line_start = line_start_at(doc_text, start);
            let text = if payload.ends_with('\n') {
                payload.to_owned()
            } else {
                format!("{payload}\n")
            };
            let caret_byte = start.saturating_add(text.len());
            edits.push(TextReplacement {
                start_byte: line_start,
                end_byte: line_start,
                text,
                caret_byte,
            });
        } else {
            edits.push(TextReplacement {
                start_byte: start,
                end_byte: end,
                text: payload.to_owned(),
                caret_byte: start.saturating_add(payload.len()),
            });
        }
    }
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.start_byte));
    edits
}

fn floor_char_boundary(text: &str, index: usize) -> usize {
    let mut idx = index.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn line_start_at(text: &str, byte_offset: usize) -> usize {
    let clamped = floor_char_boundary(text, byte_offset);
    text[..clamped].rfind('\n').map_or(0, |pos| pos + 1)
}

fn line_end_with_newline(text: &str, byte_offset: usize) -> usize {
    let clamped = floor_char_boundary(text, byte_offset);
    text[clamped..]
        .find('\n')
        .map_or(text.len(), |rel| clamped + rel + 1)
}

fn leading_indent_len(line: &str) -> usize {
    line.bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count()
}
