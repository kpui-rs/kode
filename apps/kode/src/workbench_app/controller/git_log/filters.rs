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

impl super::GitLogController {
    /// Returns the draft text typed inside the open `User` or `Paths` filter popover.
    pub(crate) fn filter_popover_query(&self) -> &str {
        &self.w9.filter_popover_query
    }

    /// Appends printable characters into the active `User` or `Paths` popover query.
    pub(crate) fn filter_popover_push_text(&mut self, text: &str) -> bool {
        if !matches!(
            self.w9.active_dropdown,
            GitLogFilterDropdown::Author | GitLogFilterDropdown::Path
        ) {
            return false;
        }
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if filtered.is_empty() {
            return false;
        }
        self.w9.filter_popover_query.push_str(&filtered);
        true
    }

    /// Removes the last character from the active `User` or `Paths` popover query.
    pub(crate) fn filter_popover_pop_char(&mut self) -> bool {
        if !matches!(
            self.w9.active_dropdown,
            GitLogFilterDropdown::Author | GitLogFilterDropdown::Path
        ) {
            return false;
        }
        self.w9.filter_popover_query.pop();
        true
    }

    /// Applies the typed `User` or `Paths` popover query asynchronously and closes the popover.
    pub(crate) fn apply_filter_popover_query_async(&mut self) -> bool {
        let query = self.w9.filter_popover_query.trim().to_owned();
        let value = (!query.is_empty()).then_some(query);
        match self.w9.active_dropdown {
            GitLogFilterDropdown::Author => {
                self.select_author_filter_async(value);
                true
            }
            GitLogFilterDropdown::Path => {
                self.select_path_filter_async(value);
                true
            }
            _ => false,
        }
    }
}
