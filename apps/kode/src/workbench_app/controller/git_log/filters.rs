// @author kongweiguang

//! Clock, candidate caching, and re-exports for the 4 interactive Git Log filter dropdowns.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kode_git::{
    CommitDetails, DEFAULT_REPO_SCAN_DEPTH, GitLogCommit, GitLogFilter, discover_workspace_repos,
};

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

    /// Switches to the sub-repository owning `workspace_rel_path`, sets the `Paths` filter to
    /// its repo-relative path, clears competing filters, and triggers an immediate async reload.
    pub(crate) fn open_file_history_for_path(
        &mut self,
        workspace_root: &Path,
        workspace_rel_path: &str,
    ) -> Result<String, String> {
        let mut repos = self.e4.discovered_repos.clone();
        if repos.is_empty() {
            repos = discover_workspace_repos(workspace_root, DEFAULT_REPO_SCAN_DEPTH)
                .into_iter()
                .map(|r| (r.name, r.dirs.worktree_root))
                .collect();
            if !repos.is_empty() {
                self.e4.all_repo_names = repos.iter().map(|(n, _)| n.clone()).collect();
                self.e4.discovered_repos = repos.clone();
            }
        }
        let abs_target = resolve_target_abs_path(workspace_root, workspace_rel_path);
        let (owner_idx, owner_name, owner_root) =
            find_owning_repo(&repos, &self.root, &abs_target)
                .ok_or_else(|| crate::workbench_app::i18n::tr("git-file-history-no-repo"))?;
        let repo_rel = compute_repo_relative_path(&owner_root, &abs_target);
        let display = if repo_rel.is_empty() {
            owner_name
        } else {
            repo_rel.clone()
        };
        if repos.len() > 1 {
            self.e4.repo_filter_root = Some(owner_root);
            self.e4.selected_repo_section = owner_idx.map(|i| (i, kode_git::GitRefKind::Head));
        } else {
            self.e4.repo_filter_root = Some(owner_root);
            self.e4.selected_repo_section = None;
        }
        self.reset_w9_filters();
        self.w9.selected_ref_index = None;
        let filter = GitLogFilter {
            path: (!repo_rel.is_empty()).then_some(repo_rel),
            ..GitLogFilter::default()
        };
        self.apply_filter_async(filter);
        Ok(display)
    }

    /// Resolves the deepest owning repository root and repo-relative path for `Compare with Branch…`.
    pub(crate) fn resolve_repo_path_for_compare(
        &mut self,
        workspace_root: &Path,
        workspace_rel_path: &str,
    ) -> Result<(PathBuf, String), String> {
        let mut repos = self.e4.discovered_repos.clone();
        if repos.is_empty() {
            repos = discover_workspace_repos(workspace_root, DEFAULT_REPO_SCAN_DEPTH)
                .into_iter()
                .map(|r| (r.name, r.dirs.worktree_root))
                .collect();
            if !repos.is_empty() {
                self.e4.all_repo_names = repos.iter().map(|(n, _)| n.clone()).collect();
                self.e4.discovered_repos = repos.clone();
            }
        }
        let abs_target = resolve_target_abs_path(workspace_root, workspace_rel_path);
        let (_, _, owner_root) = find_owning_repo(&repos, &self.root, &abs_target)
            .ok_or_else(|| crate::workbench_app::i18n::tr("git-compare-branch-no-repo"))?;
        let repo_rel = compute_repo_relative_path(&owner_root, &abs_target);
        Ok((owner_root, repo_rel))
    }
}

/// Resolves a workspace-relative or absolute display path against `workspace_root`.
fn resolve_target_abs_path(workspace_root: &Path, raw: &str) -> PathBuf {
    let trimmed = raw.trim().trim_matches('/');
    let p = Path::new(trimmed);
    if p.is_absolute() {
        p.to_path_buf()
    } else if trimmed.is_empty() {
        workspace_root.to_path_buf()
    } else {
        workspace_root.join(trimmed)
    }
}

/// Selects the deepest repository whose worktree root contains `abs_target`.
fn find_owning_repo(
    discovered: &[(String, PathBuf)],
    fallback_root: &Path,
    abs_target: &Path,
) -> Option<(Option<usize>, String, PathBuf)> {
    let target_norm = normalize_path_for_prefix(abs_target);
    let mut best: Option<(usize, usize, String, PathBuf)> = None;
    for (idx, (name, root)) in discovered.iter().enumerate() {
        let root_norm = normalize_path_for_prefix(root);
        if path_starts_with_norm(&target_norm, &root_norm) {
            let depth = root_norm.len();
            if best.as_ref().is_none_or(|(_, d, _, _)| depth > *d) {
                best = Some((idx, depth, name.clone(), root.clone()));
            }
        }
    }
    if let Some((idx, _, name, root)) = best {
        return Some((Some(idx), name, root));
    }
    if discovered.is_empty() && fallback_root.join(".git").exists() {
        let root_norm = normalize_path_for_prefix(fallback_root);
        if path_starts_with_norm(&target_norm, &root_norm) {
            let name = fallback_root
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("repo")
                .to_owned();
            return Some((None, name, fallback_root.to_path_buf()));
        }
    }
    None
}

/// Normalizes slashes, trims verbatim prefixes, and lowercases drive letters on Windows.
fn normalize_path_for_prefix(path: &Path) -> String {
    let cleaned = kode_core::format_display_path(path).replace('\\', "/");
    let stripped = cleaned.trim_end_matches('/');
    if cfg!(windows) {
        stripped.to_ascii_lowercase()
    } else {
        stripped.to_owned()
    }
}

/// Checks boundary-safe path prefix equality on normalized slash-separated paths.
fn path_starts_with_norm(target: &str, root: &str) -> bool {
    if target == root {
        return true;
    }
    target
        .strip_prefix(root)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Computes a slash-separated repository-relative path without leading slashes.
fn compute_repo_relative_path(repo_root: &Path, abs_target: &Path) -> String {
    if let Some(rel) = kode_core::format_relative_display_path(repo_root, abs_target) {
        return rel.replace('\\', "/").trim_matches('/').to_owned();
    }
    let root_norm = normalize_path_for_prefix(repo_root);
    let target_raw = kode_core::format_display_path(abs_target).replace('\\', "/");
    let target_trimmed = target_raw.trim_end_matches('/');
    let target_cmp = if cfg!(windows) {
        target_trimmed.to_ascii_lowercase()
    } else {
        target_trimmed.to_owned()
    };
    if target_cmp == root_norm {
        return String::new();
    }
    if target_cmp.starts_with(&root_norm)
        && target_trimmed.len() > root_norm.len()
        && target_trimmed.as_bytes().get(root_norm.len()) == Some(&b'/')
    {
        return target_trimmed[root_norm.len() + 1..].to_owned();
    }
    String::new()
}

#[cfg(test)]
#[path = "filters_w37_tests.rs"]
mod w37_tests;
