// @author kongweiguang

//! Compact path arena and allocation-light fuzzy file ranking.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::fmt;

const MAX_QUICK_OPEN_RESULTS: usize = 50;

/// Compact path storage capacity could not be represented by the offset format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuickOpenError;

impl fmt::Display for QuickOpenError {
    /// Formats an oversized path arena failure.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("quick-open path arena exceeds its 32-bit offset limit")
    }
}

impl std::error::Error for QuickOpenError {}

/// One ranked path returned by the quick-open fuzzy scorer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickOpenMatch {
    /// Normalized workspace-relative path.
    pub path: String,
    /// Relative fuzzy score; higher scores rank first.
    pub score: i32,
}

#[derive(Clone, Copy, Debug)]
struct PathRange {
    start: u32,
    end: u32,
}

#[derive(Clone, Copy, Debug, Eq)]
struct Candidate {
    score: i32,
    index: usize,
}

impl PartialEq for Candidate {
    /// Compares score and stable path index.
    fn eq(&self, other: &Self) -> bool {
        self.score == other.score && self.index == other.index
    }
}

impl Ord for Candidate {
    /// Places the lowest score and lexically last equal-score path at the heap root.
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .score
            .cmp(&self.score)
            .then_with(|| self.index.cmp(&other.index))
    }
}

impl PartialOrd for Candidate {
    /// Uses the deterministic total candidate ordering.
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Contiguous UTF-8 path bytes and compact per-path offsets for Ctrl+P queries.
#[derive(Clone, Debug, Default)]
pub struct QuickOpenIndex {
    arena: Vec<u8>,
    paths: Vec<PathRange>,
}

impl QuickOpenIndex {
    /// Builds a deterministic compact arena from normalized relative paths.
    pub fn new(paths: impl IntoIterator<Item = String>) -> Result<Self, QuickOpenError> {
        let mut normalized: Vec<_> = paths
            .into_iter()
            .map(|path| normalize_path(&path))
            .collect();
        normalized.sort();
        normalized.dedup();
        let total_bytes = normalized
            .iter()
            .try_fold(0_usize, |total, path| total.checked_add(path.len() + 1))
            .ok_or(QuickOpenError)?;
        if total_bytes > u32::MAX as usize {
            return Err(QuickOpenError);
        }
        let mut result = Self {
            arena: Vec::with_capacity(total_bytes),
            paths: Vec::with_capacity(normalized.len()),
        };
        for path in normalized {
            let start = u32::try_from(result.arena.len()).map_err(|_| QuickOpenError)?;
            result.arena.extend_from_slice(path.as_bytes());
            let end = u32::try_from(result.arena.len()).map_err(|_| QuickOpenError)?;
            result.arena.push(0);
            result.paths.push(PathRange { start, end });
        }
        Ok(result)
    }

    /// Returns the number of indexed paths.
    #[must_use]
    pub fn len(&self) -> usize {
        self.paths.len()
    }

    /// Returns whether the path index is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// Scores all indexed paths and returns at most 50 deterministic matches.
    #[must_use]
    pub fn search(&self, query: &str) -> Vec<QuickOpenMatch> {
        let query = normalize_path(query);
        if query.is_empty() {
            return self
                .paths
                .iter()
                .take(MAX_QUICK_OPEN_RESULTS)
                .map(|range| QuickOpenMatch {
                    path: self.path(*range).to_owned(),
                    score: 0,
                })
                .collect();
        }
        let mut best = BinaryHeap::with_capacity(MAX_QUICK_OPEN_RESULTS + 1);
        for (index, range) in self.paths.iter().copied().enumerate() {
            let path = self.path_bytes(range);
            let Some(score) = fuzzy_score(path, query.as_bytes()) else {
                continue;
            };
            let candidate = Candidate { score, index };
            if best.len() < MAX_QUICK_OPEN_RESULTS {
                best.push(candidate);
            } else if best.peek().is_some_and(|worst| candidate < *worst) {
                let _ = best.pop();
                best.push(candidate);
            }
        }
        let mut ranked = best.into_vec();
        ranked.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.index.cmp(&right.index))
        });
        ranked
            .into_iter()
            .map(|candidate| QuickOpenMatch {
                path: self.path(self.paths[candidate.index]).to_owned(),
                score: candidate.score,
            })
            .collect()
    }

    /// Views one stored path without allocating.
    fn path(&self, range: PathRange) -> &str {
        let bytes = self.path_bytes(range);
        std::str::from_utf8(bytes).unwrap_or("")
    }

    /// Returns the exact arena slice represented by one path record.
    fn path_bytes(&self, range: PathRange) -> &[u8] {
        let start = usize::try_from(range.start).unwrap_or(self.arena.len());
        let end = usize::try_from(range.end).unwrap_or(self.arena.len());
        self.arena.get(start..end).unwrap_or(&[])
    }
}

/// Normalizes separators without allocating additional path metadata.
fn normalize_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    path.strip_prefix("./").unwrap_or(&path).to_owned()
}

/// Returns a subsequence score with strong exact and contiguous-match bonuses.
fn fuzzy_score(path: &[u8], query: &[u8]) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let mut score = 0_i32;
    let mut query_at = 0_usize;
    let mut previous = None;
    let mut first = 0_usize;
    let mut contiguous = true;
    for (path_at, byte) in path.iter().copied().enumerate() {
        let Some(query_byte) = query.get(query_at).copied() else {
            break;
        };
        if !byte.eq_ignore_ascii_case(&query_byte) {
            continue;
        }
        if query_at == 0 {
            first = path_at;
        } else if previous.is_some_and(|position| position + 1 == path_at) {
            score += 28;
        } else {
            contiguous = false;
            let gap = previous.map_or(path_at, |position| path_at - position - 1);
            score -= i32::try_from(gap.min(24)).unwrap_or(24) * 5;
        }
        if path_at == 0 || path.get(path_at.wrapping_sub(1)).is_some_and(is_boundary) {
            score += 42;
        }
        score += 80;
        previous = Some(path_at);
        query_at += 1;
    }
    if query_at != query.len() {
        return None;
    }
    score -= i32::try_from(first.min(120)).unwrap_or(120) * 2;
    score -= i32::try_from(path.len().saturating_sub(query.len()).min(300)).unwrap_or(300);
    if contiguous {
        score += 220;
    }
    if contiguous
        || path
            .windows(query.len())
            .any(|window| window.eq_ignore_ascii_case(query))
    {
        score += 420;
    }
    if path == query {
        score += 900;
    }
    Some(score)
}

/// Identifies path separators and common filename word boundaries.
fn is_boundary(byte: &u8) -> bool {
    matches!(*byte, b'/' | b'\\' | b'_' | b'-' | b'.' | b' ')
}

#[cfg(test)]
mod tests {
    use super::QuickOpenIndex;
    use std::time::Instant;

    /// Ensures compact exact and contiguous matches rank ahead of scattered fuzzy matches.
    #[test]
    fn exact_short_matches_beat_scattered_subsequences() {
        let index = QuickOpenIndex::new([
            "a/b/c_notes.txt".to_owned(),
            "abc.txt".to_owned(),
            "src/abc/file.rs".to_owned(),
        ])
        .unwrap_or_else(|error| panic!("index construction failed: {error}"));
        let matches = index.search("abc");
        assert_eq!(
            matches.first().map(|item| item.path.as_str()),
            Some("abc.txt")
        );
        assert!(matches[0].score > matches[1].score);
        assert_eq!(matches.len(), 3);
    }

    /// Measures Top-50 fuzzy ranking across 100,000 paths and locks a five-millisecond release bound.
    #[test]
    #[allow(
        clippy::print_stderr,
        reason = "release benchmark timing is part of the WP-24b acceptance evidence"
    )]
    fn hundred_thousand_path_query_returns_ranked_top_fifty() {
        let paths = (0..100_000)
            .map(|index| format!("crates/pkg_{index:06}/src/file_{index:06}.rs"))
            .collect::<Vec<_>>();
        let index = QuickOpenIndex::new(paths)
            .unwrap_or_else(|error| panic!("index construction failed: {error}"));
        let start = Instant::now();
        let matches = index.search("file_0");
        let elapsed = start.elapsed();
        assert_eq!(matches.len(), 50);
        assert_eq!(matches[0].path, "crates/pkg_000000/src/file_000000.rs");
        if cfg!(not(debug_assertions)) {
            assert!(
                elapsed.as_secs_f64() < 0.005,
                "quick-open query took {elapsed:?}"
            );
        } else {
            assert!(
                elapsed.as_secs_f64() < 0.100,
                "debug quick-open query took {elapsed:?}"
            );
        }
        eprintln!("quick-open-100k elapsed_ns={}", elapsed.as_nanos());
    }
}
