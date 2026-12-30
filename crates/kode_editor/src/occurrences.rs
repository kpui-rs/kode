// @author kongweiguang
#![deny(unsafe_code)]

//! Pure, zero-UI viewport-scoped same-identifier occurrence extraction and scanning helpers.
//!
//! All scanning functions are strictly bounded by line length, identifier length, visible viewport
//! range (`first_visible..=last_visible`), and per-line / per-viewport match caps so typing and
//! scrolling remain `O(visible lines)` even on 20,000+ line or minified documents.

/// Maximum byte length of an identifier tracked for automatic occurrence highlighting.
pub const MAX_OCCURRENCE_WORD_BYTES: usize = 128;
/// Skip scanning very long lines (such as minified bundles) to protect frame latency.
pub const MAX_OCCURRENCE_LINE_BYTES: usize = 4096;
/// Upper bound on emitted occurrence spans per single line slice.
pub const MAX_OCCURRENCES_PER_LINE: usize = 64;
/// Upper bound on emitted occurrence spans across one entire visible viewport.
pub const MAX_OCCURRENCES_PER_VIEWPORT: usize = 256;

/// Sorted list of unambiguous keywords excluded from unlexed identifier occurrence matching.
///
/// Lexed documents additionally exclude language-specific keyword, comment, string, number,
/// and markup spans reported by the active syntax engine.
const COMMON_KEYWORDS: &[&str] = &[
    "abstract",
    "async",
    "await",
    "break",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "def",
    "default",
    "delete",
    "elif",
    "else",
    "enum",
    "export",
    "extends",
    "extern",
    "false",
    "finally",
    "fn",
    "for",
    "function",
    "if",
    "impl",
    "implements",
    "import",
    "interface",
    "let",
    "loop",
    "mod",
    "mut",
    "null",
    "nullptr",
    "package",
    "private",
    "protected",
    "pub",
    "public",
    "return",
    "static",
    "struct",
    "super",
    "switch",
    "this",
    "throw",
    "trait",
    "true",
    "try",
    "typeof",
    "unsafe",
    "use",
    "var",
    "void",
    "where",
    "while",
    "yield",
];

/// One whole-word occurrence located inside a visible viewport line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportOccurrence {
    /// Zero-based index into the caller's line slice (`first_visible..=last_visible`).
    pub line_index: usize,
    /// Inclusive UTF-8 start byte offset inside that line.
    pub start_byte: usize,
    /// Exclusive UTF-8 end byte offset inside that line.
    pub end_byte: usize,
}

/// Returns `true` for characters that belong to an identifier token (`alphanumeric` or `_`).
#[inline]
#[must_use]
pub fn is_identifier_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Returns `true` when `word` is an integer or numeric token that should not be highlighted.
#[inline]
#[must_use]
pub fn is_numeric_token(word: &str) -> bool {
    word.starts_with(|ch: char| ch.is_ascii_digit())
        || (!word.is_empty() && word.chars().all(char::is_numeric))
}

/// Returns `true` when `word` matches an unambiguous keyword excluded from bare occurrence scans.
#[inline]
#[must_use]
pub fn is_common_keyword(word: &str) -> bool {
    COMMON_KEYWORDS.binary_search(&word).is_ok()
}

/// Returns `true` when `word` is eligible for automatic same-identifier occurrence highlighting.
///
/// Rejects empty tokens, tokens exceeding `MAX_OCCURRENCE_WORD_BYTES`, single-byte ASCII tokens,
/// numeric tokens, non-identifier characters, and unambiguous language keywords. Multi-byte
/// non-ASCII (for example CJK) identifiers of length `>= 1` char are permitted.
#[must_use]
pub fn is_valid_occurrence_identifier(word: &str) -> bool {
    if word.is_empty() || word.len() > MAX_OCCURRENCE_WORD_BYTES {
        return false;
    }
    if word.is_ascii() && word.len() < 2 {
        return false;
    }
    if !word.chars().all(is_identifier_char) {
        return false;
    }
    if is_numeric_token(word) || is_common_keyword(word) {
        return false;
    }
    true
}

/// Extracts `(word, start_byte, end_byte)` for the valid identifier touching `byte_offset`.
///
/// Clamps `byte_offset` down to a valid UTF-8 character boundary and rejects lines longer than
/// `MAX_OCCURRENCE_LINE_BYTES` as well as keywords, numbers, and 1-byte ASCII tokens.
#[must_use]
pub fn extract_identifier_at(line_text: &str, byte_offset: usize) -> Option<(&str, usize, usize)> {
    if line_text.is_empty() || line_text.len() > MAX_OCCURRENCE_LINE_BYTES {
        return None;
    }
    let clamped = byte_offset.min(line_text.len());
    let anchor = if line_text.is_char_boundary(clamped) {
        clamped
    } else {
        line_text
            .char_indices()
            .take_while(|&(i, _)| i < clamped)
            .last()
            .map_or(0, |(i, _)| i)
    };
    let on_right = line_text
        .get(anchor..)
        .and_then(|s| s.chars().next())
        .is_some_and(is_identifier_char);
    let on_left = line_text
        .get(..anchor)
        .and_then(|s| s.chars().next_back())
        .is_some_and(is_identifier_char);
    if !on_right && !on_left {
        return None;
    }
    let mut start = anchor;
    for (idx, ch) in line_text[..anchor].char_indices().rev() {
        if is_identifier_char(ch) {
            start = idx;
        } else {
            break;
        }
    }
    let mut end = anchor;
    for (rel, ch) in line_text[anchor..].char_indices() {
        if is_identifier_char(ch) {
            end = anchor + rel + ch.len_utf8();
        } else {
            break;
        }
    }
    let word = line_text.get(start..end)?;
    is_valid_occurrence_identifier(word).then_some((word, start, end))
}

/// Finds whole-word byte ranges equal to `target` inside one line slice.
///
/// Matches strictly respect identifier boundaries so `foo` never matches `foobar` or `foo_bar`.
#[must_use]
pub fn scan_line_occurrences(
    line_text: &str,
    target: &str,
    max_matches: usize,
) -> Vec<(usize, usize)> {
    if line_text.is_empty()
        || target.is_empty()
        || max_matches == 0
        || line_text.len() > MAX_OCCURRENCE_LINE_BYTES
        || target.len() > MAX_OCCURRENCE_WORD_BYTES
        || line_text.len() < target.len()
    {
        return Vec::new();
    }
    let cap = max_matches.min(MAX_OCCURRENCES_PER_LINE);
    let mut out = Vec::new();
    let mut search_from = 0_usize;
    while search_from + target.len() <= line_text.len() && out.len() < cap {
        let Some(rel) = line_text[search_from..].find(target) else {
            break;
        };
        let start = search_from + rel;
        let end = start + target.len();
        let joined_before = line_text[..start]
            .chars()
            .next_back()
            .is_some_and(is_identifier_char);
        let joined_after = line_text[end..]
            .chars()
            .next()
            .is_some_and(is_identifier_char);
        if !joined_before && !joined_after {
            out.push((start, end));
            search_from = end;
        } else if let Some(next_ch) = line_text[start..].chars().next() {
            search_from = start + next_ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// Scans whole-word occurrences of `target` strictly within `lines[first_visible..=last_visible]`.
///
/// Never reads lines outside the visible viewport bounds and stops as soon as `max_hits`
/// (clamped to `MAX_OCCURRENCES_PER_VIEWPORT`) occurrences have been collected.
#[must_use]
pub fn scan_viewport_occurrences(
    lines: &[&str],
    first_visible: usize,
    last_visible: usize,
    target: &str,
    max_hits: usize,
) -> Vec<ViewportOccurrence> {
    if lines.is_empty()
        || max_hits == 0
        || first_visible >= lines.len()
        || first_visible > last_visible
        || !is_valid_occurrence_identifier(target)
    {
        return Vec::new();
    }
    let end_idx = last_visible.min(lines.len() - 1);
    let cap = max_hits.min(MAX_OCCURRENCES_PER_VIEWPORT);
    let mut out = Vec::new();
    for (line_index, &line_text) in lines.iter().enumerate().take(end_idx + 1).skip(first_visible) {
        let remaining = cap.saturating_sub(out.len());
        if remaining == 0 {
            break;
        }
        for (start_byte, end_byte) in scan_line_occurrences(line_text, target, remaining) {
            out.push(ViewportOccurrence {
                line_index,
                start_byte,
                end_byte,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_keywords_table_is_sorted_for_binary_search() {
        for pair in COMMON_KEYWORDS.windows(2) {
            assert!(
                pair[0] < pair[1],
                "COMMON_KEYWORDS out of order: {:?} >= {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn extract_identifier_handles_bounds_unicode_and_filters_noise() {
        let line = "let alpha_1 = 42 + x + 中文词 + return;";
        assert_eq!(extract_identifier_at(line, 0), None); // keyword `let`
        assert_eq!(extract_identifier_at(line, 4), Some(("alpha_1", 4, 11)));
        assert_eq!(extract_identifier_at(line, 11), Some(("alpha_1", 4, 11)));
        assert_eq!(extract_identifier_at(line, 12), None); // space
        assert_eq!(extract_identifier_at(line, 14), None); // numeric `42`
        assert_eq!(extract_identifier_at(line, 19), None); // 1-byte ASCII `x`
        let cjk_pos = line.find("中").unwrap();
        assert_eq!(
            extract_identifier_at(line, cjk_pos),
            Some(("中文词", cjk_pos, cjk_pos + "中文词".len()))
        );
        let ret_pos = line.find("return").unwrap();
        assert_eq!(extract_identifier_at(line, ret_pos), None); // keyword `return`
    }

    #[test]
    fn scan_line_respects_whole_word_boundaries_and_caps_minified_lines() {
        let line = "foo foobar _foo foo_bar (foo) foo";
        let hits = scan_line_occurrences(line, "foo", 64);
        let matched: Vec<&str> = hits.iter().map(|&(s, e)| &line[s..e]).collect();
        assert_eq!(matched, vec!["foo", "foo", "foo"]);

        let minified = "foo ".repeat(1200);
        assert!(scan_line_occurrences(&minified, "foo", 64).is_empty());
        assert_eq!(scan_line_occurrences("foo foo foo foo", "foo", 2).len(), 2);
    }

    #[test]
    fn scan_viewport_is_strictly_bounded_on_20000_line_document() {
        let lines: Vec<String> = (0..20_000)
            .map(|i| {
                if i % 10 == 0 {
                    "let target_sym = target_sym + target_symbol;".to_string()
                } else {
                    "let other_var = 12345;".to_string()
                }
            })
            .collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();

        let hits = scan_viewport_occurrences(&refs, 10_000, 10_049, "target_sym", 256);
        assert_eq!(hits.len(), 10);
        assert!(hits.iter().all(|h| (10_000..=10_049).contains(&h.line_index)));
        for h in &hits {
            assert_eq!(&refs[h.line_index][h.start_byte..h.end_byte], "target_sym");
        }

        // Dense viewport stops cleanly at MAX_OCCURRENCES_PER_VIEWPORT (256).
        let dense_line = "tok ".repeat(20);
        let dense: Vec<&str> = vec![dense_line.as_str(); 50];
        let capped = scan_viewport_occurrences(&dense, 0, 49, "tok", 1_000);
        assert_eq!(capped.len(), MAX_OCCURRENCES_PER_VIEWPORT);

        // Keywords and numeric tokens return zero hits.
        assert!(scan_viewport_occurrences(&refs, 0, 49, "let", 256).is_empty());
        assert!(scan_viewport_occurrences(&refs, 0, 49, "12345", 256).is_empty());
    }
}
