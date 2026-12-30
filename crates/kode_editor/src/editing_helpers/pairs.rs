// @author kongweiguang
#![deny(unsafe_code)]

//! Smart auto-pair insertion, skip-over, empty-pair double-delete, and bracket newline splitting.

use kode_buffer::LineEnding;

use crate::Language;

/// Fullwidth CJK bracket and quote pairs matched when editing prose or Markdown.
pub const CJK_PAIRS: [(char, char); 7] = [
    ('\u{FF08}', '\u{FF09}'), // fullwidth parens
    ('\u{3010}', '\u{3011}'), // lenticular brackets
    ('\u{300A}', '\u{300B}'), // double angle brackets
    ('\u{300C}', '\u{300D}'), // corner brackets
    ('\u{300E}', '\u{300F}'), // white corner brackets
    ('\u{201C}', '\u{201D}'), // double curly quotes
    ('\u{2018}', '\u{2019}'), // single curly quotes
];

/// Outcome of evaluating a single typed character against auto-pair rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoPairDecision {
    /// Insert the character literally without pairing or skipping.
    InsertLiteral,
    /// Skip over the matching closing delimiter already right after the caret.
    SkipClosing,
    /// Insert both `open` and `close`, placing the caret (or wrapped selection) between them.
    InsertPair { open: char, close: char },
}

/// Returns the matching auto-closing delimiter for common bracket and quote characters.
///
/// Includes backticks alongside brackets and quotes; language-specific exemptions such as
/// Rust lifetimes are enforced by [`should_auto_close`] and [`plan_pair_insert`].
#[must_use]
pub const fn closing_pair_for(ch: char) -> Option<char> {
    match ch {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '"' => Some('"'),
        '\'' => Some('\''),
        '`' => Some('`'),
        _ => None,
    }
}

/// Returns the closing delimiter when CJK auto-pairing is enabled for `language`.
#[must_use]
pub fn closing_pair_for_language(language: Option<Language>, ch: char) -> Option<char> {
    if let Some(close) = closing_pair_for(ch) {
        return Some(close);
    }
    if allows_cjk_pairs(language) {
        return CJK_PAIRS
            .iter()
            .find(|&&(open, _)| open == ch)
            .map(|&(_, close)| close);
    }
    None
}

/// Reports whether `next_char` represents a gap where auto-closing is safe.
///
/// Auto-closing right before an identifier or opening quote would produce stray delimiters;
/// only EOF, whitespace, closing brackets, and common separators qualify as gaps.
#[must_use]
pub fn before_gap(next_char: Option<char>) -> bool {
    next_char.is_none_or(|n| {
        n.is_whitespace()
            || matches!(n, ')' | ']' | '}' | ',' | ';' | ':')
            || matches!(
                n,
                '\u{FF09}'
                    | '\u{3011}'
                    | '\u{300B}'
                    | '\u{300D}'
                    | '\u{300F}'
                    | '\u{201D}'
                    | '\u{2019}'
                    | '\u{FF0C}'
                    | '\u{3002}'
                    | '\u{3001}'
                    | '\u{FF1B}'
                    | '\u{FF1A}'
                    | '\u{FF01}'
                    | '\u{FF1F}'
            )
    })
}

/// Reports whether a quote preceded by `prev_char` is likely an apostrophe, escape, or repeated fence.
///
/// Rejects auto-closing after word characters (`don't`), backslashes (`\"`), and identical quotes
/// (`"""`, `` ``` ``).
#[must_use]
pub fn follows_word_or_quote(prev_char: Option<char>, quote: char) -> bool {
    prev_char.is_some_and(|p| p.is_alphanumeric() || p == '_' || p == '\\' || p == quote)
}

/// Reports whether typing `open` with a collapsed caret should auto-insert its closing delimiter.
#[must_use]
pub fn should_auto_close(
    language: Option<Language>,
    open: char,
    prev_char: Option<char>,
    next_char: Option<char>,
) -> bool {
    let Some(_close) = closing_pair_for_language(language, open) else {
        return false;
    };
    if open == '\'' && !uses_single_quote_string(language) {
        return false;
    }
    if matches!(open, '"' | '\'' | '`') && follows_word_or_quote(prev_char, open) {
        return false;
    }
    before_gap(next_char)
}

/// Reports whether typing `ch` with a collapsed caret should skip an identical next delimiter.
#[must_use]
pub fn should_skip_close(language: Option<Language>, ch: char, next_char: Option<char>) -> bool {
    if next_char != Some(ch) {
        return false;
    }
    matches!(ch, ')' | ']' | '}' | '"' | '\'' | '`')
        || (allows_cjk_pairs(language) && CJK_PAIRS.iter().any(|&(_, close)| close == ch))
}

/// Plans how a single typed character should behave for pairing, wrapping, or skip-over.
#[must_use]
pub fn plan_pair_insert(
    language: Option<Language>,
    ch: char,
    has_selection: bool,
    prev_char: Option<char>,
    next_char: Option<char>,
) -> AutoPairDecision {
    if has_selection {
        return match closing_pair_for_language(language, ch) {
            Some(close) => AutoPairDecision::InsertPair { open: ch, close },
            None => AutoPairDecision::InsertLiteral,
        };
    }
    if should_skip_close(language, ch, next_char) {
        return AutoPairDecision::SkipClosing;
    }
    if should_auto_close(language, ch, prev_char, next_char)
        && let Some(close) = closing_pair_for_language(language, ch)
    {
        return AutoPairDecision::InsertPair { open: ch, close };
    }
    AutoPairDecision::InsertLiteral
}

/// Reports whether `caret_byte` sits between an empty matched pair that Backspace should double-delete.
///
/// Reuses quote pairing guards so `"a"|"b"` does not delete the adjacent quotes of two strings
/// and Rust lifetimes (`'|'`) are left untouched.
#[must_use]
pub fn inside_empty_pair(language: Option<Language>, text: &str, caret_byte: usize) -> bool {
    let caret = super::clamp_char_boundary(text, caret_byte);
    let (Some(open), Some(close)) = (
        text[..caret].chars().next_back(),
        text[caret..].chars().next(),
    ) else {
        return false;
    };
    let open_byte = caret - open.len_utf8();
    let after_close = caret + close.len_utf8();
    match (open, close) {
        ('(', ')') | ('[', ']') | ('{', '}') => true,
        ('"', '"') => quote_pair_valid(text, open_byte, after_close, open),
        ('\'', '\'') => {
            uses_single_quote_string(language)
                && quote_pair_valid(text, open_byte, after_close, open)
        }
        ('`', '`') => quote_pair_valid(text, open_byte, after_close, open),
        pair => allows_cjk_pairs(language) && CJK_PAIRS.contains(&pair),
    }
}

/// Computes a 3-line bracket split when Enter is pressed between matching `{|}`, `(|)`, or `[|]`.
///
/// Returns `(inserted_text, caret_offset_within_inserted)` using `line_ending`, or `None` when
/// the caret is not immediately between a matching bracket pair.
#[must_use]
pub fn newline_between_brackets(
    line_before_caret: &str,
    line_after_caret: &str,
    tab_width: usize,
    use_tabs: bool,
    line_ending: LineEnding,
) -> Option<(String, usize)> {
    let before = line_before_caret.chars().rev().find(|c| !c.is_whitespace());
    let after = line_after_caret.chars().find(|c| !c.is_whitespace());
    let is_pair = matches!(
        (before, after),
        (Some('{'), Some('}')) | (Some('('), Some(')')) | (Some('['), Some(']'))
    );
    if !is_pair {
        return None;
    }
    let lead_len = line_before_caret.len() - line_before_caret.trim_start().len();
    let base_indent = &line_before_caret[..lead_len];
    let unit = if use_tabs {
        "\t".to_owned()
    } else {
        " ".repeat(tab_width.max(1))
    };
    let eol = line_ending.as_str();
    let mut inserted = String::with_capacity(eol.len() * 2 + base_indent.len() * 2 + unit.len());
    inserted.push_str(eol);
    inserted.push_str(base_indent);
    inserted.push_str(&unit);
    let caret_rel = inserted.len();
    inserted.push_str(eol);
    inserted.push_str(base_indent);
    Some((inserted, caret_rel))
}

/// Reports whether single quotes delimit string literals in `language`.
///
/// Rust uses `'` predominantly for lifetime annotations and char literals, so auto-closing is off.
const fn uses_single_quote_string(language: Option<Language>) -> bool {
    !matches!(language, Some(Language::Rust))
}

/// Reports whether fullwidth CJK bracket/quote pairs should auto-close for `language`.
const fn allows_cjk_pairs(language: Option<Language>) -> bool {
    matches!(language, None | Some(Language::Markdown))
}

/// Checks that the two identical quotes around a caret look like an empty auto-closed pair.
fn quote_pair_valid(text: &str, open_byte: usize, after_close: usize, quote: char) -> bool {
    let prev = text[..open_byte].chars().next_back();
    let next = text[after_close..].chars().next();
    !follows_word_or_quote(prev, quote) && before_gap(next)
}
