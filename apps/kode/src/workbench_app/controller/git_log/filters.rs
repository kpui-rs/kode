// @author kongweiguang

//! Clock, candidate caching, and re-exports for the 4 interactive Git Log filter dropdowns.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kode_git::{CommitDetails, GitLogCommit};

pub(super) use crate::workbench_app::emit::bottom::git_log::log_models::{
    DatePreset, FilterCandidateContext, FilterCandidates, GitLogFilterDropdown,
    count_active_filters,
};
use crate::workbench_app::emit::bottom::git_log::log_models::VirtualUncommittedRow;

const MAX_CACHED_CANDIDATES: usize = 128;

/// Returns the current wall-clock Unix timestamp in seconds (clamped non-negative).
pub(crate) fn current_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs().min(i64::MAX as u64) as i64)
        .unwrap_or(0)
}

/// Inserts commit authors into the bounded cache so active filters never hide sibling users.
pub(super) fn cache_commit_authors(known_authors: &mut BTreeSet<String>, commits: &[GitLogCommit]) {
    for commit in commits {
        if known_authors.len() >= MAX_CACHED_CANDIDATES {
            break;
        }
        let author = commit.author.trim();
        if !author.is_empty() {
            known_authors.insert(author.to_owned());
        }
    }
}

/// Inserts file paths from commit details and uncommitted changes into the bounded cache.
pub(super) fn cache_touched_paths(
    known_paths: &mut BTreeSet<String>,
    selected_details: Option<&CommitDetails>,
    virtual_uncommitted: Option<&VirtualUncommittedRow>,
) {
    if let Some(details) = selected_details {
        for file in &details.files {
            if known_paths.len() >= MAX_CACHED_CANDIDATES {
                return;
            }
            let path = file.path.trim();
            if !path.is_empty() {
                known_paths.insert(path.to_owned());
            }
        }
    }
    if let Some(uncommitted) = virtual_uncommitted {
        for file in &uncommitted.files {
            if known_paths.len() >= MAX_CACHED_CANDIDATES {
                return;
            }
            let path = file.path.trim();
            if !path.is_empty() {
                known_paths.insert(path.to_owned());
            }
        }
    }
}

/// Derives sorted relative sub-repo folder labels inside `workspace_root`.
pub(super) fn collect_repo_folders(
    workspace_root: &Path,
    discovered_repos: &[(String, PathBuf)],
) -> Vec<String> {
    let mut folders = BTreeSet::new();
    for (name, root) in discovered_repos {
        if let Ok(rel) = root.strip_prefix(workspace_root) {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if !rel_str.trim().is_empty() {
                folders.insert(rel_str);
                continue;
            }
        }
        if !name.trim().is_empty() {
            folders.insert(name.trim().to_owned());
        }
    }
    folders.into_iter().collect()
}
