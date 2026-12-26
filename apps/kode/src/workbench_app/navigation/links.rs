// @author kongweiguang
#![cfg_attr(
    not(test),
    allow(dead_code, reason = "WP-F6 module consumed by Wave F/G navigation integration")
)]
#![deny(unsafe_code)]

//! Clickable `Ctrl+Click` link detector for `http(s)://` URLs and `path:line[:col]` references.

use std::ops::Range;

/// One clickable link discovered inside source text, comments, or terminal output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ClickableLink {
    Url(String),
    FileLocation { path: String, line: u64, col: u64 },
}

/// Maximum links collected from a single line to bound adversarial output cost.
const MAX_LINKS_PER_LINE: usize = 64;

/// Detects all non-overlapping URLs and `path:line[:col]` references inside `line`.
#[must_use]
pub(crate) fn detect_links_in_line(line: &str) -> Vec<(Range<usize>, ClickableLink)> {
    let mut results = Vec::new();
    let mut cursor = 0_usize;
    while cursor < line.len() && results.len() < MAX_LINKS_PER_LINE {
        let Some(next_char) = line[cursor..].chars().next() else {
            break;
        };
        if is_token_delimiter(next_char) {
            cursor += next_char.len_utf8();
            continue;
        }
        let start = cursor;
        let mut end = cursor;
        while end < line.len() {
            let Some(ch) = line[end..].chars().next() else {
                break;
            };
            if is_token_delimiter(ch) {
                break;
            }
            end += ch.len_utf8();
        }
        let raw = &line[start..end];
        if let Some((trimmed_len, link)) = parse_link_token(raw) {
            results.push((start..(start + trimmed_len), link));
        }
        cursor = end;
    }
    results
}

/// Returns the clickable link covering `byte_offset` inside `line`, if any.
#[must_use]
pub(crate) fn link_at_byte(line: &str, byte_offset: usize) -> Option<ClickableLink> {
    detect_links_in_line(line)
        .into_iter()
        .find_map(|(range, link)| range.contains(&byte_offset).then_some(link))
}

fn is_token_delimiter(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '"' | '\'' | '`' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}')
}

fn parse_link_token(token: &str) -> Option<(usize, ClickableLink)> {
    let trimmed = token.trim_end_matches(['.', ',', ';', ':', '!', '?']);
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("javascript:")
        || lower.starts_with("data:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("file:")
    {
        return None;
    }
    if lower.starts_with("https://") || lower.starts_with("http://") {
        let scheme_end = trimmed.find("://")? + 3;
        let host = &trimmed[scheme_end..];
        if host.is_empty() || host.starts_with('/') || host.starts_with(':') {
            return None;
        }
        return Some((trimmed.len(), ClickableLink::Url(trimmed.to_owned())));
    }
    parse_file_location(trimmed).map(|loc| (trimmed.len(), loc))
}

fn parse_file_location(token: &str) -> Option<ClickableLink> {
    // Support trailing `:line:col` and `:line`, including Windows drive letters (`C:\...`).
    let bytes = token.as_bytes();
    let drive_prefix_len = if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        2
    } else {
        0
    };
    let tail = &token[drive_prefix_len..];
    let mut parts = tail.rsplitn(3, ':');
    let last = parts.next()?;
    let second = parts.next()?;
    let third = parts.next();

    let (path_tail, line_str, col_str) = match third {
        Some(prefix) => (prefix, second, Some(last)),
        None => (second, last, None),
    };
    let line: u64 = line_str.parse().ok()?;
    if line == 0 || path_tail.is_empty() {
        return None;
    }
    let col: u64 = match col_str {
        Some(c) => {
            let parsed: u64 = c.parse().ok()?;
            if parsed == 0 {
                return None;
            }
            parsed
        }
        None => 1,
    };
    let full_path = format!("{}{path_tail}", &token[..drive_prefix_len]);
    let has_path_hint = full_path.contains('/') || full_path.contains('\\') || full_path.contains('.');
    if !has_path_hint {
        return None;
    }
    Some(ClickableLink::FileLocation {
        path: full_path,
        line,
        col,
    })
}
