// @author kongweiguang
#![deny(unsafe_code)]

//! Independent workspace file index and deterministic fuzzy matcher for Quick Open.
//!
//! Unlike `WorkspaceTree`, this index is populated directly from the workspace root (or an
//! explicit path list) without tying discovery to Explorer directory expansion.

use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap};
use std::path::Path;

use ignore::{DirEntry, WalkBuilder};

use crate::workspace::GitignoreMatcher;

#[path = "file_index/fuzzy.rs"]
mod fuzzy;

/// Hard upper bound on indexed workspace files to keep memory and query latency predictable.
pub const MAX_INDEX_FILES: usize = 50_000;

/// One ranked Quick Open result produced by [`WorkspaceFileIndex::search_fuzzy`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileIndexMatch {
    /// Normalized workspace-relative path using `/` separators.
    pub path: String,
    /// Deterministic fuzzy score; higher scores rank first.
    pub score: i32,
    /// Sorted UTF-8 byte offsets of each matched character inside `path`.
    ///
    /// Every offset lies on a valid UTF-8 character boundary matching `str::char_indices`.
    /// Empty for empty queries.
    pub match_positions: Vec<usize>,
}

/// Searchable, generation-tagged snapshot of workspace-relative file paths.
#[derive(Clone, Debug, Default)]
pub struct WorkspaceFileIndex {
    paths: Vec<String>,
    truncated: bool,
    workspace_gen: u64,
}

#[derive(Clone, Copy, Debug, Eq)]
struct RankedCandidate {
    score: i32,
    index: usize,
}

impl PartialEq for RankedCandidate {
    fn eq(&self, other: &Self) -> bool {
        self.score == other.score && self.index == other.index
    }
}

impl Ord for RankedCandidate {
    /// Orders the worst kept entry at the top of a max-heap so eviction is O(log limit).
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .score
            .cmp(&self.score)
            .then_with(|| self.index.cmp(&other.index))
    }
}

impl PartialOrd for RankedCandidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl WorkspaceFileIndex {
    /// Walks `root` independently of Explorer expansion, respecting `.gitignore` rules.
    ///
    /// Skips `.git`, product-default directories from [`GitignoreMatcher`], and symlinks.
    /// Stops collecting after [`MAX_INDEX_FILES`] entries and records truncation.
    #[must_use]
    pub fn from_root(root: &Path, workspace_gen: u64) -> Self {
        let defaults: BTreeSet<String> = GitignoreMatcher::new()
            .default_directories()
            .map(str::to_owned)
            .collect();
        let mut builder = WalkBuilder::new(root);
        builder
            .hidden(false)
            .git_ignore(true)
            .git_exclude(false)
            .git_global(false)
            .ignore(false)
            .parents(true)
            .require_git(false)
            .follow_links(false)
            .filter_entry(move |entry| should_descend(entry, &defaults));

        let mut paths = Vec::new();
        let mut truncated = false;
        for result in builder.build() {
            let Ok(entry) = result else {
                continue;
            };
            let Some(kind) = entry.file_type() else {
                continue;
            };
            if !kind.is_file() || kind.is_symlink() {
                continue;
            }
            let Some(rel) = relative_normalized(root, entry.path()) else {
                continue;
            };
            if is_git_metadata(&rel) {
                continue;
            }
            if paths.len() >= MAX_INDEX_FILES {
                truncated = true;
                break;
            }
            paths.push(rel);
        }
        paths.sort();
        paths.dedup();
        Self {
            paths,
            truncated,
            workspace_gen,
        }
    }

    /// Builds an index from caller-supplied paths, normalizing, sorting, deduplicating,
    /// and enforcing [`MAX_INDEX_FILES`].
    #[must_use]
    pub fn from_paths(paths: impl IntoIterator<Item = String>, workspace_gen: u64) -> Self {
        let mut normalized: Vec<String> = paths
            .into_iter()
            .map(|path| normalize_path(&path))
            .filter(|path| !path.is_empty())
            .collect();
        normalized.sort();
        normalized.dedup();
        let truncated = normalized.len() > MAX_INDEX_FILES;
        if truncated {
            normalized.truncate(MAX_INDEX_FILES);
        }
        Self {
            paths: normalized,
            truncated,
            workspace_gen,
        }
    }

    /// Returns the number of indexed file paths.
    #[must_use]
    pub fn file_count(&self) -> usize {
        self.paths.len()
    }

    /// Returns `true` when the index contains no files.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// Returns `true` when discovery hit [`MAX_INDEX_FILES`] and omitted additional files.
    #[must_use]
    pub const fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Returns the workspace generation tag associated with this snapshot.
    #[must_use]
    pub const fn workspace_gen(&self) -> u64 {
        self.workspace_gen
    }

    /// Ranks indexed paths against `query` without performing any disk I/O.
    ///
    /// An empty query returns the first `limit` paths alphabetically with empty
    /// `match_positions` and score `0`. Ties break alphabetically by path.
    #[must_use]
    pub fn search_fuzzy(&self, query: &str, limit: usize) -> Vec<FileIndexMatch> {
        if limit == 0 {
            return Vec::new();
        }
        let query = normalize_path(query.trim());
        if query.is_empty() {
            return self
                .paths
                .iter()
                .take(limit)
                .map(|path| FileIndexMatch {
                    path: path.clone(),
                    score: 0,
                    match_positions: Vec::new(),
                })
                .collect();
        }

        let query_chars: Vec<char> = query.chars().collect();
        let query_has_slash = query.contains('/');
        let heap_cap = limit.min(self.paths.len());
        let mut best: BinaryHeap<RankedCandidate> = BinaryHeap::with_capacity(heap_cap);
        let mut scratch = Vec::with_capacity(query_chars.len());

        for (index, path) in self.paths.iter().enumerate() {
            if !fuzzy::has_subsequence(path, &query_chars) {
                continue;
            }
            let Some(score) =
                fuzzy::score_path_value(path, &query_chars, query_has_slash, &mut scratch)
            else {
                continue;
            };
            let candidate = RankedCandidate { score, index };
            if best.len() < limit {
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
            .map(|candidate| {
                let path = &self.paths[candidate.index];
                let mut positions = Vec::with_capacity(query_chars.len());
                let score =
                    fuzzy::score_path_value(path, &query_chars, query_has_slash, &mut positions)
                        .unwrap_or(candidate.score);
                FileIndexMatch {
                    path: path.clone(),
                    score,
                    match_positions: positions,
                }
            })
            .collect()
    }
}

/// Prunes `.git` and configured default directories during traversal, keeping the root itself.
fn should_descend(entry: &DirEntry, default_dirs: &BTreeSet<String>) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    let Some(name) = entry.file_name().to_str() else {
        return true;
    };
    if name == ".git" {
        return false;
    }
    let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
    !(is_dir && default_dirs.contains(name))
}

/// Converts an absolute walker path into a normalized UTF-8 workspace-relative path.
fn relative_normalized(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?.to_str()?;
    Some(normalize_path(relative))
}

/// Excludes `.git` metadata segments independent of ignore rules.
fn is_git_metadata(path: &str) -> bool {
    path == ".git" || path.starts_with(".git/") || path.contains("/.git/")
}

/// Normalizes separators to `/` and strips any leading `./`.
fn normalize_path(path: &str) -> String {
    let replaced = path.replace('\\', "/");
    replaced.strip_prefix("./").unwrap_or(&replaced).to_owned()
}

#[cfg(test)]
#[path = "file_index/tests.rs"]
mod tests;
