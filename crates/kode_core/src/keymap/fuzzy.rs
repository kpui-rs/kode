// @author kongweiguang
#![deny(unsafe_code)]

//! Fuzzy path/command/symbol scorer for the unified `560px` Floating Picker.
//!
//! Scoring contract:
//! `score = fuzzy_match(text, query) + open_tab(+40) + recency(0..+30) + basename_exact(+60) + word_boundary(+15) - depth * 2`.

/// Bonus added to candidates that are currently open in an editor tab.
pub const BONUS_OPEN_TAB: i32 = 40;
/// Maximum recency bonus added to recently accessed entries (`0..=30`).
pub const BONUS_RECENCY_MAX: i32 = 30;
/// Bonus added when the candidate basename matches the query exactly (case-insensitive).
pub const BONUS_BASENAME_EXACT: i32 = 60;
/// Bonus added when the match starts at a word/path/CamelCase boundary.
pub const BONUS_WORD_BOUNDARY: i32 = 15;
/// Penalty subtracted per directory nesting level (`depth * 2`).
pub const PENALTY_PER_DEPTH: i32 = 2;

/// Input metadata for scoring one picker candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuzzyScoreInput<'a> {
    pub path_or_label: &'a str,
    pub is_open_tab: bool,
    pub recency_bonus: i32,
}

/// Candidate item paired with its original index for stable sorting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuzzyCandidate<'a> {
    pub index: usize,
    pub score: i32,
    pub path_or_label: &'a str,
}

/// Computes the deterministic fuzzy score for one candidate, returning `None` when unmatched.
#[must_use]
pub fn fuzzy_match_score(input: FuzzyScoreInput<'_>, query: &str) -> Option<i32> {
    let q = query.trim().to_ascii_lowercase();
    let text = input.path_or_label;
    let basename = text.rsplit(['/', '\\']).next().unwrap_or(text);
    let depth = text.bytes().filter(|&b| b == b'/' || b == b'\\').count() as i32;
    let recency = input.recency_bonus.clamp(0, BONUS_RECENCY_MAX);
    let open_bonus = if input.is_open_tab { BONUS_OPEN_TAB } else { 0 };
    if q.is_empty() {
        return Some(open_bonus + recency - depth.saturating_mul(PENALTY_PER_DEPTH));
    }
    let base_match = base_fuzzy_score(text, basename, &q)?;
    let basename_exact = if basename.eq_ignore_ascii_case(&q) {
        BONUS_BASENAME_EXACT
    } else {
        0
    };
    Some(
        base_match
            + open_bonus
            + recency
            + basename_exact
            - depth.saturating_mul(PENALTY_PER_DEPTH),
    )
}

/// Filters and ranks `items` descending by score with deterministic index tie-breaking.
#[must_use]
pub fn rank_fuzzy_candidates<'a>(
    items: &[FuzzyScoreInput<'a>],
    query: &str,
) -> Vec<FuzzyCandidate<'a>> {
    let mut out = Vec::new();
    for (index, &item) in items.iter().enumerate() {
        if let Some(score) = fuzzy_match_score(item, query) {
            out.push(FuzzyCandidate {
                index,
                score,
                path_or_label: item.path_or_label,
            });
        }
    }
    out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.index.cmp(&b.index)));
    out
}

fn base_fuzzy_score(text: &str, basename: &str, query_lower: &str) -> Option<i32> {
    let lower_text = text.to_ascii_lowercase();
    let lower_base = basename.to_ascii_lowercase();
    if let Some(pos) = lower_base.find(query_lower) {
        let boundary = is_boundary(basename, pos);
        let bonus = if boundary { BONUS_WORD_BOUNDARY } else { 0 };
        return Some(120 + bonus - (pos as i32).min(40));
    }
    if let Some(pos) = lower_text.find(query_lower) {
        let boundary = is_boundary(text, pos);
        let bonus = if boundary { BONUS_WORD_BOUNDARY } else { 0 };
        return Some(80 + bonus - (pos as i32).min(40));
    }
    // Non-contiguous ordered subsequence match (prefers tight boundary hits).
    let mut text_chars = text.char_indices();
    let mut score = 20_i32;
    let mut prev_pos: Option<usize> = None;
    let mut matched_boundary = false;
    for q_ch in query_lower.chars() {
        let (pos, _) = text_chars.find(|(_, ch)| ch.to_ascii_lowercase() == q_ch)?;
        if is_boundary(text, pos) {
            matched_boundary = true;
            score += 4;
        }
        if let Some(prev) = prev_pos {
            let gap = pos.saturating_sub(prev).saturating_sub(1) as i32;
            score -= gap.min(8);
        }
        prev_pos = Some(pos);
    }
    if matched_boundary {
        score += BONUS_WORD_BOUNDARY;
    }
    Some(score)
}

fn is_boundary(text: &str, byte_pos: usize) -> bool {
    if byte_pos == 0 {
        return true;
    }
    let prev = text[..byte_pos].chars().next_back();
    let curr = text[byte_pos..].chars().next();
    matches!(prev, Some('/' | '\\' | '_' | '-' | '.' | ' '))
        || (prev.is_some_and(char::is_lowercase) && curr.is_some_and(char::is_uppercase))
}
