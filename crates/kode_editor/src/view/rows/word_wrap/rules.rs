// @author kongweiguang
#![deny(unsafe_code)]

//! CJK kinsoku prohibition sets, wide-cell classification, and break eligibility rules.

/// Returns whether a break is allowed between adjacent characters `prev` and `next`.
#[must_use]
pub fn can_break_between(prev: char, next: char) -> bool {
    if no_line_start(next) || no_line_end(prev) {
        return false;
    }
    if prev == ' ' || prev == '\t' {
        return next != ' ' && next != '\t';
    }
    if is_wide_cjk(prev) || is_wide_cjk(next) {
        return true;
    }
    matches!(
        prev,
        '-' | '/' | ',' | ';' | ')' | ']' | '}' | '>' | '|' | '&' | '?' | '!' | ':'
    ) && !next.is_ascii_punctuation()
}

/// Returns `true` for East Asian kinsoku characters prohibited at the start of a wrapped row.
#[must_use]
pub fn no_line_start(ch: char) -> bool {
    matches!(
        ch,
        '\u{FF0C}'
            | '\u{3002}'
            | '\u{3001}'
            | '\u{FF1B}'
            | '\u{FF1A}'
            | '\u{FF1F}'
            | '\u{FF01}'
            | '\u{FF09}'
            | '\u{3011}'
            | '\u{300D}'
            | '\u{300F}'
            | '\u{300B}'
            | '\u{3009}'
            | '\u{201D}'
            | '\u{2019}'
            | '\u{2026}'
            | '\u{00B7}'
            | '\u{FF5E}'
            | '%'
            | '\u{2030}'
            | ')'
            | ']'
            | '}'
            | ','
            | '.'
            | ';'
            | ':'
            | '!'
            | '?'
            | '\u{30FC}'
            | '\u{309D}'
            | '\u{309E}'
            | '\u{3005}'
    ) || matches!(
        ch,
        '\u{3041}'
            | '\u{3043}'
            | '\u{3045}'
            | '\u{3047}'
            | '\u{3049}'
            | '\u{3063}'
            | '\u{3083}'
            | '\u{3085}'
            | '\u{3087}'
            | '\u{308E}'
            | '\u{3095}'
            | '\u{3096}'
            | '\u{30A1}'
            | '\u{30A3}'
            | '\u{30A5}'
            | '\u{30A7}'
            | '\u{30A9}'
            | '\u{30C3}'
            | '\u{30E3}'
            | '\u{30E5}'
            | '\u{30E7}'
            | '\u{30EE}'
            | '\u{30F5}'
            | '\u{30F6}'
    )
}

/// Returns `true` for East Asian kinsoku opening brackets/quotes prohibited at row end.
#[must_use]
pub fn no_line_end(ch: char) -> bool {
    matches!(
        ch,
        '\u{FF08}'
            | '\u{3010}'
            | '\u{300C}'
            | '\u{300E}'
            | '\u{300A}'
            | '\u{3008}'
            | '\u{201C}'
            | '\u{2018}'
            | '('
            | '['
            | '{'
            | '$'
            | '\u{FFE5}'
            | '#'
    )
}

/// Returns `true` for CJK ideographs, kana, Hangul, and fullwidth forms treated as 2-cell wide.
#[must_use]
pub fn is_wide_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x3FFFD
    )
}

/// Computes the display cell width of a single Unicode scalar at `col`.
#[must_use]
pub fn display_cell_width(ch: char, col: usize, tab_width: usize) -> usize {
    if ch == '\t' {
        let tab = tab_width.max(1);
        return tab - col % tab;
    }
    if ch.is_control() {
        return 0;
    }
    if is_wide_cjk(ch) { 2 } else { 1 }
}
