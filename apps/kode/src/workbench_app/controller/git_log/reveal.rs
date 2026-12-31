// @author kongweiguang
#![deny(unsafe_code)]

//! Reveals a specific commit OID inside Git Log, selecting the owning sub-repository.

use std::path::{Path, PathBuf};

use kode_git::{DEFAULT_REPO_SCAN_DEPTH, GitLogFilter, discover_workspace_repos};

use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PanelId;

/// Returns a 7-character short display prefix for a commit OID.
#[must_use]
pub(crate) fn short_commit_oid(oid: &str) -> &str {
    let trimmed = oid.trim();
    let end = trimmed
        .char_indices()
        .nth(7)
        .map_or(trimmed.len(), |(idx, _)| idx);
    &trimmed[..end]
}

/// Returns `true` when `oid` is non-empty and not an all-zero uncommitted sentinel.
#[must_use]
pub(crate) fn is_committed_oid(oid: &str) -> bool {
    let trimmed = oid.trim();
    !trimmed.is_empty() && !trimmed.bytes().all(|b| b == b'0')
}

impl super::GitLogController {
    /// Focuses or filters to `commit_oid` inside the currently active repository.
    ///
    /// Already-loaded commits scroll into view and select directly without hiding surrounding
    /// history; unloaded commits clear competing filters and query the 7-char OID prefix.
    pub(crate) fn reveal_commit_oid_in_active_repo(
        &mut self,
        commit_oid: &str,
    ) -> Result<(String, bool), String> {
        let oid = commit_oid.trim().to_ascii_lowercase();
        if !is_committed_oid(&oid) {
            return Err(tr("git-blame-commit-unavailable"));
        }
        let short = short_commit_oid(&oid).to_owned();
        let owner_root = self
            .e4
            .repo_filter_root
            .clone()
            .unwrap_or_else(|| self.current_repo_root());
        if let Some(handle) = find_loaded_handle(self, &oid, &owner_root) {
            if let Some(index) = self
                .paginator
                .commits()
                .iter()
                .position(|commit| commit.handle == handle)
            {
                let window = Self::default_page_rows();
                if index < self.graph_scroll_offset || index >= self.graph_scroll_offset + window {
                    self.graph_scroll_offset = index;
                }
            }
            let _ = self.select_commit(handle);
            return Ok((short, true));
        }
        self.reset_w9_filters();
        self.w9.selected_ref_index = None;
        let filter = GitLogFilter {
            query: short.clone(),
            ..GitLogFilter::default()
        };
        self.apply_filter_async(filter);
        Ok((short, false))
    }

    /// Opens the owning sub-repository for `workspace_rel_path` and focuses or filters to `commit_oid`.
    ///
    /// Already-loaded commits in the target repository are scrolled into view and selected directly;
    /// otherwise competing filters are cleared and the query filter narrows to the 7-char OID so the
    /// async reload locates commits outside the initial page window.
    pub(crate) fn reveal_commit_oid_for_path(
        &mut self,
        workspace_root: &Path,
        workspace_rel_path: &str,
        commit_oid: &str,
    ) -> Result<String, String> {
        let oid = commit_oid.trim().to_ascii_lowercase();
        if !is_committed_oid(&oid) {
            return Err(tr("git-blame-commit-unavailable"));
        }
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
        let abs_target = resolve_abs_path(workspace_root, workspace_rel_path);
        let (owner_idx, owner_root) = find_owning_repo(&repos, &self.root, &abs_target)
            .ok_or_else(|| tr("git-blame-not-in-repo"))?;
        if repos.len() > 1 {
            self.e4.repo_filter_root = Some(owner_root.clone());
            self.e4.selected_repo_section = owner_idx.map(|i| (i, kode_git::GitRefKind::Head));
        } else {
            self.e4.repo_filter_root = Some(owner_root.clone());
            self.e4.selected_repo_section = None;
        }
        let short = short_commit_oid(&oid).to_owned();
        if let Some(handle) = find_loaded_handle(self, &oid, &owner_root) {
            if let Some(index) = self
                .paginator
                .commits()
                .iter()
                .position(|commit| commit.handle == handle)
            {
                let window = Self::default_page_rows();
                if index < self.graph_scroll_offset || index >= self.graph_scroll_offset + window {
                    self.graph_scroll_offset = index;
                }
            }
            let _ = self.select_commit(handle);
            return Ok(short);
        }
        self.reset_w9_filters();
        self.w9.selected_ref_index = None;
        let filter = GitLogFilter {
            query: short.clone(),
            ..GitLogFilter::default()
        };
        self.apply_filter_async(filter);
        Ok(short)
    }
}

/// Switches from Reflog to the Git Log tab and selects or filters to `commit_oid`.
pub(crate) fn reveal_reflog_commit_in_git_log(state: &mut WorkbenchState, commit_oid: &str) {
    let result = {
        let Ok(mut c) = state.controller.try_borrow_mut() else {
            return;
        };
        c.git_log_mut().reveal_commit_oid_in_active_repo(commit_oid)
    };
    state.shell.activate_panel(PanelId::Git);
    state.shell.branch_flow.w23.reflog_active = false;
    state.shell.git_console = false;
    state.shell.branch_flow.w23.bump_rev();
    match result {
        Ok((short, was_loaded)) => {
            if !was_loaded {
                state.shell.git_filter_bar_open = true;
                state.shell.w6.git_log_query = short.clone();
            }
            let notice = crate::workbench_app::i18n::tr_args(
                "git-blame-revealed-commit",
                &[("short", kode_core::i18n::ArgValue::Str(&short))],
            );
            state.shell.notifications.push_bridged_notice(
                crate::workbench_app::services::notifications::ToastSeverity::Info,
                &notice,
                "Git",
                crate::workbench_app::messages::feedback::current_epoch_ms(),
            );
            state.shell.notice = Some(notice);
        }
        Err(err) => {
            state.shell.notifications.push_bridged_notice(
                crate::workbench_app::services::notifications::ToastSeverity::Error,
                &err,
                "Git",
                crate::workbench_app::messages::feedback::current_epoch_ms(),
            );
            state.shell.notice = Some(err);
        }
    }
}

/// Activates the Git Log panel and reveals `commit_oid` for the active editor file.
pub(crate) fn reveal_active_file_commit_in_git_log(state: &mut WorkbenchState, commit_oid: &str) {
    let target = state.controller.try_borrow().ok().and_then(|c| {
        let rel = c.active_display_path()?;
        Some((PathBuf::from(c.workspace_root_str()), rel))
    });
    let Some((ws_root, rel_path)) = target else {
        state.shell.notice = Some(tr("git-blame-not-in-repo"));
        return;
    };
    let result = {
        let Ok(mut c) = state.controller.try_borrow_mut() else {
            return;
        };
        c.git_log_mut()
            .reveal_commit_oid_for_path(&ws_root, &rel_path, commit_oid)
    };
    match result {
        Ok(short) => {
            state.shell.activate_panel(PanelId::Git);
            state.shell.git_console = false;
            state.shell.git_filter_bar_open = true;
            state.shell.w6.git_log_query = short.clone();
            state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
                "git-blame-revealed-commit",
                &[("short", kode_core::i18n::ArgValue::Str(&short))],
            ));
        }
        Err(err) => {
            state.shell.notice = Some(err);
        }
    }
}

/// Activates Git Log, switches to the owning sub-repo when multi-repo, and reveals `commit_oid`.
pub(crate) fn reveal_commit_oid_in_active_repo_or_path(
    state: &mut WorkbenchState,
    repo_root: Option<&Path>,
    display_path: &str,
    commit_oid: &str,
) {
    let ws_root = state
        .controller
        .try_borrow()
        .ok()
        .map(|c| PathBuf::from(c.workspace_root_str()));
    let Some(ws_root) = ws_root else {
        return;
    };
    let outcome = {
        let Ok(mut c) = state.controller.try_borrow_mut() else {
            return;
        };
        let multi_idx = repo_root.and_then(|root| {
            let target_norm = norm_path(root);
            c.git_multi
                .repos
                .iter()
                .position(|r| norm_path(&r.dirs.worktree_root) == target_norm)
        });
        if c.git_multi.repos.len() > 1
            && let Some(idx) = multi_idx
        {
            let _ = c.select_git_log_repo(Some(idx));
        }
        let log = c.git_log_mut();
        if let Some(root) = repo_root {
            log.e4.repo_filter_root = Some(root.to_path_buf());
            if let Some(idx) = multi_idx
                && log.e4.discovered_repos.len() > 1
            {
                log.e4.selected_repo_section = Some((idx, kode_git::GitRefKind::Head));
            }
        }
        let res = log.reveal_commit_oid_for_path(&ws_root, display_path, commit_oid);
        let selected = log.selected_handle_for_ui().is_some();
        res.map(|short| (short, selected, multi_idx))
    };
    match outcome {
        Ok((short, was_selected, multi_idx)) => {
            if state.shell.w6.git_multi.is_multi_repo()
                && let Some(idx) = multi_idx
            {
                state.shell.w6.git_multi.log_filter_repo_index = Some(idx);
            }
            state.shell.activate_panel(PanelId::Git);
            state.shell.branch_flow.w23.reflog_active = false;
            state.shell.git_console = false;
            if !was_selected {
                state.shell.git_filter_bar_open = true;
                state.shell.w6.git_log_query = short.clone();
            }
            let notice = crate::workbench_app::i18n::tr_args(
                "git-blame-revealed-commit",
                &[("short", kode_core::i18n::ArgValue::Str(&short))],
            );
            state.shell.notifications.push_bridged_notice(
                crate::workbench_app::services::notifications::ToastSeverity::Info,
                &notice,
                "Git",
                crate::workbench_app::messages::feedback::current_epoch_ms(),
            );
            state.shell.notice = Some(notice);
        }
        Err(err) => {
            state.shell.notifications.push_bridged_notice(
                crate::workbench_app::services::notifications::ToastSeverity::Error,
                &err,
                "Git",
                crate::workbench_app::messages::feedback::current_epoch_ms(),
            );
            state.shell.notice = Some(err);
        }
    }
}

/// Finds a matching loaded commit handle scoped to `owner_root`.
fn find_loaded_handle(
    controller: &super::GitLogController,
    oid_hex: &str,
    owner_root: &Path,
) -> Option<kode_git::CommitHandle> {
    let commit = controller
        .paginator
        .commits()
        .iter()
        .find(|c| c.oid.as_str().eq_ignore_ascii_case(oid_hex))?;
    let handle = commit.handle;
    let owner_norm = norm_path(owner_root);
    let matches_repo = controller
        .e4
        .commit_repos
        .get(&handle)
        .map_or_else(
            || norm_path(&controller.root) == owner_norm,
            |meta| norm_path(&meta.root) == owner_norm,
        );
    matches_repo.then_some(handle)
}

fn resolve_abs_path(workspace_root: &Path, raw: &str) -> PathBuf {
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

fn find_owning_repo(
    discovered: &[(String, PathBuf)],
    fallback_root: &Path,
    abs_target: &Path,
) -> Option<(Option<usize>, PathBuf)> {
    let target_norm = norm_path(abs_target);
    let mut best: Option<(usize, usize, PathBuf)> = None;
    for (idx, (_, root)) in discovered.iter().enumerate() {
        let root_norm = norm_path(root);
        if path_starts_with(&target_norm, &root_norm) {
            let depth = root_norm.len();
            if best.as_ref().is_none_or(|(_, d, _)| depth > *d) {
                best = Some((idx, depth, root.clone()));
            }
        }
    }
    if let Some((idx, _, root)) = best {
        return Some((Some(idx), root));
    }
    if discovered.is_empty() && fallback_root.join(".git").exists() {
        let root_norm = norm_path(fallback_root);
        if path_starts_with(&target_norm, &root_norm) {
            return Some((None, fallback_root.to_path_buf()));
        }
    }
    None
}

fn norm_path(path: &Path) -> String {
    let cleaned = kode_core::format_display_path(path).replace('\\', "/");
    let stripped = cleaned.trim_end_matches('/');
    if cfg!(windows) {
        stripped.to_ascii_lowercase()
    } else {
        stripped.to_owned()
    }
}

fn path_starts_with(target: &str, root: &str) -> bool {
    target == root
        || target
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    fn init_repo(dir: &Path, file: &str, body: &str) -> String {
        fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let full = dir.join(file);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
        }
        fs::write(&full, body).unwrap_or_else(|e| panic!("write: {e}"));
        for args in [
            vec!["init", "-b", "main"],
            vec!["config", "user.email", "t@example.com"],
            vec!["config", "user.name", "Tester"],
            vec!["add", "."],
            vec!["commit", "--quiet", "-m", "feat: initial"],
        ] {
            let out = std::process::Command::new("git")
                .current_dir(dir)
                .args(args)
                .output()
                .unwrap_or_else(|e| panic!("git: {e}"));
            assert!(out.status.success(), "git failed: {}", String::from_utf8_lossy(&out.stderr));
        }
        let rev = std::process::Command::new("git")
            .current_dir(dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap_or_else(|e| panic!("rev-parse: {e}"));
        String::from_utf8_lossy(&rev.stdout).trim().to_owned()
    }

    #[test]
    fn reveal_commit_selects_subrepo_clears_filters_and_rejects_uncommitted() {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let ws = std::env::temp_dir().join(format!("kode-w38-reveal-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&ws);
        let repo_a = ws.join("repo-a");
        let repo_b = ws.join("repo-b");
        let _oid_a = init_repo(&repo_a, "src/a.rs", "pub fn a() {}\n");
        let oid_b = init_repo(&repo_b, "src/b.rs", "pub fn b() {}\n");

        let mut log = crate::workbench_app::controller::GitLogController::new(repo_a.clone());
        log.e4.workspace_root = ws.clone();
        log.e4.discovered_repos = vec![
            ("repo-a".to_owned(), repo_a),
            ("repo-b".to_owned(), repo_b.clone()),
        ];
        log.reset_paginator_filter(GitLogFilter {
            branch: Some("stale".to_owned()),
            author: Some("Other".to_owned()),
            ..GitLogFilter::default()
        });

        assert!(
            log.reveal_commit_oid_for_path(
                &ws,
                "repo-b/src/b.rs",
                "0000000000000000000000000000000000000000"
            )
            .is_err()
        );
        let short = log
            .reveal_commit_oid_for_path(&ws, "repo-b/src/b.rs", &oid_b)
            .unwrap_or_else(|e| panic!("reveal failed: {e}"));
        assert_eq!(short, &oid_b[..7]);
        assert_eq!(log.e4.repo_filter_root.as_deref(), Some(repo_b.as_path()));
        assert_eq!(log.e4.selected_repo_section, Some((1, kode_git::GitRefKind::Head)));
        assert_eq!(log.active_filter().query, short);
        assert_eq!(log.active_filter().branch, None);
        assert_eq!(log.active_filter().author, None);

        let _ = fs::remove_dir_all(&ws);
    }

    #[test]
    fn reveal_commit_scrolls_and_selects_loaded_commit_directly() {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let ws = std::env::temp_dir().join(format!("kode-w38-reveal-hit-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&ws);
        let oid = init_repo(&ws, "main.rs", "fn main() {}\n");

        let mut log = crate::workbench_app::controller::GitLogController::new(ws.clone());
        log.refresh().unwrap_or_else(|e| panic!("refresh: {e}"));
        let expected_handle = log.paginator.commits()[0].handle;
        log.selected_handle = None;

        let short = log
            .reveal_commit_oid_for_path(&ws, "main.rs", &oid)
            .unwrap_or_else(|e| panic!("reveal loaded: {e}"));
        assert_eq!(short, &oid[..7]);
        assert_eq!(log.selected_handle, Some(expected_handle));

        let _ = fs::remove_dir_all(&ws);
    }
}
