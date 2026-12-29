// @author kongweiguang
#![deny(unsafe_code)]

//! Fuzzy completion ranking and LSP snippet expansion (`$0`, `$1`, `${1:def}`, `${1|a,b|}`).

use crate::completion_tx::CompletionEditItem;

/// Computes a deterministic fuzzy match score for `label` against `prefix`.
///
/// Higher scores indicate stronger matches: exact > case-insensitive exact > prefix >
/// word-boundary/camelCase/snake_case > contiguous substring > ordered subsequence.
/// Returns `None` when `prefix` is non-empty and not an ordered subsequence of `label`.
#[must_use]
pub fn completion_fuzzy_score(label: &str, prefix: &str) -> Option<u32> {
    let query = prefix.trim();
    if query.is_empty() {
        return Some(1);
    }
    if label == query {
        return Some(10_000);
    }
    let label_lower = label.to_ascii_lowercase();
    let query_lower = query.to_ascii_lowercase();
    if label_lower == query_lower {
        return Some(9_000);
    }
    if label.starts_with(query) {
        return Some(8_000_u32.saturating_sub(label.len().min(500) as u32));
    }
    if label_lower.starts_with(&query_lower) {
        return Some(7_000_u32.saturating_sub(label.len().min(500) as u32));
    }
    if let Some(pos) = label_lower.find(&query_lower) {
        let boundary = is_word_boundary(label, pos);
        let base = if boundary { 6_000_u32 } else { 4_500_u32 };
        return Some(base.saturating_sub((pos.min(200) * 4 + label.len().min(200)) as u32));
    }
    subsequence_score(label, &label_lower, &query_lower)
}

/// Filters and ranks completion items in place, preserving alphabetical stability on ties.
pub fn rank_completion_items(items: &mut Vec<CompletionEditItem>, prefix: &str) {
    let query = prefix.trim();
    if query.is_empty() {
        return;
    }
    let mut scored: Vec<(u32, CompletionEditItem)> = items
        .drain(..)
        .filter_map(|item| {
            let score = completion_fuzzy_score(&item.label, query)?;
            Some((score, item))
        })
        .collect();
    scored.sort_by(|(sa, a), (sb, b)| sb.cmp(sa).then_with(|| a.label.cmp(&b.label)));
    items.extend(scored.into_iter().map(|(_, item)| item));
}

/// One expanded snippet tabstop sorted in navigation order (`$1`, `$2`, ..., `$0` last).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnippetTabstop {
    /// Tabstop index (`0` denotes the final caret exit position).
    pub index: u32,
    /// Start UTF-8 byte offset in the expanded output string.
    pub start: usize,
    /// End UTF-8 byte offset in the expanded output string.
    pub end: usize,
}

/// Expands an LSP snippet into `(plain_text, final_caret_offset, ordered_tabstops)`.
///
/// Supports `$0`, `$1`, `${1}`, `${1:default}`, `${1|a,b,c|}` choices, nested placeholders, and
/// backslash escapes (`\$`, `\}`, `\\`). `final_caret_offset` is the UTF-8 byte offset of the
/// first `$0` exit stop, or `plain_text.len()` when no `$0` is present.
#[must_use]
pub fn expand_snippet(template: &str) -> (String, usize, Vec<SnippetTabstop>) {
    let mut out = String::with_capacity(template.len());
    let mut stops = Vec::new();
    expand_snippet_into(template, &mut out, &mut stops, false);
    stops.sort_by_key(|stop| (stop.index == 0, stop.index, stop.start));
    let caret_offset = stops
        .iter()
        .find(|stop| stop.index == 0)
        .map_or(out.len(), |stop| stop.start);
    (out, caret_offset, stops)
}

/// Expands LSP snippet placeholders into plain text plus ordered tabstops.
///
/// Design constraint: tabstop `$0` is always sorted after positive indices so Tab jumps through
/// required arguments first and finishes at the trailing exit stop.
#[must_use]
pub fn expand_snippet_stops(template: &str) -> (String, Vec<SnippetTabstop>) {
    let (plain, _caret, stops) = expand_snippet(template);
    (plain, stops)
}

fn expand_snippet_into(
    input: &str,
    out: &mut String,
    stops: &mut Vec<SnippetTabstop>,
    in_choice: bool,
) {
    let bytes = input.as_bytes();
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            let next = bytes[i + 1];
            let escapable = matches!(next, b'$' | b'}' | b'\\')
                || (in_choice && matches!(next, b',' | b'|'));
            if escapable {
                out.push(next as char);
                i += 2;
                continue;
            }
        }
        if bytes[i] == b'$' {
            if bytes.get(i + 1) == Some(&b'{')
                && let Some(consumed) = expand_braced_placeholder(&input[i + 2..], out, stops)
            {
                i += 2 + consumed;
                continue;
            }
            if bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
                let mut end_idx = i + 1;
                while end_idx < bytes.len() && bytes[end_idx].is_ascii_digit() {
                    end_idx += 1;
                }
                if let Ok(index) = input[i + 1..end_idx].parse::<u32>() {
                    let pos = out.len();
                    stops.push(SnippetTabstop {
                        index,
                        start: pos,
                        end: pos,
                    });
                    i = end_idx;
                    continue;
                }
            }
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
}

/// Parses the body after `${` up to its balanced closing `}`.
fn expand_braced_placeholder(
    rest: &str,
    out: &mut String,
    stops: &mut Vec<SnippetTabstop>,
) -> Option<usize> {
    let close = find_matching_brace(rest)?;
    let inner = &rest[..close];
    let digits_end = inner
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    if digits_end == 0 {
        return None;
    }
    let index = inner[..digits_end].parse::<u32>().ok()?;
    let tail = &inner[digits_end..];
    let start = out.len();
    if tail.is_empty() {
        // Simple `${1}` placeholder with empty default.
    } else if let Some(default_val) = tail.strip_prefix(':') {
        expand_snippet_into(default_val, out, stops, false);
    } else if let Some(choice_body) = tail.strip_prefix('|').and_then(|s| s.strip_suffix('|')) {
        let first_choice = first_snippet_choice(choice_body);
        expand_snippet_into(first_choice, out, stops, true);
    } else {
        return None;
    }
    stops.push(SnippetTabstop {
        index,
        start,
        end: out.len(),
    });
    Some(close + 1)
}

/// Finds the unescaped closing `}` matching an opening `${` with nested placeholder tracking.
fn find_matching_brace(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 1_usize;
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == b'$' && bytes.get(i + 1) == Some(&b'{') {
            depth += 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// Extracts the first option from a snippet choice body (`a,b,c`), honoring escaped commas.
fn first_snippet_choice(body: &str) -> &str {
    let bytes = body.as_bytes();
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == b',' {
            return &body[..i];
        }
        i += 1;
    }
    body
}

fn subsequence_score(label: &str, label_lower: &str, query_lower: &str) -> Option<u32> {
    let label_chars: Vec<char> = label_lower.chars().collect();
    let query_chars: Vec<char> = query_lower.chars().collect();
    let mut qi = 0_usize;
    let mut score = 2_000_i32;
    let mut prev_match: Option<usize> = None;
    for (li, &lc) in label_chars.iter().enumerate() {
        if qi >= query_chars.len() {
            break;
        }
        if lc == query_chars[qi] {
            if prev_match.is_some_and(|p| p + 1 == li) {
                score += 120;
            }
            if is_word_boundary_char_index(label, li) {
                score += 180;
            }
            prev_match = Some(li);
            qi += 1;
        } else if prev_match.is_some() {
            score -= 8;
        }
    }
    if qi == query_chars.len() {
        Some(score.max(100) as u32)
    } else {
        None
    }
}

fn is_word_boundary(text: &str, byte_pos: usize) -> bool {
    if byte_pos == 0 {
        return true;
    }
    let prev = text[..byte_pos].chars().next_back();
    let cur = text[byte_pos..].chars().next();
    matches!((prev, cur), (Some('_' | '-' | '.' | '/' | ':' | ' '), _))
        || matches!((prev, cur), (Some(p), Some(c)) if p.is_ascii_lowercase() && c.is_ascii_uppercase())
}

fn is_word_boundary_char_index(text: &str, char_idx: usize) -> bool {
    if char_idx == 0 {
        return true;
    }
    let byte_pos = text.char_indices().nth(char_idx).map_or(text.len(), |(b, _)| b);
    is_word_boundary(text, byte_pos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{TextEdit, Utf8Position, Utf8Range};

    fn item(label: &str) -> CompletionEditItem {
        let range = Utf8Range::new(Utf8Position::new(0, 0), Utf8Position::new(0, 0))
            .unwrap_or_else(|e| panic!("range failed: {e:?}"));
        CompletionEditItem::with_primary_edit(label, TextEdit::new(range, label))
    }

    #[test]
    fn fuzzy_ranking_prefers_exact_then_prefix_then_boundary_then_subsequence() {
        let mut items = vec![
            item("x_read_f_dir"),
            item("ReadFileDialog"),
            item("read_file"),
            item("read"),
            item("zz_other"),
        ];
        rank_completion_items(&mut items, "read");
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, vec!["read", "read_file", "ReadFileDialog", "x_read_f_dir"]);
    }

    #[test]
    fn snippet_expansion_orders_positive_stops_before_zero_exit_stop() {
        let (text, caret, stops) = expand_snippet("fn ${1:name}(${2:arg}: &str)$0 { \\$x }");
        assert_eq!(text, "fn name(arg: &str) { $x }");
        assert_eq!(stops.len(), 3);
        assert_eq!(stops[0].index, 1);
        assert_eq!(&text[stops[0].start..stops[0].end], "name");
        assert_eq!(stops[1].index, 2);
        assert_eq!(&text[stops[1].start..stops[1].end], "arg");
        assert_eq!(stops[2].index, 0);
        assert_eq!(stops[2].start, stops[2].end);
        assert_eq!(caret, stops[2].start);
    }
}
