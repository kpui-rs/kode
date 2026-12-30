// @author kongweiguang
#![deny(unsafe_code)]

//! Independent workspace file index and deterministic fuzzy matcher for Quick Open.
//!
//! Unlike `WorkspaceTree`, this index is populated directly from the workspace root (or an
//! explicit path list) without tying discovery to Explorer directory expansion.

use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};

use ignore::{DirEntry, WalkBuilder, WalkState};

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
    /// Skips `.git`, product-default directories from [`GitignoreMatcher`], build outputs
    /// (`dist`, `build`), sibling worktrees (`.wt-*`), and symlinks before descending.
    /// Stops collecting after [`MAX_INDEX_FILES`] entries and records truncation.
    #[must_use]
    pub fn from_root(root: &Path, workspace_gen: u64) -> Self {
        let cancel = AtomicBool::new(false);
        let active_gen = AtomicU64::new(workspace_gen);
        Self::from_root_cancellable(root, workspace_gen, &cancel, &active_gen)
    }

    /// Walks `root` in parallel with pre-descent directory pruning and cooperative cancellation.
    ///
    /// Returns an empty snapshot tagged with `workspace_gen` when cancelled or superseded by
    /// `active_gen` so stale scans never commit across workspace switches.
    #[must_use]
    pub fn from_root_cancellable(
        root: &Path,
        workspace_gen: u64,
        cancel_flag: &AtomicBool,
        active_gen: &AtomicU64,
    ) -> Self {
        if is_aborted(cancel_flag, active_gen, workspace_gen) {
            return Self::from_paths(Vec::new(), workspace_gen);
        }
        let defaults: Arc<BTreeSet<String>> = Arc::new(
            GitignoreMatcher::new()
                .default_directories()
                .map(str::to_owned)
                .collect(),
        );
        let filter_defaults = Arc::clone(&defaults);
        let mut builder = WalkBuilder::new(root);
        builder
            .threads(crate::search::configured_worker_threads())
            .hidden(false)
            .git_ignore(true)
            .git_exclude(false)
            .git_global(false)
            .ignore(false)
            .parents(true)
            .require_git(false)
            .follow_links(false)
            .filter_entry(move |entry| should_descend(entry, &filter_defaults));

        let collected = Mutex::new((Vec::new(), false));
        let file_count = AtomicUsize::new(0);
        builder.build_parallel().run(|| {
            let mut batch = LocalBatch {
                target: &collected,
                items: Vec::with_capacity(64),
            };
            let file_count = &file_count;
            Box::new(move |result| {
                if is_aborted(cancel_flag, active_gen, workspace_gen) {
                    return WalkState::Quit;
                }
                let Ok(entry) = result else {
                    return WalkState::Continue;
                };
                let Some(kind) = entry.file_type() else {
                    return WalkState::Continue;
                };
                if !kind.is_file() || kind.is_symlink() {
                    return WalkState::Continue;
                }
                let Some(rel) = relative_normalized(root, entry.path()) else {
                    return WalkState::Continue;
                };
                if is_git_metadata(&rel) {
                    return WalkState::Continue;
                }
                if file_count.fetch_add(1, AtomicOrdering::Relaxed) >= MAX_INDEX_FILES {
                    if let Ok(mut guard) = batch.target.lock() {
                        guard.1 = true;
                    }
                    return WalkState::Quit;
                }
                batch.items.push(rel);
                if batch.items.len() >= 128 {
                    batch.flush();
                }
                WalkState::Continue
            })
        });

        if is_aborted(cancel_flag, active_gen, workspace_gen) {
            return Self::from_paths(Vec::new(), workspace_gen);
        }
        let (mut paths, mut truncated) = collected
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        paths.sort();
        paths.dedup();
        if paths.len() > MAX_INDEX_FILES {
            paths.truncate(MAX_INDEX_FILES);
            truncated = true;
        }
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

/// Returns `true` for VCS, build-output, dependency, and sibling worktree directories
/// that workspace file indexing and search must skip before calling `read_dir`.
#[must_use]
pub fn is_pruned_walk_dir(name: &str) -> bool {
    matches!(name, ".git" | "target" | "node_modules" | "dist" | "build")
        || name.starts_with(".wt-")
}

/// Flushes buffered per-worker file paths into the shared collector on threshold or drop.
struct LocalBatch<'a> {
    target: &'a Mutex<(Vec<String>, bool)>,
    items: Vec<String>,
}

impl LocalBatch<'_> {
    fn flush(&mut self) {
        if !self.items.is_empty()
            && let Ok(mut guard) = self.target.lock()
        {
            guard.0.append(&mut self.items);
        }
    }
}

impl Drop for LocalBatch<'_> {
    fn drop(&mut self) {
        self.flush();
    }
}

/// Checks whether a background index scan has been cancelled or superseded.
fn is_aborted(cancel_flag: &AtomicBool, active_gen: &AtomicU64, workspace_gen: u64) -> bool {
    cancel_flag.load(AtomicOrdering::Acquire)
        || active_gen.load(AtomicOrdering::Acquire) != workspace_gen
}

/// Prunes `.git`, build/worktree directories, and configured defaults before descending.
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
    !(is_dir && (is_pruned_walk_dir(name) || default_dirs.contains(name)))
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
