// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic Unicode-safe fuzzy text matcher shared by commands and outline symbols.

/// Performs deterministic Unicode-safe fuzzy matching and returns UTF-8 byte offsets.
///
/// Prefers contiguous matches, then word-boundary subsequence matches. Every returned byte
/// offset lies strictly on a valid UTF-8 character boundary of `haystack`.
#[must_use]
pub(crate) fn fuzzy_match_text(haystack: &str, query: &str) -> Option<(i32, Vec<usize>)> {
    let query_chars: Vec<char> = query.chars().filter(|ch| !ch.is_whitespace()).collect();
    if query_chars.is_empty() {
        return Some((0, Vec::new()));
    }
    let hay_chars: Vec<(usize, char)> = haystack.char_indices().collect();
    if query_chars.len() > hay_chars.len() {
        return None;
    }

    if let Some(result) = score_contiguous(&hay_chars, &query_chars) {
        return Some(result);
    }
    score_subsequence(&hay_chars, &query_chars)
}

/// Scores the best case-insensitive contiguous substring match inside `hay_chars`.
fn score_contiguous(
    hay_chars: &[(usize, char)],
    query_chars: &[char],
) -> Option<(i32, Vec<usize>)> {
    let mut best: Option<(i32, usize)> = None;
    let max_start = hay_chars.len().checked_sub(query_chars.len())?;
    for start in 0..=max_start {
        let matched = query_chars
            .iter()
            .enumerate()
            .all(|(idx, q)| chars_match(hay_chars[start + idx].1, *q));
        if !matched {
            continue;
        }
        let mut score = 260_i32 + i32::try_from(query_chars.len()).unwrap_or(64) * 32;
        if start == 0 {
            score += 120;
        } else if is_boundary(hay_chars[start - 1].1, hay_chars[start].1) {
            score += 64;
        }
        score -= i32::try_from(start.min(120)).unwrap_or(120) * 2;
        score -= i32::try_from(hay_chars.len().saturating_sub(query_chars.len()).min(120))
            .unwrap_or(120);
        if best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, start));
        }
    }
    let (score, start) = best?;
    let positions = hay_chars[start..start + query_chars.len()]
        .iter()
        .map(|(byte_offset, _)| *byte_offset)
        .collect();
    Some((score, positions))
}

/// Scores an ordered subsequence match favoring boundaries and consecutive runs.
fn score_subsequence(
    hay_chars: &[(usize, char)],
    query_chars: &[char],
) -> Option<(i32, Vec<usize>)> {
    let mut positions = Vec::with_capacity(query_chars.len());
    let mut query_at = 0_usize;
    let mut prev_idx: Option<usize> = None;
    let mut streak = 0_i32;
    let mut score = 0_i32;

    for (idx, &(byte_offset, ch)) in hay_chars.iter().enumerate() {
        let Some(&target) = query_chars.get(query_at) else {
            break;
        };
        if !chars_match(ch, target) {
            continue;
        }
        score += 40;
        if idx == 0 {
            score += 56;
        } else if is_boundary(hay_chars[idx - 1].1, ch) {
            score += 36;
        }
        if let Some(prev) = prev_idx {
            if idx == prev + 1 {
                streak += 1;
                score += 20 + streak.min(6) * 6;
            } else {
                streak = 0;
                let gap = idx.saturating_sub(prev + 1).min(24);
                score -= i32::try_from(gap).unwrap_or(24) * 4;
            }
        }
        positions.push(byte_offset);
        prev_idx = Some(idx);
        query_at += 1;
    }

    if query_at != query_chars.len() {
        return None;
    }
    score -=
        i32::try_from(hay_chars.len().saturating_sub(query_chars.len()).min(120)).unwrap_or(120);
    Some((score, positions))
}

/// Detects separator, whitespace, or `camelCase` word boundaries.
fn is_boundary(prev: char, current: char) -> bool {
    matches!(prev, ' ' | '_' | '-' | '/' | ':' | '.' | '·')
        || (prev.is_ascii_lowercase() && current.is_ascii_uppercase())
}

/// Compares characters case-insensitively with an ASCII fast path.
fn chars_match(candidate: char, query: char) -> bool {
    if candidate.is_ascii() && query.is_ascii() {
        return candidate.eq_ignore_ascii_case(&query);
    }
    candidate.to_lowercase().eq(query.to_lowercase())
}
