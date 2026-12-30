// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic hit grouping and lightweight comma-separated glob filtering for search results.

use std::borrow::Cow;
use std::collections::HashMap;

use crate::search::{GlobFilter as CoreGlobFilter, SearchHit};

/// Borrowed group of search hits belonging to one normalized workspace-relative file path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchFileGroup<'a> {
    /// Normalized workspace-relative file path using `/` separators.
    pub path: Cow<'a, str>,
    /// Hits belonging to this file in their original appearance order.
    pub hits: Vec<&'a SearchHit>,
}

impl SearchFileGroup<'_> {
    /// Returns the number of hits in this file group.
    #[must_use]
    pub fn hit_count(&self) -> usize {
        self.hits.len()
    }

    /// Converts this borrowed group into an owned summary record.
    #[must_use]
    pub fn summary(&self) -> SearchGroupSummary {
        SearchGroupSummary {
            path: self.path.as_ref().to_owned(),
            hit_count: self.hits.len(),
            first_line: self.hits.first().map(|hit| hit.line),
        }
    }
}

/// Owned summary metadata for one grouped search file entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchGroupSummary {
    /// Normalized workspace-relative file path using `/` separators.
    pub path: String,
    /// Number of retained hits inside this file.
    pub hit_count: usize,
    /// One-based line number of the first hit in this file, if any.
    pub first_line: Option<u64>,
}

/// Lightweight comma-separated include/exclude glob filter (for example `*.rs, *.toml, !target/`).
///
/// Delegates to [`crate::search::GlobFilter`] so UI filtering and workspace traversal share
/// identical brace expansion, `!` negation, trailing `/` directory rules, and Windows casing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobFilter(CoreGlobFilter);

impl GlobFilter {
    /// Parses a comma-separated list of include and `!`-prefixed exclude glob patterns.
    #[must_use]
    pub fn parse(spec: &str) -> Self {
        Self(CoreGlobFilter::parse_spec(spec))
    }

    /// Returns `true` when no include or exclude patterns were configured.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns `true` when `path` passes all configured include and exclude patterns.
    ///
    /// When no include patterns are present, all paths are included unless matched by an exclude.
    #[must_use]
    pub fn matches(&self, path: &str) -> bool {
        self.0.matches(path)
    }
}

/// Groups flat search hits by normalized file path in deterministic first-seen order.
///
/// Hit ordering within each group matches the order in `hits`.
#[must_use]
pub fn group_search_hits(hits: &[SearchHit]) -> Vec<SearchFileGroup<'_>> {
    let mut groups: Vec<SearchFileGroup<'_>> = Vec::new();
    let mut index_by_path: HashMap<Cow<'_, str>, usize> = HashMap::new();

    for hit in hits {
        let normalized = normalize_path_cow(&hit.path);
        if let Some(&group_index) = index_by_path.get(normalized.as_ref()) {
            groups[group_index].hits.push(hit);
        } else {
            let next_index = groups.len();
            index_by_path.insert(normalized.clone(), next_index);
            groups.push(SearchFileGroup {
                path: normalized,
                hits: vec![hit],
            });
        }
    }
    groups
}

/// Builds owned per-file summary records in deterministic first-seen order.
#[must_use]
pub fn summarize_search_groups(hits: &[SearchHit]) -> Vec<SearchGroupSummary> {
    group_search_hits(hits)
        .iter()
        .map(SearchFileGroup::summary)
        .collect()
}

/// Returns references to hits whose file path matches `filter`, preserving input order.
#[must_use]
pub fn filter_hits_by_glob<'a>(hits: &'a [SearchHit], filter: &GlobFilter) -> Vec<&'a SearchHit> {
    if filter.is_empty() {
        return hits.iter().collect();
    }
    hits.iter()
        .filter(|hit| filter.matches(&hit.path))
        .collect()
}

/// Normalizes `\` separators and strips leading `./` without allocating when already clean.
fn normalize_path_cow(path: &str) -> Cow<'_, str> {
    let needs_slash = path.contains('\\');
    let has_dot_prefix = path.starts_with("./") || path.starts_with(".\\");
    if !needs_slash && !has_dot_prefix {
        return Cow::Borrowed(path);
    }
    let replaced = if needs_slash {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    };
    let mut slice = replaced.as_str();
    while let Some(rest) = slice.strip_prefix("./") {
        slice = rest;
    }
    Cow::Owned(slice.to_owned())
}

#[cfg(test)]
#[path = "search_groups/tests.rs"]
mod tests;
