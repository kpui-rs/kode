// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic fuzzy path scorer rewarding filename, boundary, `camelCase`, and run matches.

/// Scope in which a candidate alignment was matched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MatchScope {
    Filename,
    FullPath,
}

/// Fast allocation-free subsequence guard used before scoring candidate paths.
pub(super) fn has_subsequence(path: &str, query: &[char]) -> bool {
    let mut query_at = 0_usize;
    for ch in path.chars() {
        let Some(&target) = query.get(query_at) else {
            return true;
        };
        if chars_match(ch, target) {
            query_at += 1;
            if query_at == query.len() {
                return true;
            }
        }
    }
    query_at == query.len()
}

/// Computes the best deterministic score and UTF-8 byte match positions for `path`.
pub(super) fn score_path_value(
    path: &str,
    query: &[char],
    query_has_slash: bool,
    out_positions: &mut Vec<usize>,
) -> Option<i32> {
    let filename_start = path.rfind('/').map_or(0, |slash| slash + 1);
    let mut best_score: Option<i32> = None;
    let mut best_positions = Vec::new();
    let mut attempt = Vec::with_capacity(query.len());

    if !query_has_slash {
        let filename = &path[filename_start..];
        if let Some(score) = score_contiguous(
            path,
            filename,
            filename_start,
            query,
            MatchScope::Filename,
            &mut attempt,
        ) {
            best_score = Some(score);
            std::mem::swap(&mut best_positions, &mut attempt);
        }
        if let Some(score) = score_subsequence(
            path,
            filename,
            filename_start,
            query,
            MatchScope::Filename,
            &mut attempt,
        ) && best_score.is_none_or(|current| score > current)
        {
            best_score = Some(score);
            std::mem::swap(&mut best_positions, &mut attempt);
        }
    }

    if let Some(score) = score_contiguous(path, path, 0, query, MatchScope::FullPath, &mut attempt)
        && best_score.is_none_or(|current| score > current)
    {
        best_score = Some(score);
        std::mem::swap(&mut best_positions, &mut attempt);
    }

    if best_score.is_none()
        && let Some(score) =
            score_subsequence(path, path, 0, query, MatchScope::FullPath, &mut attempt)
    {
        best_score = Some(score);
        std::mem::swap(&mut best_positions, &mut attempt);
    }

    if best_score.is_some() {
        out_positions.clear();
        out_positions.extend_from_slice(&best_positions);
    }
    best_score
}

/// Scores the best case-insensitive contiguous substring match within `haystack`.
fn score_contiguous(
    full_path: &str,
    haystack: &str,
    base_offset: usize,
    query: &[char],
    scope: MatchScope,
    out_positions: &mut Vec<usize>,
) -> Option<i32> {
    let chars: Vec<(usize, char)> = haystack.char_indices().collect();
    if query.len() > chars.len() {
        return None;
    }
    let mut best: Option<i32> = None;
    let mut best_start = 0_usize;

    for start in 0..=(chars.len() - query.len()) {
        let matched = query
            .iter()
            .enumerate()
            .all(|(idx, q)| chars_match(chars[start + idx].1, *q));
        if !matched {
            continue;
        }
        let abs_positions: Vec<usize> = chars[start..start + query.len()]
            .iter()
            .map(|(rel, _)| base_offset + rel)
            .collect();
        let score = compute_score(
            full_path,
            base_offset,
            haystack.len(),
            &abs_positions,
            query.len(),
            scope,
            true,
        );
        if best.is_none_or(|current| score > current) {
            best = Some(score);
            best_start = start;
        }
    }

    if best.is_some() {
        out_positions.clear();
        for (rel, _) in &chars[best_start..best_start + query.len()] {
            out_positions.push(base_offset + rel);
        }
    }
    best
}

/// Scores a boundary-preferring subsequence match within `haystack`.
fn score_subsequence(
    full_path: &str,
    haystack: &str,
    base_offset: usize,
    query: &[char],
    scope: MatchScope,
    out_positions: &mut Vec<usize>,
) -> Option<i32> {
    out_positions.clear();
    let mut query_at = 0_usize;
    let mut contiguous = true;
    let mut last_rel_end: Option<usize> = None;

    for (rel_offset, ch) in haystack.char_indices() {
        let Some(&target) = query.get(query_at) else {
            break;
        };
        if chars_match(ch, target) {
            let abs_offset = base_offset + rel_offset;
            if let Some(prev_end) = last_rel_end
                && rel_offset != prev_end
            {
                contiguous = false;
            }
            out_positions.push(abs_offset);
            last_rel_end = Some(rel_offset + ch.len_utf8());
            query_at += 1;
        }
    }

    if query_at != query.len() {
        return None;
    }

    Some(compute_score(
        full_path,
        base_offset,
        haystack.len(),
        out_positions,
        query.len(),
        scope,
        contiguous,
    ))
}

/// Combines filename, boundary, `camelCase`, consecutive, and gap adjustments into a final score.
fn compute_score(
    full_path: &str,
    base_offset: usize,
    haystack_len: usize,
    positions: &[usize],
    query_len: usize,
    scope: MatchScope,
    contiguous: bool,
) -> i32 {
    let filename_start = full_path.rfind('/').map_or(0, |slash| slash + 1);
    let mut score = 0_i32;
    let mut streak = 0_i32;
    let mut prev_end: Option<usize> = None;

    for &pos in positions {
        let Some(ch) = full_path[pos..].chars().next() else {
            continue;
        };
        score += 80;
        if pos >= filename_start {
            score += 36;
        }
        if is_word_boundary(full_path, pos, ch, filename_start) {
            score += 48;
        }
        if let Some(end) = prev_end {
            if pos == end {
                streak += 1;
                score += 24 + (streak.min(6) * 8);
            } else {
                streak = 0;
                let gap = pos.saturating_sub(end).min(24);
                score -= i32::try_from(gap).unwrap_or(24) * 5;
            }
        }
        prev_end = Some(pos + ch.len_utf8());
    }

    if scope == MatchScope::Filename {
        score += 180;
        if let Some(&first) = positions.first()
            && first == filename_start
        {
            score += 90;
        }
        let stem_end = full_path[filename_start..]
            .rfind('.')
            .map_or(full_path.len(), |dot| filename_start + dot);
        if contiguous
            && positions.first().copied() == Some(filename_start)
            && positions.len() == full_path[filename_start..stem_end].chars().count()
        {
            score += 320;
        }
    }

    if contiguous {
        score += 160;
    }
    if query_len == full_path.chars().count() && positions.first().copied() == Some(0) {
        score += 500;
    }
    if let Some(&first) = positions.first() {
        let rel_first = first.saturating_sub(base_offset).min(120);
        score -= i32::try_from(rel_first).unwrap_or(120) * 2;
    }
    let extra_len = haystack_len.saturating_sub(query_len).min(200);
    score -= i32::try_from(extra_len).unwrap_or(200);
    let path_len = full_path.len().min(200);
    score -= i32::try_from(path_len).unwrap_or(200) / 4;
    score
}

/// Checks whether `pos` starts the path, filename, separator word, or a `camelCase` segment.
fn is_word_boundary(full_path: &str, pos: usize, ch: char, filename_start: usize) -> bool {
    if pos == 0 || pos == filename_start {
        return true;
    }
    let Some(prev) = full_path[..pos].chars().next_back() else {
        return true;
    };
    if matches!(prev, '/' | '\\' | '_' | '-' | '.' | ' ') {
        return true;
    }
    prev.is_ascii_lowercase() && ch.is_ascii_uppercase()
}

/// Matches characters case-insensitively with an ASCII fast path.
fn chars_match(candidate: char, query: char) -> bool {
    if candidate.is_ascii() && query.is_ascii() {
        return candidate.eq_ignore_ascii_case(&query);
    }
    candidate.to_lowercase().eq(query.to_lowercase())
}
