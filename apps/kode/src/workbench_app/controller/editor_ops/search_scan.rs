// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded literal, whole-word, and regex scanning helpers for `controller/editor_ops/search.rs`.

use kode_buffer::{ByteOffset, CancelToken, SearchQuery, TextBuffer};
use kode_core::i18n::ArgValue;

use super::super::super::util::floor_utf8_boundary;
#[cfg(test)]
use super::super::cursor::line_end_offset;
use super::search::FindOptions;
use crate::workbench_app::i18n::tr_args;

/// Chunk size used by bounded literal document search.
const FIND_CHUNK_BYTES: usize = 64 * 1024;
/// Maximum document bytes scanned by one interactive `find_in_active` call.
const MAX_FIND_SCAN_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum matches collected by one interactive `find_in_active` call.
const MAX_FIND_MATCHES: usize = 10_000;
/// Maximum local bytes read on each side when double-clicking a word.
#[cfg(test)]
const WORD_SCAN_WINDOW_BYTES: u64 = 4 * 1024;

/// Collects matches using `kode_buffer::SearchQuery` (for regex) or bounded literal scanning,
/// applying optional Unicode whole-word boundary filtering.
pub(in crate::workbench_app::controller::editor_ops) fn collect_matches_with_options(
    buffer: &TextBuffer,
    query: &str,
    options: FindOptions,
) -> Result<Vec<(u64, u64)>, String> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let raw = if options.regex {
        let sq = SearchQuery::Regex {
            pattern: query.to_owned(),
            case_sensitive: options.case_sensitive,
        };
        let cancel = CancelToken::new();
        let found = sq
            .find_all_checked(buffer, buffer.revision(), &cancel)
            .map_err(|error| {
                let msg = error.to_string();
                tr_args("search-err-regex-invalid", &[("err", ArgValue::Str(&msg))])
            })?;
        found
            .into_iter()
            .filter(|m| m.start().0 < m.end().0)
            .take(MAX_FIND_MATCHES)
            .map(|m| (m.start().0, m.end().0))
            .collect()
    } else {
        collect_bounded_matches(buffer, query, options.case_sensitive)
    };
    if !options.whole_word {
        return Ok(raw);
    }
    Ok(raw
        .into_iter()
        .filter(|&(start, end)| is_whole_word_match(buffer, start, end))
        .collect())
}

/// Checks whether the character immediately before `start` and after `end` are non-word scalars.
fn is_whole_word_match(buffer: &TextBuffer, start: u64, end: u64) -> bool {
    let prev_ok = if start == 0 {
        true
    } else {
        let win_s = floor_utf8_boundary(buffer, start.saturating_sub(4)).unwrap_or(0);
        buffer
            .read_range(ByteOffset(win_s), ByteOffset(start))
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|s| s.chars().next_back())
            .is_none_or(|ch| !is_word_scalar(ch))
    };
    let doc_len = buffer.len();
    let next_ok = if end >= doc_len {
        true
    } else {
        let win_e = end.saturating_add(4).min(doc_len);
        buffer
            .read_range(ByteOffset(end), ByteOffset(win_e))
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|s| s.chars().next())
            .is_none_or(|ch| !is_word_scalar(ch))
    };
    prev_ok && next_ok
}

/// Classifies scalars that continue an identifier word boundary.
fn is_word_scalar(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Computes the word (or non-whitespace) byte range around `offset` inside a bounded line window.
#[cfg(test)]
pub(super) fn word_range_at(buffer: &TextBuffer, offset: u64) -> Option<(u64, u64)> {
    let doc_len = buffer.len();
    if doc_len == 0 {
        return None;
    }
    let pos = buffer
        .offset_to_line_col(ByteOffset(offset.min(doc_len)))
        .ok()?;
    let line_start = buffer.line_to_offset(pos.line).ok()?.0;
    let line_end = line_end_offset(buffer, pos.line, line_start);
    if line_end <= line_start {
        return None;
    }
    let win_start = floor_utf8_boundary(
        buffer,
        offset
            .saturating_sub(WORD_SCAN_WINDOW_BYTES)
            .max(line_start),
    )
    .unwrap_or(line_start)
    .max(line_start);
    let win_end = offset.saturating_add(WORD_SCAN_WINDOW_BYTES).min(line_end);
    let bytes = buffer
        .read_range(ByteOffset(win_start), ByteOffset(win_end))
        .ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let rel = usize::try_from(offset.clamp(win_start, win_end).saturating_sub(win_start)).ok()?;
    let target_idx = if rel < text.len() {
        rel
    } else {
        text.char_indices().last()?.0
    };
    let pivot = text[target_idx..].chars().next()?;
    if pivot.is_whitespace() {
        return None;
    }
    let is_word = is_word_scalar(pivot);
    let predicate = |ch: char| {
        if is_word {
            is_word_scalar(ch)
        } else {
            !ch.is_whitespace() && !is_word_scalar(ch)
        }
    };
    let mut start_rel = target_idx;
    for (idx, ch) in text[..target_idx].char_indices().rev() {
        if predicate(ch) {
            start_rel = idx;
        } else {
            break;
        }
    }
    let mut end_rel = target_idx;
    for (idx, ch) in text[target_idx..].char_indices() {
        if predicate(ch) {
            end_rel = target_idx + idx + ch.len_utf8();
        } else {
            break;
        }
    }
    Some((
        win_start.saturating_add(start_rel as u64),
        win_start.saturating_add(end_rel as u64),
    ))
}

/// Collects ordered literal matches using bounded overlapping chunk reads.
pub(super) fn collect_bounded_matches(
    buffer: &TextBuffer,
    query: &str,
    case_sensitive: bool,
) -> Vec<(u64, u64)> {
    let doc_len = buffer.len().min(MAX_FIND_SCAN_BYTES);
    let needle_bytes = query.len() as u64;
    if doc_len == 0 || needle_bytes == 0 {
        return Vec::new();
    }
    let overlap = needle_bytes
        .saturating_mul(2)
        .max(16)
        .min(FIND_CHUNK_BYTES as u64 / 2);
    let folded_query = if case_sensitive {
        String::new()
    } else {
        query.to_lowercase()
    };
    let mut matches = Vec::new();
    let mut pos = 0_u64;
    while pos < doc_len && matches.len() < MAX_FIND_MATCHES {
        let end = pos.saturating_add(FIND_CHUNK_BYTES as u64).min(doc_len);
        let read_start = floor_utf8_boundary(buffer, pos).unwrap_or(pos);
        let read_end = floor_utf8_boundary(buffer, end).unwrap_or(end);
        if read_end <= read_start {
            break;
        }
        let Ok(bytes) = buffer.read_range(ByteOffset(read_start), ByteOffset(read_end)) else {
            break;
        };
        let Ok(chunk) = std::str::from_utf8(&bytes) else {
            pos = end;
            continue;
        };
        let local_matches = if case_sensitive {
            find_exact_in_chunk(chunk, query)
        } else {
            find_folded_in_chunk(chunk, &folded_query)
        };
        for (local_start, local_end) in local_matches {
            let abs_start = read_start.saturating_add(local_start as u64);
            let abs_end = read_start.saturating_add(local_end as u64);
            if matches.last().is_some_and(|&(prev, _)| prev >= abs_start) {
                continue;
            }
            matches.push((abs_start, abs_end));
            if matches.len() >= MAX_FIND_MATCHES {
                break;
            }
        }
        if end >= doc_len {
            break;
        }
        let advance = end.saturating_sub(overlap);
        pos = if advance <= pos { end } else { advance };
    }
    matches
}

/// Finds exact non-overlapping byte ranges of `needle` inside one UTF-8 chunk.
fn find_exact_in_chunk(chunk: &str, needle: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut cursor = 0_usize;
    while let Some(rel) = chunk[cursor..].find(needle) {
        let start = cursor + rel;
        let end = start + needle.len();
        out.push((start, end));
        cursor = end;
    }
    out
}

/// Compiles a `kode_editor::find::CompiledMatcher` when regex expansion is active.
pub(super) fn compile_replace_matcher(
    query: &str,
    options: FindOptions,
) -> Result<Option<kode_editor::find::CompiledMatcher>, String> {
    if !options.regex {
        return Ok(None);
    }
    let find_opts = kode_editor::find::FindOptions {
        case_sensitive: options.case_sensitive,
        whole_word: options.whole_word,
        use_regex: true,
        preserve_case: options.preserve_case,
        in_selection: false,
        filter_lines: false,
    };
    kode_editor::find::CompiledMatcher::compile(query, find_opts).map(Some).map_err(|err| {
        let msg = err.to_string();
        tr_args("search-err-regex-invalid", &[("err", ArgValue::Str(&msg))])
    })
}

/// Expands one match replacement with regex capture groups and optional `preserve_case`.
///
/// Reads only the match bytes plus up to 4 bytes of context on each side so anchors (`^`, `$`)
/// and word boundaries (`\b`) evaluate accurately without materializing large buffers.
pub(super) fn expand_match_replacement(
    buffer: &TextBuffer,
    matcher: Option<&kode_editor::find::CompiledMatcher>,
    span: (u64, u64),
    template: &str,
    preserve_case: bool,
) -> Result<String, String> {
    if matcher.is_none() && !preserve_case {
        return Ok(template.to_owned());
    }
    let doc_len = buffer.len();
    let (start, end) = (span.0.min(doc_len), span.1.min(doc_len));
    if start > end {
        return Ok(template.to_owned());
    }
    if let Some(compiled) = matcher {
        let win_start = floor_utf8_boundary(buffer, start.saturating_sub(4)).unwrap_or(start);
        let raw_end = end.saturating_add(4).min(doc_len);
        let win_end = (raw_end..=doc_len)
            .find(|&pos| floor_utf8_boundary(buffer, pos) == Some(pos))
            .unwrap_or(end);
        let bytes = buffer
            .read_range(ByteOffset(win_start), ByteOffset(win_end))
            .map_err(|err| err.to_string())?;
        let window = String::from_utf8(bytes).map_err(|err| err.to_string())?;
        let local_span = kode_editor::find::MatchSpan::new(
            start.saturating_sub(win_start),
            end.saturating_sub(win_start),
        );
        compiled
            .expand_for_match(&window, local_span, 0, template, preserve_case)
            .map_err(|err| {
                let msg = err.to_string();
                tr_args("search-err-regex-invalid", &[("err", ArgValue::Str(&msg))])
            })
    } else {
        let bytes = buffer
            .read_range(ByteOffset(start), ByteOffset(end))
            .map_err(|err| err.to_string())?;
        let matched = String::from_utf8(bytes).map_err(|err| err.to_string())?;
        Ok(kode_editor::find::preserve_case(template, &matched))
    }
}

/// Shifts a selection scope's end offset by the net byte delta of non-overlapping edits inside it.
pub(super) fn shift_selection_scope(
    scope: Option<(u64, u64)>,
    edits: &[kode_buffer::Edit],
) -> Option<(u64, u64)> {
    let (lo, hi) = scope?;
    let mut delta: i128 = 0;
    for edit in edits {
        let s = edit.start().0;
        let e = edit.end().0;
        if s >= lo && e <= hi {
            delta += edit.replacement().len() as i128 - (e.saturating_sub(s) as i128);
        }
    }
    let next_hi = ((hi as i128) + delta).max(lo as i128) as u64;
    Some((lo, next_hi))
}

/// Finds case-insensitive matches in `chunk`, preserving original UTF-8 byte offsets.
fn find_folded_in_chunk(chunk: &str, folded_needle: &str) -> Vec<(usize, usize)> {
    let mut folded = String::with_capacity(chunk.len());
    let mut starts = Vec::with_capacity(chunk.len() + 1);
    let mut ends = Vec::with_capacity(chunk.len());
    for (orig_start, ch) in chunk.char_indices() {
        let orig_end = orig_start + ch.len_utf8();
        for lower in ch.to_lowercase() {
            let f_start = folded.len();
            folded.push(lower);
            for _ in f_start..folded.len() {
                starts.push(orig_start);
                ends.push(orig_end);
            }
        }
    }
    let mut out = Vec::new();
    let mut cursor = 0_usize;
    while let Some(rel) = folded[cursor..].find(folded_needle) {
        let f_start = cursor + rel;
        let f_end = f_start + folded_needle.len();
        if let (Some(&orig_start), Some(&orig_end)) = (starts.get(f_start), ends.get(f_end - 1)) {
            out.push((orig_start, orig_end));
        }
        cursor = f_end;
    }
    out
}
