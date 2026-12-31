// @author kongweiguang
#![deny(unsafe_code)]

//! Desktop IDE editing helpers: join/delete/sort lines, trim whitespace, and semantic selection.

use crate::editing_helpers::{closing_pair_for, word_bounds_at};

/// `Ctrl+Shift+J`: joins `[start_line..=end_line]` (or current + next line when single line).
///
/// Automatically strips redundant leading whitespace at each line junction and preserves CRLF
/// endings on the joined boundary when present.
#[must_use]
pub fn join_lines(text: &str, start_line: usize, end_line: usize) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() <= 1 || start_line >= lines.len() {
        return text.to_owned();
    }
    let last = if end_line > start_line {
        end_line.min(lines.len() - 1)
    } else {
        (start_line + 1).min(lines.len() - 1)
    };
    // Do not consume a trailing EOF newline when pressing Join on the final content line.
    if end_line <= start_line && last + 1 == lines.len() && lines[last].is_empty() {
        return text.to_owned();
    }
    let keep_cr = last + 1 < lines.len() && lines[last].ends_with('\r');
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    out.extend(lines[..start_line].iter().copied().map(str::to_owned));
    let mut joined = lines[start_line].trim_end_matches('\r').trim_end().to_owned();
    for line in &lines[start_line + 1..=last] {
        let trimmed = line.trim_end_matches('\r').trim_start();
        if !trimmed.is_empty() {
            if !joined.is_empty() {
                joined.push(' ');
            }
            joined.push_str(trimmed);
        }
    }
    if keep_cr {
        joined.push('\r');
    }
    out.push(joined);
    if last + 1 < lines.len() {
        out.extend(lines[last + 1..].iter().copied().map(str::to_owned));
    }
    out.join("\n")
}

/// `Ctrl+Y`: deletes `[start_line..=end_line]` cleanly without leaving stray blank lines.
#[must_use]
pub fn delete_lines(text: &str, start_line: usize, end_line: usize) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.is_empty() || start_line >= lines.len() {
        return text.to_owned();
    }
    let last = end_line.max(start_line).min(lines.len() - 1);
    let mut kept: Vec<&str> = Vec::with_capacity(lines.len());
    kept.extend_from_slice(&lines[..start_line]);
    if last + 1 < lines.len() {
        kept.extend_from_slice(&lines[last + 1..]);
    }
    kept.join("\n")
}

/// Options controlling line-sorting order and comparison mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SortLinesOptions {
    pub descending: bool,
    pub case_insensitive: bool,
    pub numeric: bool,
}

/// Sorts `[start_line..=end_line]` stably while preserving per-line LF/CRLF and trailing newline.
#[must_use]
pub fn sort_lines(
    text: &str,
    start_line: usize,
    end_line: usize,
    options: SortLinesOptions,
) -> String {
    let has_trailing_nl = text.ends_with('\n');
    let body = if has_trailing_nl {
        &text[..text.len() - 1]
    } else {
        text
    };
    let raw_lines: Vec<&str> = body.split('\n').collect();
    if raw_lines.len() <= 1 || start_line >= raw_lines.len() {
        return text.to_owned();
    }
    let cr_slots: Vec<bool> = raw_lines.iter().map(|l| l.ends_with('\r')).collect();
    let mut contents: Vec<&str> = raw_lines
        .iter()
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let last = end_line.max(start_line).min(contents.len() - 1);
    contents[start_line..=last].sort_by(|a, b| {
        let ord = if options.numeric {
            match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
                (Ok(x), Ok(y)) => x.total_cmp(&y),
                _ => cmp_str(a, b, options.case_insensitive),
            }
        } else {
            cmp_str(a, b, options.case_insensitive)
        };
        if options.descending { ord.reverse() } else { ord }
    });
    let mut out = String::with_capacity(text.len());
    for (idx, (content, has_cr)) in contents.into_iter().zip(cr_slots).enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(content);
        if has_cr {
            out.push('\r');
        }
    }
    if has_trailing_nl {
        out.push('\n');
    }
    out
}

/// `Ctrl+Shift+U`: toggles selection (or word under caret) between `UPPERCASE` and `lowercase`.
///
/// Unicode-safe: uses Rust full Unicode case mapping and returns the updated selection bounds so
/// repeating the shortcut cleanly cycles even when byte length changes (such as German sharp-s).
#[must_use]
pub fn toggle_case_selection(text: &str, start: usize, end: usize) -> (String, (usize, usize)) {
    let s = clamp_char_boundary(text, start.min(end));
    let e = clamp_char_boundary(text, start.max(end));
    let (ws, we) = if s == e {
        let Some(bounds) = unicode_word_bounds_at(text, s) else {
            return (text.to_owned(), (s, e));
        };
        bounds
    } else {
        (s, e)
    };
    let slice = &text[ws..we];
    let upper = slice.to_uppercase();
    let lower = slice.to_lowercase();
    if upper == lower {
        return (text.to_owned(), (ws, we));
    }
    let transformed = if slice == upper { lower } else { upper };
    let mut out = String::with_capacity(text.len() - (we - ws) + transformed.len());
    out.push_str(&text[..ws]);
    out.push_str(&transformed);
    out.push_str(&text[we..]);
    (out, (ws, ws + transformed.len()))
}

fn clamp_char_boundary(text: &str, byte_offset: usize) -> usize {
    let mut idx = byte_offset.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn is_unicode_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn unicode_word_bounds_at(text: &str, caret: usize) -> Option<(usize, usize)> {
    let line_start = text.get(..caret).and_then(|p| p.rfind('\n')).map_or(0, |i| i + 1);
    let line_end = text
        .get(caret..)
        .and_then(|p| p.find('\n'))
        .map_or(text.len(), |rel| caret + rel);
    let line = &text[line_start..line_end];
    let local = caret.saturating_sub(line_start).min(line.len());
    let anchor_at_right = line[local..].chars().next().is_some_and(is_unicode_word_char);
    let anchor_at_left = line[..local]
        .chars()
        .next_back()
        .is_some_and(is_unicode_word_char);
    if !anchor_at_right && !anchor_at_left {
        return None;
    }
    let mut s = local;
    let mut e = local;
    while let Some(prev) = line[..s].chars().next_back() {
        if !is_unicode_word_char(prev) {
            break;
        }
        s -= prev.len_utf8();
    }
    while let Some(next) = line[e..].chars().next() {
        if !is_unicode_word_char(next) {
            break;
        }
        e += next.len_utf8();
    }
    (s < e).then_some((line_start + s, line_start + e))
}

/// Trims trailing spaces and tabs on every line while preserving LF/CRLF endings.
#[must_use]
pub fn trim_trailing_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (idx, raw) in text.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if let Some(body) = raw.strip_suffix('\r') {
            out.push_str(body.trim_end_matches([' ', '\t']));
            out.push('\r');
        } else {
            out.push_str(raw.trim_end_matches([' ', '\t']));
        }
    }
    out
}

/// `Ctrl+W`: expands a selection step-by-step: word -> enclosing delimiters -> line -> full doc.
#[must_use]
pub fn extend_semantic_selection(text: &str, start: usize, end: usize) -> (usize, usize) {
    let len = text.len();
    let s = start.min(len);
    let e = end.min(len).max(s);
    if s == 0 && e == len {
        return (0, len);
    }
    if s == e {
        let (ws, we) = word_bounds_at(text, s);
        if ws < we {
            return (ws, we);
        }
    }
    if let Some((bs, be)) = enclosing_pair(text, s, e)
        && (bs < s || be > e)
    {
        return (bs, be);
    }
    let line_start = text.get(..s).and_then(|p| p.rfind('\n')).map_or(0, |i| i + 1);
    let line_end = text
        .get(e..)
        .and_then(|p| p.find('\n'))
        .map_or(len, |rel| e + rel);
    if line_start < s || line_end > e {
        return (line_start, line_end);
    }
    (0, len)
}

/// Wraps a non-empty selection in matching delimiters or inserts an auto-closed pair.
#[must_use]
pub fn wrap_or_close_pair(selected: &str, open: char) -> Option<(String, usize)> {
    let close = closing_pair_for(open)?;
    if selected.is_empty() {
        let mut s = String::with_capacity(open.len_utf8() + close.len_utf8());
        s.push(open);
        s.push(close);
        return Some((s, open.len_utf8()));
    }
    let mut s = String::with_capacity(selected.len() + open.len_utf8() + close.len_utf8());
    s.push(open);
    s.push_str(selected);
    s.push(close);
    Some((s, open.len_utf8() + selected.len()))
}

fn cmp_str(a: &str, b: &str, case_insensitive: bool) -> std::cmp::Ordering {
    if case_insensitive {
        a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
    } else {
        a.cmp(b)
    }
}

fn enclosing_pair(text: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let pairs = [(b'(', b')'), (b'[', b']'), (b'{', b'}'), (b'"', b'"'), (b'\'', b'\'')];
    for &(open, close) in &pairs {
        if open == close {
            let left = text.get(..start)?.rfind(open as char)?;
            let right_rel = text.get(end..)?.find(close as char)?;
            let right = end + right_rel + 1;
            if left < start && right > end {
                return Some((left, right));
            }
            continue;
        }
        let mut depth = 0usize;
        let mut open_pos = None;
        for idx in (0..start).rev() {
            match bytes[idx] {
                b if b == close => depth += 1,
                b if b == open => {
                    if depth == 0 {
                        open_pos = Some(idx);
                        break;
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        let Some(left) = open_pos else {
            continue;
        };
        let mut rdepth = 0usize;
        for (idx, &b) in bytes.iter().enumerate().skip(end) {
            match b {
                x if x == open => rdepth += 1,
                x if x == close => {
                    if rdepth == 0 {
                        return Some((left, idx + 1));
                    }
                    rdepth -= 1;
                }
                _ => {}
            }
        }
    }
    None
}
