// @author kongweiguang

//! Pure, UTF-8-safe editing ergonomics helpers shared by editor surfaces and commands.

mod brackets;
mod comments;
mod indent_guides;
pub mod pairs;

pub use brackets::find_matching_bracket;
pub use comments::{
    LinePrefixDelta, comment_prefix_for, comment_prefix_for_path, map_block_offsets,
    toggle_line_comments, toggle_line_comments_with_deltas,
};
pub use indent_guides::{
    ActiveScopeGuide, IndentGuideMark, MAX_ACTIVE_SCOPE_SCAN_LINES, compute_active_scope_guide,
    compute_indent_guides_with_active_scope,
};
pub use pairs::{
    AutoPairDecision, CJK_PAIRS, before_gap, closing_pair_for, closing_pair_for_language,
    follows_word_or_quote, inside_empty_pair, newline_between_brackets, plan_pair_insert,
    should_auto_close, should_skip_close,
};

/// Character equivalence classes used for word-selection boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CharClass {
    /// ASCII identifier characters (`[A-Za-z0-9_]`).
    AsciiWord,
    /// CJK ideograph runs.
    Cjk,
    /// Unicode whitespace runs.
    Whitespace,
    /// Punctuation, symbols, and other non-word characters.
    Punctuation,
}

/// Returns the `(start_byte, end_byte)` word-selection bounds surrounding `byte_offset`.
///
/// Clamps `byte_offset` safely to a UTF-8 character boundary within `0..=line.len()`.
/// When `byte_offset` sits at EOF on a non-empty line, the run immediately before EOF is
/// selected so trailing-cursor selection remains intuitive.
#[must_use]
pub fn word_bounds_at(line: &str, byte_offset: usize) -> (usize, usize) {
    if line.is_empty() {
        return (0, 0);
    }
    let caret = clamp_char_boundary(line, byte_offset);
    let (mut start, mut end, anchor) = if caret == line.len() {
        let Some(ch) = line[..caret].chars().next_back() else {
            return (0, 0);
        };
        (caret - ch.len_utf8(), caret, ch)
    } else {
        let Some(ch) = line[caret..].chars().next() else {
            return (caret, caret);
        };
        (caret, caret + ch.len_utf8(), ch)
    };
    let target = classify_char(anchor);
    if target == CharClass::Cjk && is_cjk_particle(anchor) {
        return (start, end);
    }
    while let Some(prev) = line[..start].chars().next_back() {
        if classify_char(prev) != target || (target == CharClass::Cjk && is_cjk_particle(prev)) {
            break;
        }
        start -= prev.len_utf8();
    }
    while let Some(next) = line[end..].chars().next() {
        if classify_char(next) != target || (target == CharClass::Cjk && is_cjk_particle(next)) {
            break;
        }
        end += next.len_utf8();
    }
    (start, end)
}

/// Common single-character CJK particles / function words used as natural double-click boundaries
/// so double-clicking inside Chinese prose selects a local phrase rather than an entire sentence.
const fn is_cjk_particle(ch: char) -> bool {
    matches!(
        ch,
        '\u{7684}' | '\u{4E86}' | '\u{662F}' | '\u{5728}' | '\u{548C}' | '\u{4E0E}' | '\u{53CA}'
            | '\u{6216}' | '\u{800C}' | '\u{4F46}' | '\u{88AB}' | '\u{628A}' | '\u{7ED9}'
            | '\u{5230}' | '\u{4ECE}' | '\u{4E3A}' | '\u{4EE5}' | '\u{4E8E}' | '\u{4E4B}'
            | '\u{4E5F}' | '\u{90FD}' | '\u{5C31}' | '\u{4FBF}' | '\u{5374}' | '\u{5F88}'
            | '\u{8FD9}' | '\u{90A3}' | '\u{7740}' | '\u{8FC7}' | '\u{5F97}' | '\u{5730}'
    )
}

/// Computes the leading indentation for a newly inserted line after `line_before_cursor`.
///
/// Preserves existing leading whitespace and appends one indent level when the trimmed line
/// ends with `{`, `(`, `[`, or `:` (supporting C-like, Rust, Python, and YAML blocks).
#[must_use]
pub fn auto_indent_after_newline(line_before_cursor: &str, tab_width: usize) -> String {
    let leading_len = line_before_cursor.len() - line_before_cursor.trim_start().len();
    let leading = &line_before_cursor[..leading_len];
    let mut indent = leading.to_owned();
    if line_before_cursor
        .trim_end()
        .ends_with(['{', '(', '[', ':'])
    {
        if leading.starts_with('\t') {
            indent.push('\t');
        } else {
            indent.extend(std::iter::repeat_n(' ', tab_width));
        }
    }
    indent
}

/// Clamps `byte_offset` backward to a valid UTF-8 character boundary within `text`.
pub(super) fn clamp_char_boundary(text: &str, byte_offset: usize) -> usize {
    let mut index = byte_offset.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Classifies a Unicode scalar into a word-selection run category.
fn classify_char(ch: char) -> CharClass {
    if ch.is_ascii_alphanumeric() || ch == '_' {
        CharClass::AsciiWord
    } else if ch.is_whitespace() {
        CharClass::Whitespace
    } else if is_cjk_ideograph(ch) {
        CharClass::Cjk
    } else {
        CharClass::Punctuation
    }
}

/// Reports whether `ch` belongs to a CJK Unified or Compatibility Ideograph block.
fn is_cjk_ideograph(ch: char) -> bool {
    matches!(
        ch,
        '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{323AF}'
    )
}
