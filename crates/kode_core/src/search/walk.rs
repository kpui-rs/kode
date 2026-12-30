// @author kongweiguang

//! Streaming workspace traversal with nested Git ignore support.

use std::path::Path;

use ignore::WalkBuilder;

use crate::workspace::{FsEntry, GitignoreMatcher};

use super::SearchSource;
use super::globs::GlobFilter;
use super::snippet::worker_thread_count;
use super::types::{CancelToken, SearchQuery};

/// Returns the bounded thread count used when constructing parallel `WalkBuilder` scans.
#[must_use]
pub(crate) fn configured_worker_threads() -> usize {
    worker_thread_count()
}

/// One file yielded immediately to the search scanner.
#[derive(Clone, Debug)]
pub(super) struct SearchFile {
    pub(super) path: String,
    pub(super) len: u64,
}

/// Filesystem traversal failures accumulated for completion metadata.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct WalkStats {
    pub(super) errors: usize,
}

/// Streams file paths directly into the scanner instead of retaining a workspace-wide list.
pub(super) fn walk_files(
    source: &dyn SearchSource,
    query: &SearchQuery,
    cancel: &CancelToken,
    mut visit: impl FnMut(SearchFile) -> bool,
) -> WalkStats {
    if let Some(root) = source.workspace_root() {
        walk_disk(root, query, cancel, &mut visit)
    } else {
        walk_source(source, query, cancel, &mut visit)
    }
}

/// Uses the `ignore` crate's depth-first walker for production filesystem roots.
fn walk_disk(
    root: &Path,
    query: &SearchQuery,
    cancel: &CancelToken,
    visit: &mut impl FnMut(SearchFile) -> bool,
) -> WalkStats {
    let mut builder = WalkBuilder::new(root);
    let respect_gitignore = query.respect_gitignore;
    let default_ignored_dirs: Vec<String> = if respect_gitignore {
        GitignoreMatcher::new()
            .default_directories()
            .map(str::to_owned)
            .collect()
    } else {
        Vec::new()
    };
    builder
        .threads(configured_worker_threads())
        .hidden(false)
        .git_ignore(respect_gitignore)
        .git_exclude(false)
        .git_global(false)
        .ignore(false)
        .parents(true)
        .require_git(false)
        .follow_links(false)
        // Prune `.git` unconditionally and mirror `GitignoreMatcher` defaults (`target`,
        // `node_modules`) before descending so monorepo scans never walk ignored trees.
        .filter_entry(move |entry| {
            if entry.depth() == 0 || !entry.file_type().is_some_and(|ft| ft.is_dir()) {
                return true;
            }
            let Some(name) = entry.file_name().to_str() else {
                return true;
            };
            if name == ".git" {
                return false;
            }
            !(respect_gitignore
                && (crate::file_index::is_pruned_walk_dir(name)
                    || default_ignored_dirs.iter().any(|dir| dir == name)))
        });
    let filter = GlobFilter::new(&query.include_globs, &query.exclude_globs);
    let mut stats = WalkStats::default();
    for result in builder.build() {
        if cancel.is_cancelled() {
            break;
        }
        let entry = match result {
            Ok(entry) => entry,
            Err(error) => {
                if error.io_error().is_some() {
                    stats.errors = stats.errors.saturating_add(1);
                }
                continue;
            }
        };
        let Some(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_file() {
            continue;
        }
        let Some(path) = relative_path(root, entry.path()) else {
            continue;
        };
        if is_git_metadata_path(&path) || (!filter.is_empty() && !filter.matches(&path)) {
            continue;
        }
        let len = entry.metadata().map_or(0, |metadata| metadata.len());
        if !visit(SearchFile { path, len }) {
            break;
        }
    }
    stats
}

/// Converts an absolute walker path to a normalized UTF-8 workspace-relative path.
fn relative_path(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?.to_str()?;
    Some(relative.replace('\\', "/"))
}

/// Excludes Git's internal database independent of user ignore settings.
fn is_git_metadata_path(path: &str) -> bool {
    path == ".git" || path.starts_with(".git/") || path.contains("/.git/")
}

/// Walks injected filesystems lazily, retaining only a directory stack and one listing at a time.
fn walk_source(
    source: &dyn SearchSource,
    query: &SearchQuery,
    cancel: &CancelToken,
    visit: &mut impl FnMut(SearchFile) -> bool,
) -> WalkStats {
    let filter = GlobFilter::new(&query.include_globs, &query.exclude_globs);
    let mut matcher = GitignoreMatcher::new();
    let mut pending = vec![String::new()];
    let mut stats = WalkStats::default();
    while let Some(directory) = pending.pop() {
        if cancel.is_cancelled() {
            break;
        }
        if query.respect_gitignore {
            load_directory_ignore(source, &directory, &mut matcher, &mut stats);
        }
        let entries = match source.read_dir(&directory) {
            Ok(entries) => entries,
            Err(_) => {
                stats.errors = stats.errors.saturating_add(1);
                continue;
            }
        };
        for entry in entries {
            if cancel.is_cancelled() {
                return stats;
            }
            let Ok(path) = child_path(&directory, &entry) else {
                continue;
            };
            if is_git_metadata_path(&path)
                || (query.respect_gitignore && matcher.is_ignored(&path, entry.is_dir()))
            {
                continue;
            }
            if entry.is_dir() {
                pending.push(path);
            } else if (filter.is_empty() || filter.matches(&path))
                && !visit(SearchFile {
                    path,
                    len: entry.byte_len(),
                })
            {
                return stats;
            }
        }
    }
    stats
}

/// Loads one nested `.gitignore` file without retaining file bodies beyond parsing.
fn load_directory_ignore(
    source: &dyn SearchSource,
    directory: &str,
    matcher: &mut GitignoreMatcher,
    stats: &mut WalkStats,
) {
    let path = join_path(directory, ".gitignore");
    match source.read_file(&path) {
        Ok(bytes) => {
            let contents = String::from_utf8_lossy(&bytes);
            if matcher.add_file(directory, &contents).is_err() {
                stats.errors = stats.errors.saturating_add(1);
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => stats.errors = stats.errors.saturating_add(1),
    }
}

/// Joins one normalized directory and child name.
fn join_path(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    }
}

/// Validates one direct child before adding it to the traversal stack.
fn child_path(directory: &str, entry: &FsEntry) -> Result<String, ()> {
    if entry.name().is_empty()
        || entry.name() == "."
        || entry.name() == ".."
        || entry.name().contains(['/', '\\', '\0'])
    {
        return Err(());
    }
    Ok(join_path(directory, entry.name()))
}
