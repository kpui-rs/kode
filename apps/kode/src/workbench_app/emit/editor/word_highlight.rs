// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded visible-slice word occurrence matching under the active editor caret.
//!
//! Delegates pure identifier extraction, keyword/number filtering, and whole-word boundary
//! scanning to `kode_editor::occurrences` so both crates share one source of truth.

use std::cell::RefCell;

use kode_editor::{
    MAX_OCCURRENCE_WORD_BYTES, MAX_OCCURRENCES_PER_LINE, MAX_OCCURRENCES_PER_VIEWPORT,
    extract_identifier_at, is_valid_occurrence_identifier, scan_line_occurrences,
};

use crate::workbench_app::model::{EditorLineView, SyntaxKind, SyntaxSpanView};

/// Maximum byte length of an identifier tracked for automatic word occurrence highlighting.
pub(crate) const MAX_WORD_HIGHLIGHT_BYTES: usize = MAX_OCCURRENCE_WORD_BYTES;
/// Upper bound on emitted word occurrence spans per visible line slice.
pub(crate) const MAX_MATCHES_PER_LINE: usize = MAX_OCCURRENCES_PER_LINE;
/// Upper bound on emitted word occurrence spans across one visible viewport frame.
pub(crate) const MAX_MATCHES_PER_VIEWPORT: usize = MAX_OCCURRENCES_PER_VIEWPORT;

/// Returns `true` for syntax categories excluded from automatic identifier occurrence highlights.
#[inline]
pub(crate) const fn is_excluded_highlight_span(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::Keyword
            | SyntaxKind::Comment
            | SyntaxKind::String
            | SyntaxKind::Number
            | SyntaxKind::MarkdownCode
    )
}

/// Returns `true` when `[start_byte, end_byte)` does not overlap a keyword, comment, or literal.
#[inline]
pub(crate) fn range_is_identifier_in_spans(
    spans: &[SyntaxSpanView],
    start_byte: usize,
    end_byte: usize,
) -> bool {
    let s = start_byte as u32;
    let e = end_byte as u32;
    !spans.iter().any(|span| {
        is_excluded_highlight_span(span.kind) && span.start_byte < e && span.end_byte > s
    })
}

/// Returns `true` when any in-file Find state holds an active non-empty query.
#[inline]
pub(crate) fn is_find_query_active_in_shell(
    shell: &crate::workbench_app::shell_state::ShellState,
) -> bool {
    (shell.w6.find_replace.open && !shell.w6.find_replace.query.is_empty())
        || (shell.w6.find_open && !shell.w6.find_query.is_empty())
}

/// Returns `true` when the in-file Find bar is open with any non-empty query.
#[inline]
pub(crate) fn is_find_query_active(
    context: &crate::workbench_app::emit::common::RenderContext<'_>,
) -> bool {
    is_find_query_active_in_shell(context.shell)
}

/// Extracts the identifier word touching `byte_offset` inside `line_text`, if any.
#[cfg(test)]
pub(crate) fn word_under_caret_in_line(line_text: &str, byte_offset: usize) -> Option<&str> {
    extract_identifier_at(line_text, byte_offset).map(|(w, _, _)| w)
}

/// Returns the active identifier word under the primary caret on `cursor_line`, if any.
///
/// Excludes language keywords, comments, string/number literals, and Markdown code spans so
/// placing the caret on keywords or prose never lights up unrelated tokens.
pub(crate) fn active_word_under_caret(
    lines: &[EditorLineView],
    cursor_line: u64,
) -> Option<String> {
    let line = lines.iter().find(|l| l.number == cursor_line)?;
    let cursor = line.cursor_in_slice?;
    let (word, start, end) = extract_identifier_at(&line.text, cursor)?;
    if !range_is_identifier_in_spans(&line.spans, start, end) {
        return None;
    }
    Some(word.to_owned())
}

/// Cached resolution for one emitted frame so `emit_line` avoids `O(visible_lines^2)` rescans.
struct CachedCaretWord {
    lines_ptr: usize,
    lines_len: usize,
    active_path_hash: u64,
    cursor_line: u64,
    cursor_col: u64,
    cursor_line_hash: u64,
    cursor_spans_hash: u64,
    first_line_num: u64,
    last_line_num: u64,
    selection: Option<(u64, u64)>,
    find_query_active: bool,
    find_query_hash: u64,
    resolved: Option<String>,
}

thread_local! {
    static CARET_WORD_CACHE: RefCell<Option<CachedCaretWord>> = const { RefCell::new(None) };
}

fn fnv1a_str(text: &str) -> u64 {
    let mut hash = 0xCBF2_9CE4_8422_2325_u64;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01B3_u64);
    }
    hash
}

/// Resolves the caret word (or single-word selection) for one editor row emission.
///
/// Caches the resolved word per frame snapshot so per-line callers execute only one scan per
/// frame instead of `O(visible_lines^2)`. Suppressed whenever the in-file Find bar has an
/// active non-empty query so occurrence boxes never clash with search highlights.
pub(crate) fn resolve_caret_word_for_emission(
    context: &crate::workbench_app::emit::common::RenderContext<'_>,
    selection: Option<(u64, u64)>,
) -> Option<String> {
    let find_query_active = is_find_query_active(context);
    let lines = &context.view.editor_lines;
    let lines_ptr = lines.as_ptr() as usize;
    let lines_len = lines.len();
    let active_path_hash = fnv1a_str(&context.view.active_path);
    let cursor_line = context.view.cursor_line;
    let cursor_col = context.view.cursor_column;
    let first_line_num = lines.first().map_or(0, |l| l.number);
    let last_line_num = lines.last().map_or(0, |l| l.number);
    let cursor_idx = lines.binary_search_by_key(&cursor_line, |l| l.number).ok();
    let cursor_line_hash = cursor_idx.map_or(0, |idx| fnv1a_str(&lines[idx].text));
    // Include syntax-span state so async lexing immediately clears cached keyword highlights.
    let cursor_spans_hash = cursor_idx.map_or(0, |idx| {
        lines[idx].spans.iter().fold(0_u64, |acc, s| {
            acc.wrapping_mul(0x0100_0000_01B3)
                ^ u64::from(s.start_byte)
                ^ (u64::from(s.end_byte) << 16)
                ^ (s.kind as u64)
        })
    });
    let find_query_hash = if context.shell.w6.find_replace.open {
        fnv1a_str(&context.shell.w6.find_replace.query)
    } else if context.shell.w6.find_open {
        fnv1a_str(&context.shell.w6.find_query)
    } else {
        0
    };
    if let Some(hit) = CARET_WORD_CACHE.with(|cell| {
        let borrow = cell.borrow();
        let entry = borrow.as_ref()?;
        (entry.lines_ptr == lines_ptr
            && entry.lines_len == lines_len
            && entry.active_path_hash == active_path_hash
            && entry.cursor_line == cursor_line
            && entry.cursor_col == cursor_col
            && entry.cursor_line_hash == cursor_line_hash
            && entry.cursor_spans_hash == cursor_spans_hash
            && entry.first_line_num == first_line_num
            && entry.last_line_num == last_line_num
            && entry.selection == selection
            && entry.find_query_active == find_query_active
            && entry.find_query_hash == find_query_hash)
            .then(|| entry.resolved.clone())
    }) {
        return hit;
    }
    let resolved = resolve_caret_word_uncached(context, selection, find_query_active);
    CARET_WORD_CACHE.with(|cell| {
        *cell.borrow_mut() = Some(CachedCaretWord {
            lines_ptr,
            lines_len,
            active_path_hash,
            cursor_line,
            cursor_col,
            cursor_line_hash,
            cursor_spans_hash,
            first_line_num,
            last_line_num,
            selection,
            find_query_active,
            find_query_hash,
            resolved: resolved.clone(),
        });
    });
    resolved
}

fn resolve_caret_word_uncached(
    context: &crate::workbench_app::emit::common::RenderContext<'_>,
    selection: Option<(u64, u64)>,
    find_query_active: bool,
) -> Option<String> {
    if find_query_active {
        return None;
    }
    let word = if let Some((sel_s, sel_e)) = selection {
        if sel_e <= sel_s || sel_e - sel_s > MAX_WORD_HIGHLIGHT_BYTES as u64 {
            return None;
        }
        let line = context.view.editor_lines.iter().find(|l| {
            let end = l.slice_start_byte.saturating_add(l.text.len() as u64);
            sel_s >= l.slice_start_byte && sel_e <= end
        })?;
        let local_s = (sel_s - line.slice_start_byte) as usize;
        let local_e = (sel_e - line.slice_start_byte) as usize;
        let selected = line.text.get(local_s..local_e)?;
        if !is_valid_occurrence_identifier(selected) {
            return None;
        }
        if !range_is_identifier_in_spans(&line.spans, local_s, local_e) {
            return None;
        }
        selected.to_owned()
    } else {
        active_word_under_caret(&context.view.editor_lines, context.view.cursor_line)?
    };
    // Suppress lone single-occurrence highlights so automatic boxes never mimic active selection.
    if !has_multiple_visible_occurrences(&context.view.editor_lines, &word) {
        return None;
    }
    Some(word)
}

/// Returns `true` as soon as `target` appears at least twice across visible editor lines.
#[must_use]
pub(crate) fn has_multiple_visible_occurrences(lines: &[EditorLineView], target: &str) -> bool {
    let mut total = 0_usize;
    for line in lines {
        total += find_visible_identifier_occurrences_in_slice(
            &line.text,
            &line.spans,
            0,
            target,
            2 - total,
        )
        .len();
        if total >= 2 {
            return true;
        }
    }
    false
}

/// Finds whole-word identifier occurrences inside a clipped line slice, excluding keywords,
/// comments, string literals, number literals, and Markdown code spans.
pub(crate) fn find_visible_identifier_occurrences_in_slice(
    slice_text: &str,
    line_spans: &[SyntaxSpanView],
    local_byte_start: usize,
    target: &str,
    max_matches: usize,
) -> Vec<(usize, usize)> {
    scan_line_occurrences(slice_text, target, max_matches)
        .into_iter()
        .filter(|&(s, e)| {
            range_is_identifier_in_spans(
                line_spans,
                local_byte_start.saturating_add(s),
                local_byte_start.saturating_add(e),
            )
        })
        .collect()
}

/// Finds whole-word byte ranges equal to `target` inside one visible line slice.
#[cfg(test)]
pub(crate) fn find_visible_word_occurrences(
    slice_text: &str,
    target: &str,
    max_matches: usize,
) -> Vec<(usize, usize)> {
    scan_line_occurrences(slice_text, target, max_matches)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_line(number: u64, text: &str, cursor_in_slice: Option<usize>) -> EditorLineView {
        EditorLineView {
            number,
            text: text.to_owned(),
            spans: Vec::new(),
            cursor_in_slice,
            slice_start_byte: 0,
            slice_start_col: 0,
            slice_applied: false,
        }
    }

    #[test]
    fn extracts_ascii_underscore_and_cjk_words_and_skips_numbers() {
        let line = "let alpha_1 = alpha_1 + 1234 + 中文词;";
        assert_eq!(word_under_caret_in_line(line, 4), Some("alpha_1"));
        assert_eq!(word_under_caret_in_line(line, 11), Some("alpha_1"));
        assert_eq!(word_under_caret_in_line(line, 12), None);
        assert_eq!(word_under_caret_in_line(line, 13), None);
        assert_eq!(word_under_caret_in_line(line, 25), None); // numeric token skipped
        let cjk_pos = line.find("中").unwrap_or(0);
        assert_eq!(word_under_caret_in_line(line, cjk_pos), Some("中文词"));
        assert_eq!(word_under_caret_in_line("let x = 1;", 4), None);
    }

    #[test]
    fn whole_word_occurrence_scan_ignores_substrings_and_caps_minified_lines() {
        let line = "foo foobar _foo foo_bar (foo) foo";
        let hits = find_visible_word_occurrences(line, "foo", 64);
        assert_eq!(hits.len(), 3);
        let matched: Vec<&str> = hits.iter().map(|&(s, e)| &line[s..e]).collect();
        assert_eq!(matched, vec!["foo", "foo", "foo"]);

        let long_line = "foo ".repeat(1200);
        assert!(find_visible_word_occurrences(&long_line, "foo", 64).is_empty());
        assert_eq!(find_visible_word_occurrences("foo foo foo foo", "foo", 2).len(), 2);
    }

    #[test]
    fn single_occurrence_word_is_suppressed_while_repeated_word_highlights() {
        let unique = vec![mk_line(1, "let line3 = 1;", None), mk_line(2, "let 你好 = 2;", None)];
        assert!(!has_multiple_visible_occurrences(&unique, "line3"));
        assert!(!has_multiple_visible_occurrences(&unique, "你好"));

        let repeated = vec![
            mk_line(1, "let alpha = 1;", Some(4)),
            mk_line(2, "let beta = alpha + 2;", None),
        ];
        assert!(has_multiple_visible_occurrences(&repeated, "alpha"));
        assert!(!has_multiple_visible_occurrences(&repeated, "beta"));
        assert_eq!(active_word_under_caret(&repeated, 1).as_deref(), Some("alpha"));
    }

    #[test]
    fn excludes_keywords_comments_and_strings_from_word_highlight() {
        let mut pkg_line = mk_line(1, "package com.example.visual;", Some(2));
        pkg_line.spans = vec![SyntaxSpanView {
            start_byte: 0,
            end_byte: 7,
            kind: SyntaxKind::Keyword,
        }];
        let mut doc_line = mk_line(14, " * typical DTO: package, imports, Javadoc", None);
        doc_line.spans = vec![SyntaxSpanView {
            start_byte: 0,
            end_byte: 41,
            kind: SyntaxKind::Comment,
        }];
        let lines = vec![pkg_line, doc_line.clone()];
        assert_eq!(active_word_under_caret(&lines, 1), None);
        assert!(!has_multiple_visible_occurrences(&lines, "package"));
        assert!(
            find_visible_identifier_occurrences_in_slice(
                &doc_line.text,
                &doc_line.spans,
                0,
                "package",
                16,
            )
            .is_empty()
        );

        let mixed = "let alpha = \"alpha\"; // alpha";
        let str_s = mixed.find("\"alpha\"").unwrap_or(0);
        let cmt_s = mixed.find("// alpha").unwrap_or(0);
        let spans = vec![
            SyntaxSpanView { start_byte: 0, end_byte: 3, kind: SyntaxKind::Keyword },
            SyntaxSpanView { start_byte: str_s as u32, end_byte: (str_s + 7) as u32, kind: SyntaxKind::String },
            SyntaxSpanView { start_byte: cmt_s as u32, end_byte: mixed.len() as u32, kind: SyntaxKind::Comment },
        ];
        let hits = find_visible_identifier_occurrences_in_slice(mixed, &spans, 0, "alpha", 16);
        assert_eq!(hits, vec![(4, 9)]);
    }

    #[test]
    fn find_query_active_suppresses_occurrence_resolution_even_for_different_query() {
        let mut shell = crate::workbench_app::shell_state::ShellState::default();
        assert!(!is_find_query_active_in_shell(&shell));

        shell.w6.find_replace.open_find();
        assert!(!is_find_query_active_in_shell(&shell)); // empty query does not suppress

        shell.w6.find_replace.query = "different_query".to_owned();
        assert!(is_find_query_active_in_shell(&shell));

        shell.w6.find_replace.close();
        assert!(!is_find_query_active_in_shell(&shell));

        shell.w6.find_open = true;
        shell.w6.find_query = "legacy_query".to_owned();
        assert!(is_find_query_active_in_shell(&shell));
    }
}
