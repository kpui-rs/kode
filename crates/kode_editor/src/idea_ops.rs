// @author kongweiguang
#![deny(unsafe_code)]

//! `IntelliJ` IDEA editing helpers: join/delete/sort lines, trim whitespace, and semantic selection.

use crate::editing_helpers::{closing_pair_for, word_bounds_at};

/// `Ctrl+Shift+J`: joins `[start_line..=end_line]` (or current + next line when single line).
///
/// Automatically strips redundant leading whitespace at each line junction.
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
    let mut out = Vec::with_capacity(lines.len());
    out.extend_from_slice(&lines[..start_line]);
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
    out.push(joined.as_str());
    if last + 1 < lines.len() {
        out.extend_from_slice(&lines[last + 1..]);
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

/// Sorts `[start_line..=end_line]` lexicographically or numerically while preserving EOL.
#[must_use]
pub fn sort_lines(
    text: &str,
    start_line: usize,
    end_line: usize,
    options: SortLinesOptions,
) -> String {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.len() <= 1 || start_line >= lines.len() {
        return text.to_owned();
    }
    let last = end_line.max(start_line).min(lines.len() - 1);
    let slice = &mut lines[start_line..=last];
    slice.sort_by(|a, b| {
        let aa = a.trim_end_matches('\r');
        let bb = b.trim_end_matches('\r');
        let ord = if options.numeric {
            match (aa.trim().parse::<f64>(), bb.trim().parse::<f64>()) {
                (Ok(x), Ok(y)) => x.total_cmp(&y),
                _ => cmp_str(aa, bb, options.case_insensitive),
            }
        } else {
            cmp_str(aa, bb, options.case_insensitive)
        };
        if options.descending { ord.reverse() } else { ord }
    });
    lines.join("\n")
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
