// @author kongweiguang

//! Revision-checked, identity-verified `Stage Hunk` and `Revert Hunk` execution against `GitCliRepo`.

mod publish;

use kode_buffer::DocumentRevision;
use kode_buffer::buffer::file_ownership::{open_for_verified_read, same_physical_identity};
use kode_git::{
    DiffCompareMode, DiffDocument, DiffEngineError, DiffHunk, GitCliRepo, HunkId, revert_hunk,
};

pub(super) use self::publish::WorktreePublishOutcome;
use self::publish::{
    capture_worktree_snapshot, is_valid_identity, publish_worktree_atomic,
    read_handle_exact_with_identity,
};
use super::super::KodeWorkbench;
use super::GitLogController;

impl GitLogController {
    /// Stages (`IndexVsWorktree`) or unstages (`HeadVsIndex`) the targeted visible hunk.
    ///
    /// Records the exact Git command outcome in `Git -> Console` and reopens the diff view so
    /// remaining hunks and line numbers stay synchronized with the index.
    pub(crate) fn stage_hunk(&mut self, target_hunk_id: Option<HunkId>) -> Result<(), String> {
        let started = std::time::Instant::now();
        let (path, mode, prev_hunk, is_unstage, result) = {
            self.ensure_repo()?;
            let repo = self
                .repo
                .as_ref()
                .ok_or_else(|| crate::workbench_app::i18n::tr("git-repo-unavailable"))?;
            let Some(doc) = self.diff_doc.as_ref() else {
                return Err("no active diff view".to_owned());
            };
            let path = doc.path().to_owned();
            let mode = doc.mode().clone();
            let hunk_id = target_hunk_id.or(self.diff_active_hunk_id);
            let is_unstage = matches!(mode, DiffCompareMode::HeadVsIndex);
            let res = if is_unstage {
                unstage_index_hunk(repo, doc, hunk_id)
            } else {
                execute_stage_hunk(repo, doc, hunk_id)
            };
            (path, mode, self.diff_active_hunk, is_unstage, res)
        };
        let label = if is_unstage { "git unstage hunk" } else { "git stage hunk" };
        match result {
            Ok(()) => {
                self.record_console(label, started, Some(0), "");
                self.reopen_after_hunk_mutation(&path, mode, prev_hunk)
            }
            Err(msg) => {
                self.record_console(label, started, Some(1), &msg);
                Err(msg)
            }
        }
    }
}

impl KodeWorkbench {
    /// Stages (`IndexVsWorktree`) or unstages (`HeadVsIndex`) the specified visible hunk and
    /// refreshes Git status so both Diff and Commit staged/unstaged trees update live.
    pub(crate) fn stage_diff_hunk(
        &mut self,
        target_hunk_id: Option<HunkId>,
    ) -> Result<(), String> {
        self.git_log.stage_hunk(target_hunk_id)?;
        self.refresh_git_state();
        Ok(())
    }
    /// Refuses worktree hunk revert when a matching open editor tab has unsaved edits.
    ///
    /// Always refreshes Git state after publication, returning any retained-backup notice.
    #[cfg(test)]
    pub(crate) fn revert_active_diff_hunk(&mut self) -> Result<Option<String>, String> {
        self.revert_diff_hunk(None)
    }

    /// Reverts the specified visible hunk (or active hunk when `None`), reloads clean open
    /// editor tabs for worktree reverts, and refreshes Git state.
    pub(crate) fn revert_diff_hunk(
        &mut self,
        target_hunk_id: Option<HunkId>,
    ) -> Result<Option<String>, String> {
        let is_worktree_revert = matches!(
            self.git_log.active_diff_target(),
            Some((_, DiffCompareMode::IndexVsWorktree))
        );
        if let Some((rel_path, DiffCompareMode::IndexVsWorktree)) =
            self.git_log.active_diff_target()
        {
            self.ensure_no_dirty_tab_for_path(&rel_path)?;
        }
        let notice = self.git_log.revert_hunk(target_hunk_id)?;
        if is_worktree_revert {
            let _ = self.reload_open_buffers_after_checkout();
        }
        self.refresh_git_state();
        Ok(notice)
    }

    fn ensure_no_dirty_tab_for_path(&self, rel_path: &str) -> Result<(), String> {
        let normalized_target = normalize_worktree_path(rel_path)?;
        let target_full = self.root.join(&normalized_target);
        let target_canon = std::fs::canonicalize(&target_full).ok();
        let target_id =
            kode_buffer::buffer::file_ownership::physical_identity_of_path(&target_full)
                .ok()
                .filter(is_valid_identity);

        for entry in self.registry.documents() {
            if !entry.buffer().is_dirty() {
                continue;
            }
            let display = entry
                .display_path()
                .replace('\\', "/")
                .trim_start_matches("./")
                .to_owned();
            let display_match = if cfg!(windows) {
                display.eq_ignore_ascii_case(&normalized_target)
            } else {
                display == normalized_target
            };
            let backing_match = entry.buffer().metadata().path().is_some_and(|tab_path| {
                let canon_match = target_canon
                    .as_ref()
                    .and_then(|expected| {
                        std::fs::canonicalize(tab_path)
                            .ok()
                            .map(|actual| actual == *expected)
                    })
                    .unwrap_or(false);
                if canon_match {
                    return true;
                }
                if let Some(expected_id) = target_id.as_ref()
                    && let Ok(actual_id) =
                        kode_buffer::buffer::file_ownership::physical_identity_of_path(tab_path)
                {
                    return same_physical_identity(&actual_id, expected_id);
                }
                false
            });
            if display_match || backing_match {
                return Err(format!(
                    "cannot revert worktree hunk: '{normalized_target}' has unsaved changes in an open editor tab"
                ));
            }
        }
        Ok(())
    }
}

/// Validates `IndexVsWorktree`, resolves the exact visible `HunkId`, and stages it atomically.
pub(super) fn execute_stage_hunk(
    repo: &GitCliRepo,
    doc: &DiffDocument,
    active_hunk_id: Option<HunkId>,
) -> Result<(), String> {
    doc.mode()
        .validate_stage_allowed()
        .map_err(|error| error.to_string())?;
    let expected_hunk = resolve_visible_hunk(doc, active_hunk_id, "stage")?;
    let path = normalize_worktree_path(doc.path())?;
    let worktree_text = read_worktree_text_exact(repo, &path)?;
    let doc_rev = doc.exact_snapshot().document_revision();
    let live_snapshot = repo
        .diff_worktree(&path, &worktree_text, doc_rev)
        .map_err(|error| error.to_string())?;
    let live_hunk = find_matching_live_hunk(live_snapshot.snapshot().hunks(), expected_hunk)?;
    let tx = live_snapshot
        .stage_hunk(live_hunk.header().id())
        .map_err(|error| error.to_string())?;
    tx.execute(repo, || doc_rev)
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Reverts the active visible hunk for `IndexVsWorktree` (worktree) or `HeadVsIndex` (unstage).
pub(super) fn execute_revert_hunk(
    repo: &GitCliRepo,
    doc: &DiffDocument,
    active_hunk_id: Option<HunkId>,
) -> Result<WorktreePublishOutcome, String> {
    match doc.mode() {
        DiffCompareMode::IndexVsWorktree => {
            revert_worktree_hunk_with_hooks(repo, doc, active_hunk_id, || {}, || {})
        }
        DiffCompareMode::HeadVsIndex => {
            unstage_index_hunk(repo, doc, active_hunk_id)?;
            Ok(WorktreePublishOutcome::Published)
        }
        other => Err(DiffEngineError::RevertForbiddenForMode {
            mode: other.label().to_owned(),
        }
        .to_string()),
    }
}

/// Executes a race-free worktree hunk revert with a hook between snapshot capture and swap.
#[cfg(test)]
pub(super) fn revert_worktree_hunk_with_hook(
    repo: &GitCliRepo,
    doc: &DiffDocument,
    active_hunk_id: Option<HunkId>,
    before_publish: impl FnOnce(),
) -> Result<WorktreePublishOutcome, String> {
    revert_worktree_hunk_with_hooks(repo, doc, active_hunk_id, before_publish, || {})
}

/// Executes a race-free worktree hunk revert with hooks before swap and before final publish.
pub(super) fn revert_worktree_hunk_with_hooks(
    repo: &GitCliRepo,
    doc: &DiffDocument,
    active_hunk_id: Option<HunkId>,
    before_swap: impl FnOnce(),
    before_final_publish: impl FnOnce(),
) -> Result<WorktreePublishOutcome, String> {
    let expected_hunk = resolve_visible_hunk(doc, active_hunk_id, "revert")?;
    let path = normalize_worktree_path(doc.path())?;
    let target = repo.worktree_dir().join(&path);
    let (snapshot, raw_bytes) = capture_worktree_snapshot(&target)?;
    let worktree_text = decode_exact_text(&raw_bytes)?;
    let doc_rev = doc.exact_snapshot().document_revision();
    let live_snapshot = repo
        .diff_worktree(&path, &worktree_text, doc_rev)
        .map_err(|error| error.to_string())?;
    let live_hunk = find_matching_live_hunk(live_snapshot.snapshot().hunks(), expected_hunk)?;
    let live_identity = live_snapshot
        .identity_for_hunk(live_hunk.header().id())
        .map_err(|error| error.to_string())?;
    let live_repo_rev = live_identity.repository_revision();
    let restored = revert_hunk(
        live_hunk,
        &worktree_text,
        live_repo_rev,
        live_repo_rev,
        doc_rev,
        doc_rev,
        false,
    )
    .map_err(|error| error.to_string())?;
    let remove_if_empty = restored.is_empty() && live_identity.staged_blob().is_none();
    before_swap();
    publish_worktree_atomic(
        &target,
        repo.git_dir(),
        &snapshot,
        restored.as_bytes(),
        remove_if_empty,
        before_final_publish,
    )
}

fn unstage_index_hunk(
    repo: &GitCliRepo,
    doc: &DiffDocument,
    active_hunk_id: Option<HunkId>,
) -> Result<(), String> {
    let expected_hunk = resolve_visible_hunk(doc, active_hunk_id, "unstage")?;
    let path = normalize_worktree_path(doc.path())?;
    let doc_rev: DocumentRevision = doc.exact_snapshot().document_revision();
    let live_snapshot = repo
        .diff_staged(&path, doc_rev)
        .map_err(|error| error.to_string())?;
    let live_hunk = find_matching_live_hunk(live_snapshot.snapshot().hunks(), expected_hunk)?;
    let tx = live_snapshot
        .unstage_hunk(live_hunk.header().id())
        .map_err(|error| error.to_string())?;
    tx.execute(repo, || doc_rev)
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Strictly resolves `active_hunk_id` against currently visible hunks (never hidden fallbacks).
fn resolve_visible_hunk<'a>(
    doc: &'a DiffDocument,
    active_hunk_id: Option<HunkId>,
    action: &str,
) -> Result<&'a DiffHunk, String> {
    let Some(hunk_id) = active_hunk_id else {
        return Err(format!("no visible hunk to {action}"));
    };
    if doc.visible_hunk_row_position(hunk_id).is_none() {
        return Err(format!(
            "active hunk is hidden under the current diff filter; no visible hunk to {action}"
        ));
    }
    doc.exact_snapshot()
        .hunk(hunk_id)
        .ok_or_else(|| "active hunk is stale; refresh the diff and try again".to_owned())
}

/// Rejects stale UI hunks if the live file or index diverged since the diff was opened.
fn find_matching_live_hunk<'a>(
    live_hunks: &'a [DiffHunk],
    expected: &DiffHunk,
) -> Result<&'a DiffHunk, String> {
    live_hunks
        .iter()
        .find(|candidate| {
            let a = candidate.header();
            let b = expected.header();
            a.old_start() == b.old_start()
                && a.old_lines() == b.old_lines()
                && a.new_start() == b.new_start()
                && a.new_lines() == b.new_lines()
                && candidate.rows() == expected.rows()
        })
        .ok_or_else(|| "active hunk is stale; refresh the diff and try again".to_owned())
}

fn normalize_worktree_path(raw: &str) -> Result<String, String> {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./");
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.split('/').any(|seg| seg == "..") {
        return Err("invalid repository-relative diff path".to_owned());
    }
    Ok(trimmed.to_owned())
}

fn decode_exact_text(bytes: &[u8]) -> Result<String, String> {
    if bytes.contains(&0) {
        return Err(
            "binary file cannot be staged or reverted via text hunk transactions".to_owned(),
        );
    }
    std::str::from_utf8(bytes)
        .map(ToOwned::to_owned)
        .map_err(|_| "non-UTF-8 file cannot be patched via text hunk transactions".to_owned())
}

fn read_worktree_text_exact(repo: &GitCliRepo, rel_path: &str) -> Result<String, String> {
    let full = repo.worktree_dir().join(rel_path);
    match open_for_verified_read(&full) {
        Ok(mut file) => {
            let (_id, bytes, _perms) = read_handle_exact_with_identity(&mut file)?;
            decode_exact_text(&bytes)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("failed to read worktree file: {error}")),
    }
}

/// Stages the active diff hunk, refreshes Git state and gutter cache, and pushes a toast.
pub(crate) fn reduce_diff_stage_active_hunk(
    state: &mut crate::workbench_app::messages::WorkbenchState,
) -> Result<(), String> {
    reduce_diff_stage_target(state, None, true)
}

/// Stages (`IndexVsWorktree`) or unstages (`HeadVsIndex`) the targeted diff hunk and toasts.
pub(crate) fn reduce_diff_stage_hunk(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    hunk_id: HunkId,
) -> Result<(), String> {
    reduce_diff_stage_target(state, Some(hunk_id), false)
}

fn reduce_diff_stage_target(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    target_hunk_id: Option<HunkId>,
    require_stage_only: bool,
) -> Result<(), String> {
    use kode_core::i18n::ArgValue;
    use crate::workbench_app::services::notifications::ToastSeverity;

    let mut path = String::new();
    let mut is_unstage = false;
    let res = state
        .controller
        .try_borrow_mut()
        .map_err(|_| crate::workbench_app::i18n::tr("dialog-lsp-controller-busy"))
        .and_then(|mut c| {
            if let Some((p, mode)) = c.git_log().active_diff_target() {
                path = p;
                is_unstage = matches!(mode, DiffCompareMode::HeadVsIndex);
            }
            if require_stage_only {
                c.git_log().validate_stage_active_hunk()?;
            }
            c.stage_diff_hunk(target_hunk_id)
        });
    match res {
        Ok(()) => {
            invalidate_gutter_diff_cache(state);
            let key = if is_unstage {
                "git-diff-hunk-unstaged"
            } else {
                "git-diff-hunk-staged"
            };
            let msg = crate::workbench_app::i18n::tr_args(key, &[("path", ArgValue::Str(&path))]);
            push_hunk_toast(state, ToastSeverity::Success, &msg);
            Ok(())
        }
        Err(err) => {
            push_hunk_toast(state, ToastSeverity::Error, &err);
            Err(err)
        }
    }
}

/// Reverts (or unstages in `HeadVsIndex`) the active diff hunk, refreshes state, and pushes a toast.
pub(crate) fn reduce_diff_revert_active_hunk(
    state: &mut crate::workbench_app::messages::WorkbenchState,
) -> Result<(), String> {
    reduce_diff_revert_target(state, None)
}

/// Reverts (or unstages in `HeadVsIndex`) the targeted diff hunk by `HunkId` and pushes a toast.
pub(crate) fn reduce_diff_revert_hunk(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    hunk_id: HunkId,
) -> Result<(), String> {
    reduce_diff_revert_target(state, Some(hunk_id))
}

fn reduce_diff_revert_target(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    target_hunk_id: Option<HunkId>,
) -> Result<(), String> {
    use kode_core::i18n::ArgValue;
    use crate::workbench_app::services::notifications::ToastSeverity;

    let mut path = String::new();
    let mut is_unstage = false;
    let res = state
        .controller
        .try_borrow_mut()
        .map_err(|_| crate::workbench_app::i18n::tr("dialog-lsp-controller-busy"))
        .and_then(|mut c| {
            if let Some((p, mode)) = c.git_log().active_diff_target() {
                path = p;
                is_unstage = matches!(mode, DiffCompareMode::HeadVsIndex);
            }
            c.revert_diff_hunk(target_hunk_id)
        });
    match res {
        Ok(Some(warning)) => {
            invalidate_gutter_diff_cache(state);
            push_hunk_toast(state, ToastSeverity::Warning, &warning);
            Ok(())
        }
        Ok(None) => {
            invalidate_gutter_diff_cache(state);
            let key = if is_unstage {
                "git-diff-hunk-unstaged"
            } else {
                "git-diff-hunk-reverted"
            };
            let msg = crate::workbench_app::i18n::tr_args(key, &[("path", ArgValue::Str(&path))]);
            push_hunk_toast(state, ToastSeverity::Success, &msg);
            Ok(())
        }
        Err(err) => {
            push_hunk_toast(state, ToastSeverity::Error, &err);
            Err(err)
        }
    }
}

fn invalidate_gutter_diff_cache(state: &mut crate::workbench_app::messages::WorkbenchState) {
    state.shell.w6.git_gutter = None;
    state.shell.w6.git_gutter_path = None;
}

fn push_hunk_toast(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    severity: crate::workbench_app::services::notifications::ToastSeverity,
    msg: &str,
) {
    state.shell.notifications.push_bridged_notice(
        severity,
        msg,
        "Git",
        crate::workbench_app::messages::feedback::current_epoch_ms(),
    );
    state.shell.notice = Some(msg.to_owned());
}
