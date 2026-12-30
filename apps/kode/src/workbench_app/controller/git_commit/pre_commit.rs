// @author kongweiguang
#![deny(unsafe_code)]

//! Real pre-commit text checks (trailing whitespace trim and final newline enforcement)
//! executed against staged non-partial regular files before committing.

use std::path::Path;

use kode_core::i18n::ArgValue;
use kode_git::{ChangeTreeEntry, GitCliRepo, StageCheckState, build_change_entries, stage_whole_files};

use crate::workbench_app::i18n::{tr, tr_args};

/// Maximum file size eligible for automatic pre-commit whitespace cleanup (`1 MiB`).
const MAX_PRE_COMMIT_FILE_BYTES: u64 = 1024 * 1024;

/// Summary produced by running pre-commit checks on staged text files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PreCommitCheckSummary {
    pub(crate) checked_files: usize,
    pub(crate) modified_files: usize,
    pub(crate) skipped_files: usize,
}

/// Enabled cleanup checks executed on eligible staged text files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PreCommitOptions {
    pub(crate) trim_trailing_ws: bool,
    pub(crate) ensure_final_newline: bool,
}

impl PreCommitOptions {
    /// Returns whether at least one pre-commit text transformation is enabled.
    #[must_use]
    pub(crate) const fn any_enabled(self) -> bool {
        self.trim_trailing_ws || self.ensure_final_newline
    }
}

/// Normalizes text according to the enabled pre-commit options without altering line ending style.
///
/// Preserves existing CRLF vs LF line endings so Windows and Unix files never receive noisy
/// whole-file diffs from whitespace cleanup.
#[must_use]
pub(crate) fn format_text_for_commit(input: &str, opts: PreCommitOptions) -> String {
    if input.is_empty() {
        return String::new();
    }
    let uses_crlf = input.contains("\r\n");
    let mut out = String::with_capacity(input.len() + 2);
    if opts.trim_trailing_ws {
        for chunk in input.split_inclusive('\n') {
            if let Some(without_lf) = chunk.strip_suffix('\n') {
                if let Some(without_crlf) = without_lf.strip_suffix('\r') {
                    out.push_str(without_crlf.trim_end_matches([' ', '\t']));
                    out.push_str("\r\n");
                } else {
                    out.push_str(without_lf.trim_end_matches([' ', '\t']));
                    out.push('\n');
                }
            } else {
                out.push_str(chunk.trim_end_matches([' ', '\t']));
            }
        }
    } else {
        out.push_str(input);
    }
    if opts.ensure_final_newline && !out.is_empty() && !out.ends_with('\n') {
        out.push_str(if uses_crlf { "\r\n" } else { "\n" });
    }
    out
}

/// Runs enabled pre-commit cleanup over fully staged regular UTF-8 files and re-stages edits.
///
/// Partially staged files are skipped deliberately so re-staging never clobbers the user's
/// unstaged hunk selections; deleted, conflicted, binary, and oversized (`>1 MiB`) files are
/// likewise skipped safely.
pub(crate) fn apply_pre_commit_checks(
    repo_root: &Path,
    opts: PreCommitOptions,
) -> Result<PreCommitCheckSummary, String> {
    let mut summary = PreCommitCheckSummary::default();
    if !opts.any_enabled() {
        return Ok(summary);
    }
    let repo = GitCliRepo::open(repo_root).map_err(|err| err.to_string())?;
    let snapshot = repo.status().map_err(|err| err.to_string())?;
    let entries = build_change_entries(snapshot.entries());
    let worktree = repo.worktree_dir();
    let mut restage: Vec<String> = Vec::new();
    for entry in entries.iter().filter(|e| is_eligible_entry(e)) {
        let abs = worktree.join(entry.path());
        if !abs.is_file() {
            summary.skipped_files += 1;
            continue;
        }
        let Ok(meta) = std::fs::metadata(&abs) else {
            summary.skipped_files += 1;
            continue;
        };
        if meta.len() > MAX_PRE_COMMIT_FILE_BYTES {
            summary.skipped_files += 1;
            continue;
        }
        let Ok(bytes) = std::fs::read(&abs) else {
            summary.skipped_files += 1;
            continue;
        };
        if bytes.contains(&0) {
            summary.skipped_files += 1;
            continue;
        }
        let Ok(original) = String::from_utf8(bytes) else {
            summary.skipped_files += 1;
            continue;
        };
        summary.checked_files += 1;
        let formatted = format_text_for_commit(&original, opts);
        if formatted != original {
            std::fs::write(&abs, formatted.as_bytes()).map_err(|err| err.to_string())?;
            restage.push(entry.path().to_owned());
            summary.modified_files += 1;
        }
    }
    if !restage.is_empty() {
        let refs: Vec<&str> = restage.iter().map(String::as_str).collect();
        stage_whole_files(&repo, &refs).map_err(|err| err.to_string())?;
    }
    Ok(summary)
}

/// Only fully staged, non-deleted, non-conflict files may be auto-formatted and re-staged.
fn is_eligible_entry(entry: &ChangeTreeEntry) -> bool {
    entry.stage_state() == StageCheckState::FullyStaged && !entry.is_deleted()
}

/// Formats a user-facing summary notice for completed pre-commit checks.
#[must_use]
pub(crate) fn format_pre_commit_notice(summary: &PreCommitCheckSummary) -> String {
    if summary.checked_files == 0 {
        return tr("git-commit-checks-none");
    }
    tr_args(
        "git-commit-checks-summary",
        &[
            ("checked", ArgValue::Int(summary.checked_files as i64)),
            ("modified", ArgValue::Int(summary.modified_files as i64)),
        ],
    )
}

impl crate::workbench_app::controller::KodeWorkbench {
    /// Returns the worktree root for discovered multi-repo entry `index`, if present.
    pub(crate) fn multi_repo_root_at(&self, index: usize) -> Option<std::path::PathBuf> {
        self.git_multi
            .repos
            .get(index)
            .map(|r| r.dirs.worktree_root.clone())
    }

    /// Mirrors freshly mutated repo entries into `git_multi` before an async open finishes.
    pub(crate) fn sync_multi_cache_from_repo(&mut self, repo: &GitCliRepo) {
        let Ok(snap) = repo.status() else {
            self.request_git_async_refresh();
            return;
        };
        let entries: std::sync::Arc<[ChangeTreeEntry]> =
            std::sync::Arc::from(build_change_entries(snap.entries()));
        let folders = std::sync::Arc::new(kode_git::aggregate_folder_states(&entries));
        let branch = self.git.branch().to_owned();
        let git_gen = self.git.git_gen();
        let _ = self
            .git_multi
            .sync_active_entry_cache(entries, folders, &branch, git_gen);
        self.request_git_async_refresh();
    }

    /// Returns whether a background commit job is currently in flight.
    #[cfg(test)]
    pub(crate) fn is_git_committing(&self) -> bool {
        self.git.is_committing()
    }

    /// Returns whether a background Git status refresh is currently in flight.
    #[cfg(test)]
    pub(crate) fn is_git_updating(&self) -> bool {
        self.git.is_updating()
    }
}
