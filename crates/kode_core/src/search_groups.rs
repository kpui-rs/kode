// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic hit grouping and lightweight comma-separated glob filtering for search results.

use std::borrow::Cow;
use std::collections::HashMap;

use crate::search::SearchHit;
use crate::workspace::glob_matches;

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

#[derive(Clone, Debug, PartialEq, Eq)]
struct GlobPattern {
    pattern: String,
    directory_only: bool,
    match_filename_only: bool,
}

impl GlobPattern {
    /// Matches this compiled pattern against a normalized workspace-relative file path.
    fn matches_path(&self, normalized_path: &str) -> bool {
        if self.directory_only {
            return self.matches_directory_prefix(normalized_path);
        }
        if self.match_filename_only {
            let filename = normalized_path
                .rsplit_once('/')
                .map_or(normalized_path, |(_, name)| name);
            glob_matches(self.pattern.as_bytes(), filename.as_bytes())
        } else {
            glob_matches(self.pattern.as_bytes(), normalized_path.as_bytes())
        }
    }

    /// Matches directory-scoped rules like `target/` or `src/gen/` against parent prefixes.
    fn matches_directory_prefix(&self, normalized_path: &str) -> bool {
        let Some((parent, _)) = normalized_path.rsplit_once('/') else {
            return false;
        };
        if self.match_filename_only {
            parent
                .split('/')
                .any(|segment| glob_matches(self.pattern.as_bytes(), segment.as_bytes()))
        } else {
            let mut prefix_end = 0_usize;
            for segment in parent.split('/') {
                if prefix_end > 0 {
                    prefix_end += 1;
                }
                prefix_end += segment.len();
                let prefix = &parent[..prefix_end];
                if glob_matches(self.pattern.as_bytes(), prefix.as_bytes()) {
                    return true;
                }
            }
            false
        }
    }
}

/// Lightweight comma-separated include/exclude glob filter (for example `*.rs, *.toml, !target/`).
///
/// Reuses the slash-aware DP matcher from `workspace::gitignore` without external crates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobFilter {
    includes: Vec<GlobPattern>,
    excludes: Vec<GlobPattern>,
}

impl GlobFilter {
    /// Parses a comma-separated list of include and `!`-prefixed exclude glob patterns.
    #[must_use]
    pub fn parse(spec: &str) -> Self {
        let mut includes = Vec::new();
        let mut excludes = Vec::new();
        for raw in spec.split(',') {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (is_exclude, body) = match trimmed.strip_prefix('!') {
                Some(rest) => (true, rest.trim()),
                None => (false, trimmed),
            };
            if body.is_empty() {
                continue;
            }
            let Some(compiled) = compile_pattern(body) else {
                continue;
            };
            if is_exclude {
                excludes.push(compiled);
            } else {
                includes.push(compiled);
            }
        }
        Self { includes, excludes }
    }

    /// Returns `true` when no include or exclude patterns were configured.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.includes.is_empty() && self.excludes.is_empty()
    }

    /// Returns `true` when `path` passes all configured include and exclude patterns.
    ///
    /// When no include patterns are present, all paths are included unless matched by an exclude.
    #[must_use]
    pub fn matches(&self, path: &str) -> bool {
        let normalized = normalize_path_cow(path);
        let included = self.includes.is_empty()
            || self
                .includes
                .iter()
                .any(|pattern| pattern.matches_path(normalized.as_ref()));
        if !included {
            return false;
        }
        !self
            .excludes
            .iter()
            .any(|pattern| pattern.matches_path(normalized.as_ref()))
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

/// Compiles one trimmed glob token into a slash-normalized pattern descriptor.
fn compile_pattern(raw: &str) -> Option<GlobPattern> {
    let mut normalized = raw.replace('\\', "/");
    if let Some(stripped) = normalized.strip_prefix("./") {
        normalized = stripped.to_owned();
    }
    let directory_only = normalized.ends_with('/');
    let trimmed = normalized.trim_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let anchored = normalized.starts_with('/');
    let match_filename_only = !anchored && !trimmed.contains('/');
    Some(GlobPattern {
        pattern: trimmed.to_owned(),
        directory_only,
        match_filename_only,
    })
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
