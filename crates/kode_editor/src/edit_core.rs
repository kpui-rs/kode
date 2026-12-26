// @author kongweiguang
#![deny(unsafe_code)]

//! Domain A pure editing helpers (`WP-P7-A-EDIT`):
//! - Active snippet tabstop navigator (`ActiveSnippetSession`)
//! - Block comment toggling (`Shift+Alt+A`), case transforms, backtick surround
//! - Smart paste re-indentation and idempotent trailing newline
//! - Rainbow bracket depth scanning (`0..6`) skipping strings and comments
//! - Occurrence search (`Ctrl+D` / `Ctrl+Shift+L`) with word-boundary fallback
//! - Find-in-Selection scope filter and Replace preview snippet builder
//! - Large-file (`> 1 GiB`) read-only and encoding guard (`UTF-8` / `BOM` / `GBK`)

mod analysis;

use std::ops::Range;

use crate::Language;
use crate::grammars::SnippetExpansion;

pub use self::analysis::{
    DetectedEncoding, LARGE_FILE_READ_ONLY_BYTES, LargeFileGuard, MAX_RAINBOW_SCAN_BYTES,
    RAINBOW_DEPTH_COUNT, RainbowBracketSpan, ReplacePreviewItem, all_occurrence_ranges,
    classify_large_file, compute_rainbow_brackets, filter_spans_in_selection,
    next_occurrence_range, preview_replace_plan,
};

/// Stateful tabstop navigator over an expanded [`SnippetExpansion`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveSnippetSession {
    stops: Vec<(u32, Range<usize>)>,
    active_index: usize,
    base_offset: usize,
}

impl ActiveSnippetSession {
    /// Starts a live snippet session anchored at `base_offset` inside the document.
    #[must_use]
    pub fn from_expansion(expansion: &SnippetExpansion, base_offset: usize) -> Option<Self> {
        if expansion.tabstops().is_empty() {
            return None;
        }
        let stops = expansion
            .tabstops()
            .iter()
            .map(|stop| {
                let r = stop.range();
                (
                    stop.index(),
                    base_offset.saturating_add(r.start)..base_offset.saturating_add(r.end),
                )
            })
            .collect();
        Some(Self {
            stops,
            active_index: 0,
            base_offset,
        })
    }

    /// Returns the active tabstop index and document byte range.
    #[must_use]
    pub fn current_stop(&self) -> Option<(u32, Range<usize>)> {
        self.stops.get(self.active_index).cloned()
    }

    /// Advances to the next tabstop; returns `None` once past the final `$0` stop.
    pub fn next_stop(&mut self) -> Option<(u32, Range<usize>)> {
        if self.active_index + 1 >= self.stops.len() {
            return None;
        }
        self.active_index += 1;
        self.current_stop()
    }

    /// Moves back to the previous tabstop, staying at the first stop when already there.
    pub fn prev_stop(&mut self) -> Option<(u32, Range<usize>)> {
        self.active_index = self.active_index.saturating_sub(1);
        self.current_stop()
    }

    /// Shifts remaining tabstop ranges after a document edit `(at, old_len -> new_len)`.
    pub fn apply_edit_delta(&mut self, at: usize, old_len: usize, new_len: usize) {
        let old_end = at.saturating_add(old_len);
        let delta = new_len as isize - old_len as isize;
        let shift = |pos: usize| -> usize {
            if pos >= old_end {
                (pos as isize + delta).max(0) as usize
            } else if pos > at {
                at.saturating_add(new_len)
            } else {
                pos
            }
        };
        for (idx, (_, range)) in self.stops.iter_mut().enumerate() {
            if idx == self.active_index && at >= range.start && old_end <= range.end {
                range.end = (range.end as isize + delta).max(range.start as isize) as usize;
            } else {
                range.start = shift(range.start);
                range.end = shift(range.end).max(range.start);
            }
        }
        if at < self.base_offset {
            self.base_offset = shift(self.base_offset);
        }
    }
}

/// Returns `(open, close)` block comment delimiters for languages supporting them.
#[must_use]
pub const fn block_comment_delimiters_for(
    language: Option<Language>,
) -> Option<(&'static str, &'static str)> {
    match language {
        Some(
            Language::Rust
            | Language::C
            | Language::Cpp
            | Language::CSharp
            | Language::Hlsl
            | Language::Glsl
            | Language::Wgsl
            | Language::Java
            | Language::Kotlin
            | Language::JavaScript
            | Language::TypeScript
            | Language::Jsx
            | Language::Tsx
            | Language::Go
            | Language::Php
            | Language::Swift
            | Language::Css,
        ) => Some(("/* ", " */")),
        Some(Language::Html | Language::Xml) => Some(("<!-- ", " -->")),
        Some(Language::Python) => Some(("\"\"\"", "\"\"\"")),
        Some(Language::Lua) => Some(("--[[ ", " ]]")),
        _ => None,
    }
}

/// Toggles block comments around `[start..end]` (`Shift+Alt+A`), returning `(new_text, new_sel)`.
#[must_use]
pub fn toggle_block_comment(
    text: &str,
    start: usize,
    end: usize,
    language: Option<Language>,
) -> Option<(String, (usize, usize))> {
    let (open, close) = block_comment_delimiters_for(language)?;
    let s = clamp_char_boundary(text, start.min(end));
    let e = clamp_char_boundary(text, start.max(end));
    let selected = &text[s..e];
    let open_trim = open.trim();
    let close_trim = close.trim();
    let mut out = String::with_capacity(text.len() + open.len() + close.len());
    if let Some(inner) = selected
        .strip_prefix(open)
        .and_then(|rest| rest.strip_suffix(close))
    {
        out.push_str(&text[..s]);
        out.push_str(inner);
        out.push_str(&text[e..]);
        return Some((out, (s, s + inner.len())));
    }
    if let Some(inner) = selected
        .strip_prefix(open_trim)
        .and_then(|rest| rest.strip_suffix(close_trim))
    {
        out.push_str(&text[..s]);
        out.push_str(inner);
        out.push_str(&text[e..]);
        return Some((out, (s, s + inner.len())));
    }
    out.push_str(&text[..s]);
    out.push_str(open);
    out.push_str(selected);
    out.push_str(close);
    out.push_str(&text[e..]);
    let new_end = s + open.len() + selected.len() + close.len();
    Some((out, (s, new_end)))
}

/// Text case transformation mode applied to an editor selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseTransform {
    Upper,
    Lower,
    Title,
}

/// Applies Unicode-safe `Upper`, `Lower`, or `Title` case transform to `[start..end]`.
#[must_use]
pub fn transform_case(
    text: &str,
    start: usize,
    end: usize,
    mode: CaseTransform,
) -> (String, (usize, usize)) {
    let s = clamp_char_boundary(text, start.min(end));
    let e = clamp_char_boundary(text, start.max(end));
    if s == e {
        return (text.to_owned(), (s, e));
    }
    let transformed = match mode {
        CaseTransform::Upper => text[s..e].to_uppercase(),
        CaseTransform::Lower => text[s..e].to_lowercase(),
        CaseTransform::Title => to_title_case(&text[s..e]),
    };
    let mut out = String::with_capacity(text.len() - (e - s) + transformed.len());
    out.push_str(&text[..s]);
    out.push_str(&transformed);
    out.push_str(&text[e..]);
    (out, (s, s + transformed.len()))
}

fn to_title_case(slice: &str) -> String {
    let mut out = String::with_capacity(slice.len());
    let mut at_word_start = true;
    for ch in slice.chars() {
        if ch.is_alphanumeric() {
            if at_word_start {
                for up in ch.to_uppercase() {
                    out.push(up);
                }
                at_word_start = false;
            } else {
                for lo in ch.to_lowercase() {
                    out.push(lo);
                }
            }
        } else {
            out.push(ch);
            at_word_start = true;
        }
    }
    out
}

/// Extended auto-close delimiter lookup including backticks (`` ` ``).
#[must_use]
pub const fn closing_delimiter_ext(ch: char) -> Option<char> {
    match ch {
        '`' => Some('`'),
        other => crate::editing_helpers::closing_pair_for(other),
    }
}

/// Surrounds `[start..end]` with `(open_ch, matching_close)` when non-empty.
#[must_use]
pub fn surround_selection_with_delimiter(
    text: &str,
    start: usize,
    end: usize,
    open_ch: char,
) -> Option<(String, (usize, usize))> {
    let close_ch = closing_delimiter_ext(open_ch)?;
    let s = clamp_char_boundary(text, start.min(end));
    let e = clamp_char_boundary(text, start.max(end));
    if s == e {
        return None;
    }
    let mut out = String::with_capacity(text.len() + open_ch.len_utf8() + close_ch.len_utf8());
    out.push_str(&text[..s]);
    out.push(open_ch);
    out.push_str(&text[s..e]);
    out.push(close_ch);
    out.push_str(&text[e..]);
    let inner_start = s + open_ch.len_utf8();
    let inner_end = inner_start + (e - s);
    Some((out, (inner_start, inner_end)))
}

/// Strips the minimum common indentation from `block` and re-anchors subsequent lines onto `base_indent`.
#[must_use]
pub fn reindent_pasted_block(block: &str, base_indent: &str, tab_width: usize) -> String {
    let lines: Vec<&str> = block.split('\n').collect();
    if lines.len() <= 1 {
        return block.to_owned();
    }
    let tw = tab_width.max(1);
    let min_cols = lines[1..]
        .iter()
        .filter(|line| !line.trim_end_matches('\r').trim().is_empty())
        .map(|line| leading_indent_cols(line, tw))
        .min()
        .unwrap_or(0);
    let mut out = String::with_capacity(block.len() + base_indent.len() * lines.len());
    out.push_str(lines[0]);
    for line in &lines[1..] {
        out.push('\n');
        let (body, cr) = match line.strip_suffix('\r') {
            Some(stripped) => (stripped, "\r"),
            None => (*line, ""),
        };
        if body.trim().is_empty() {
            out.push_str(cr);
            continue;
        }
        let strip_bytes = byte_offset_for_indent_cols(body, min_cols, tw);
        out.push_str(base_indent);
        out.push_str(&body[strip_bytes..]);
        out.push_str(cr);
    }
    out
}

/// Guarantees that non-empty text ends with `eol` (`"\n"` or `"\r\n"`).
#[must_use]
pub fn ensure_final_newline(text: &str, eol: &str) -> String {
    if text.is_empty() || text.ends_with('\n') || eol.is_empty() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + eol.len());
    out.push_str(text);
    out.push_str(eol);
    out
}

pub(crate) fn clamp_char_boundary(text: &str, byte_offset: usize) -> usize {
    let mut index = byte_offset.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn leading_indent_cols(line: &str, tab_width: usize) -> usize {
    let mut cols = 0_usize;
    for ch in line.chars() {
        match ch {
            ' ' => cols += 1,
            '\t' => cols += tab_width - (cols % tab_width),
            _ => break,
        }
    }
    cols
}

fn byte_offset_for_indent_cols(line: &str, target_cols: usize, tab_width: usize) -> usize {
    let mut cols = 0_usize;
    for (idx, ch) in line.char_indices() {
        if cols >= target_cols {
            return idx;
        }
        match ch {
            ' ' => cols += 1,
            '\t' => cols += tab_width - (cols % tab_width),
            _ => return idx,
        }
    }
    line.len()
}

#[cfg(test)]
#[path = "edit_core_tests.rs"]
mod tests;
