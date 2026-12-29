// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded visible-slice word occurrence matching under the active editor caret.
//!
//! Mirrors Winc's `is_word_char` boundary rules (`ref/winc/crates/winc-app/src/view.rs:1445-1495`)
//! while scanning only visible line slices so huge or minified files never stall frame planning.

use std::cell::RefCell;

use crate::workbench_app::model::EditorLineView;

/// Maximum byte length of an identifier tracked for automatic word occurrence highlighting.
pub(crate) const MAX_WORD_HIGHLIGHT_BYTES: usize = 128;
/// Skip scanning very long lines (for example minified JS/JSON bundles) to protect frame time.
pub(crate) const MAX_LINE_SCAN_BYTES: usize = 4096;
/// Upper bound on emitted word occurrence spans per visible line slice.
pub(crate) const MAX_MATCHES_PER_LINE: usize = 64;

/// Matches Winc's identifier character class (`alphanumeric` or `_`, including Unicode letters).
#[inline]
pub(crate) fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Extracts the identifier word touching `byte_offset` inside `line_text`, if any.
///
/// Rejects single-byte ASCII letters/digits to avoid noisy highlights while typing short tokens,
/// while allowing 1+ char non-ASCII (CJK) identifiers and 2+ byte ASCII words.
pub(crate) fn word_under_caret_in_line(line_text: &str, byte_offset: usize) -> Option<&str> {
    if line_text.is_empty() || line_text.len() > MAX_LINE_SCAN_BYTES {
        return None;
    }
    let clamped = byte_offset.min(line_text.len());
    let anchor = if !line_text.is_char_boundary(clamped) {
        line_text
            .char_indices()
            .take_while(|&(i, _)| i < clamped)
            .last()
            .map_or(0, |(i, _)| i)
    } else {
        clamped
    };
    let on_right = line_text.get(anchor..).and_then(|s| s.chars().next()).is_some_and(is_word_char);
    let on_left = line_text.get(..anchor).and_then(|s| s.chars().next_back()).is_some_and(is_word_char);
    if !on_right && !on_left {
        return None;
    }
    let mut start = anchor;
    for (idx, ch) in line_text[..anchor].char_indices().rev() {
        if is_word_char(ch) {
            start = idx;
        } else {
            break;
        }
    }
    let mut end = anchor;
    for (rel, ch) in line_text[anchor..].char_indices() {
        if is_word_char(ch) {
            end = anchor + rel + ch.len_utf8();
        } else {
            break;
        }
    }
    let word = line_text.get(start..end)?;
    let byte_len = word.len();
    let eligible = if word.is_ascii() { byte_len >= 2 } else { !word.is_empty() };
    (eligible && byte_len <= MAX_WORD_HIGHLIGHT_BYTES).then_some(word)
}

/// Returns the active identifier word under the primary caret on `cursor_line`, if any.
pub(crate) fn active_word_under_caret(
    lines: &[EditorLineView],
    cursor_line: u64,
) -> Option<String> {
    let line = lines.iter().find(|l| l.number == cursor_line)?;
    let cursor = line.cursor_in_slice?;
    word_under_caret_in_line(&line.text, cursor).map(str::to_owned)
}

/// Cached resolution for one emitted frame so `emit_line` avoids `O(visible_lines^2)` rescans.
struct CachedCaretWord {
    lines_ptr: usize,
    lines_len: usize,
    active_path_hash: u64,
    cursor_line: u64,
    cursor_col: u64,
    cursor_line_hash: u64,
    first_line_num: u64,
    last_line_num: u64,
    selection: Option<(u64, u64)>,
    find_open: bool,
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
/// Caches the resolved word per frame snapshot `(lines identity, active path, cursor line/col,
/// active line text hash, viewport bounds, selection, find query)` so per-line callers in
/// `emit/editor.rs` execute only one scan per frame instead of `O(visible_lines^2)`.
pub(crate) fn resolve_caret_word_for_emission(
    context: &crate::workbench_app::emit::common::RenderContext<'_>,
    selection: Option<(u64, u64)>,
) -> Option<String> {
    let lines = &context.view.editor_lines;
    let lines_ptr = lines.as_ptr() as usize;
    let lines_len = lines.len();
    let active_path_hash = fnv1a_str(&context.view.active_path);
    let cursor_line = context.view.cursor_line;
    let cursor_col = context.view.cursor_column;
    let first_line_num = lines.first().map_or(0, |l| l.number);
    let last_line_num = lines.last().map_or(0, |l| l.number);
    let cursor_line_hash = lines
        .binary_search_by_key(&cursor_line, |l| l.number)
        .ok()
        .map_or(0, |idx| fnv1a_str(&lines[idx].text));
    let find_open = context.shell.w6.find_replace.open;
    let find_query_hash = if find_open {
        fnv1a_str(&context.shell.w6.find_replace.query)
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
            && entry.first_line_num == first_line_num
            && entry.last_line_num == last_line_num
            && entry.selection == selection
            && entry.find_open == find_open
            && entry.find_query_hash == find_query_hash)
            .then(|| entry.resolved.clone())
    }) {
        return hit;
    }
    let resolved = resolve_caret_word_uncached(context, selection);
    CARET_WORD_CACHE.with(|cell| {
        *cell.borrow_mut() = Some(CachedCaretWord {
            lines_ptr,
            lines_len,
            active_path_hash,
            cursor_line,
            cursor_col,
            cursor_line_hash,
            first_line_num,
            last_line_num,
            selection,
            find_open,
            find_query_hash,
            resolved: resolved.clone(),
        });
    });
    resolved
}

fn resolve_caret_word_uncached(
    context: &crate::workbench_app::emit::common::RenderContext<'_>,
    selection: Option<(u64, u64)>,
) -> Option<String> {
    let word = if let Some((sel_s, sel_e)) = selection {
        if sel_e <= sel_s || sel_e - sel_s > MAX_WORD_HIGHLIGHT_BYTES as u64 {
            return None;
        }
        let line = context
            .view
            .editor_lines
            .iter()
            .find(|l| {
                let end = l.slice_start_byte.saturating_add(l.text.len() as u64);
                sel_s >= l.slice_start_byte && sel_e <= end
            })?;
        let local_s = (sel_s - line.slice_start_byte) as usize;
        let local_e = (sel_e - line.slice_start_byte) as usize;
        let selected = line.text.get(local_s..local_e)?;
        if selected.is_empty() || !selected.chars().all(is_word_char) {
            return None;
        }
        if selected.is_ascii() && selected.len() < 2 {
            return None;
        }
        selected.to_owned()
    } else {
        active_word_under_caret(&context.view.editor_lines, context.view.cursor_line)?
    };
    if context.shell.w6.find_replace.open && context.shell.w6.find_replace.query == word {
        return None;
    }
    // Suppress lone single-occurrence highlights (e.g. a unique identifier or CJK word) so
    // automatic occurrence boxes never mimic active selection (`#1019`).
    if !has_multiple_visible_occurrences(&context.view.editor_lines, &word) {
        return None;
    }
    Some(word)
}

/// Returns `true` as soon as `target` appears at least twice across visible editor lines.
#[must_use]
pub(crate) fn has_multiple_visible_occurrences(
    lines: &[EditorLineView],
    target: &str,
) -> bool {
    let mut total = 0_usize;
    for line in lines {
        total += find_visible_word_occurrences(&line.text, target, 2 - total).len();
        if total >= 2 {
            return true;
        }
    }
    false
}

/// Finds whole-word byte ranges equal to `target` inside one visible line slice.
pub(crate) fn find_visible_word_occurrences(
    slice_text: &str,
    target: &str,
    max_matches: usize,
) -> Vec<(usize, usize)> {
    if slice_text.is_empty()
        || target.is_empty()
        || max_matches == 0
        || slice_text.len() > MAX_LINE_SCAN_BYTES
        || target.len() > MAX_WORD_HIGHLIGHT_BYTES
        || slice_text.len() < target.len()
    {
        return Vec::new();
    }
    let cap = max_matches.min(MAX_MATCHES_PER_LINE);
    let mut out = Vec::new();
    let mut search_from = 0usize;
    while search_from + target.len() <= slice_text.len() && out.len() < cap {
        let Some(rel) = slice_text[search_from..].find(target) else {
            break;
        };
        let start = search_from + rel;
        let end = start + target.len();
        let joined_before = slice_text[..start]
            .chars()
            .next_back()
            .is_some_and(is_word_char);
        let joined_after = slice_text[end..].chars().next().is_some_and(is_word_char);
        if !joined_before && !joined_after {
            out.push((start, end));
            search_from = end;
        } else if let Some(next_ch) = slice_text[start..].chars().next() {
            search_from = start + next_ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_ascii_underscore_and_cjk_words_only_at_valid_bounds() {
        let line = "let alpha_1 = alpha_1 + 中文词;";
        assert_eq!(word_under_caret_in_line(line, 4), Some("alpha_1"));
        assert_eq!(word_under_caret_in_line(line, 11), Some("alpha_1"));
        assert_eq!(word_under_caret_in_line(line, 12), None); // space between `alpha_1` and `=`
        assert_eq!(word_under_caret_in_line(line, 13), None); // `=` punctuation
        let cjk_pos = line.find("中").unwrap_or(0);
        assert_eq!(word_under_caret_in_line(line, cjk_pos), Some("中文词"));
        assert_eq!(word_under_caret_in_line("let x = 1;", 4), None); // 1-byte ASCII skipped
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
        let mk = |number, text: &str| EditorLineView {
            number,
            text: text.to_owned(),
            spans: Vec::new(),
            cursor_in_slice: None,
            slice_start_byte: 0,
            slice_start_col: 0,
            slice_applied: false,
        };
        let unique = vec![mk(1, "let line3 = 1;"), mk(2, "let 你好 = 2;")];
        assert!(!has_multiple_visible_occurrences(&unique, "line3"));
        assert!(!has_multiple_visible_occurrences(&unique, "你好"));

        let repeated = vec![mk(1, "let alpha = 1;"), mk(2, "let beta = alpha + 2;")];
        assert!(has_multiple_visible_occurrences(&repeated, "alpha"));
        assert!(!has_multiple_visible_occurrences(&repeated, "beta"));
    }
}
