// @author kongweiguang

//! Background-safe directory traversal with nested ignore rule loading.

use std::sync::Arc;

use crate::workspace::{FsEntry, GitignoreMatcher};

use super::SearchSource;
use super::types::{CancelToken, SearchQuery};

/// One candidate file retained for the worker phase.
#[derive(Clone, Debug)]
pub(super) struct SearchFile {
    pub(super) path: String,
    pub(super) len: u64,
}

/// Walks workspace directories iteratively and skips ignored descendants.
pub(super) fn collect_files(
    source: &Arc<dyn SearchSource>,
    query: &SearchQuery,
    cancel: &CancelToken,
) -> Vec<SearchFile> {
    let mut matcher = GitignoreMatcher::new();
    let mut pending = vec![String::new()];
    let mut files = Vec::new();
    while let Some(directory) = pending.pop() {
        if cancel.is_cancelled() {
            break;
        }
        if query.respect_gitignore {
            let ignore_path = join_path(&directory, ".gitignore");
            match source.read_file(&ignore_path) {
                Ok(bytes) => {
                    let contents = String::from_utf8_lossy(&bytes);
                    let _ = matcher.add_file(&directory, &contents);
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => {}
            }
        }
        let Ok(mut entries) = source.read_dir(&directory) else {
            continue;
        };
        entries.sort_by(|left, right| left.name().cmp(right.name()));
        for entry in entries {
            if cancel.is_cancelled() {
                break;
            }
            let Ok(path) = child_path(&directory, &entry) else {
                continue;
            };
            if matcher.is_ignored(&path, entry.is_dir()) {
                continue;
            }
            if entry.is_dir() {
                pending.push(path);
            } else {
                files.push(SearchFile {
                    path,
                    len: entry.byte_len(),
                });
            }
        }
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    files
}

/// Joins the directory and ignore-file name without producing an absolute path.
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
