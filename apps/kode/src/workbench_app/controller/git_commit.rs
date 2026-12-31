// @author kongweiguang

//! Controller operations for tri-state staging, oid-bound commit/push, updates, and branches.

pub(crate) mod apply;
pub(crate) mod branch_ops;
pub(crate) mod conflict;
mod commit_worker;
pub(crate) mod pre_commit;
pub(crate) mod quick_ops;
mod reduce;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod commit_tests;

pub(crate) use self::branch_ops::BranchFlowUi;
use self::commit_worker::{execute_commit_against, to_job_result};
pub(crate) use self::reduce::reduce_git_commit_message;
use super::KodeWorkbench;
use crate::workbench_app::git::CommitJobOutcome;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchState;

/// Applies completed background commit and branch work to shell state on the UI thread.
pub(crate) fn apply_pending_commit(state: &mut WorkbenchState) -> bool {
    let multi_changed = super::git_multi_repo::sync_git_multi_ui(state);
    let branch_changed = branch_ops::apply_pending_branch_flow(state);
    let commit_changed = apply::apply_pending_commit(state);
    let resumed = branch_ops::resume_checkout_after_commit(state);
    multi_changed || branch_changed || commit_changed || resumed
}

use kode_buffer::SaveOutcome;
use kode_core::i18n::ArgValue;
use kode_git::{
    CommitMode, GitObjectId, PushOutcome, StageCheckState, push_commit_oid,
    resolve_default_push_target, stage_folder, stage_whole_files, unstage_folder,
    unstage_whole_files,
};

/// Whether a verified commit should immediately attempt an oid-bound push.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommitPushMode {
    CommitOnly,
    CommitAndPush,
}

/// Result of attempting a verified commit with optional oid-bound push.
pub(crate) enum CommitExecution {
    /// Commit succeeded cleanly without hook tampering (and push was not requested or succeeded).
    Committed { oid: GitObjectId, pushed: bool },
    /// Commit succeeded, but a hook modified the committed tree so auto-push was paused.
    HookModified { oid: GitObjectId, warning: String },
    /// Commit succeeded, but pushing that exact OID failed or was rejected (retryable).
    CommittedPushPending {
        oid: GitObjectId,
        remote: String,
        branch: String,
        reason: String,
        rejected: bool,
    },
}

impl KodeWorkbench {
    /// Returns whether an open editor buffer for `relative_path` currently has unsaved edits.
    pub(crate) fn is_open_file_dirty(&self, relative_path: &str) -> bool {
        let normalized = relative_path.replace('\\', "/");
        self.registry.documents().any(|doc| {
            doc.buffer().is_dirty() && doc.display_path().replace('\\', "/") == normalized
        })
    }

    /// Returns the tri-state of a single changed path from the live commit projection.
    pub(crate) fn stage_state_for(&self, relative_path: &str) -> Option<StageCheckState> {
        let normalized = relative_path.replace('\\', "/");
        self.git
            .commit_entries()
            .iter()
            .find(|entry| entry.path() == normalized)
            .map(kode_git::ChangeTreeEntry::stage_state)
    }

    /// Stages one literal file path from disk without modifying open editor buffers.
    pub(crate) fn stage_file_disk(&mut self, relative_path: &str) -> Result<(), String> {
        self.ensure_preflight_fresh()?;
        let repo = self.git.repo().ok_or_else(|| tr("git-repo-unavailable"))?;
        stage_whole_files(repo, &[relative_path])
            .map_err(|error| format!("stage failed: {error}"))?;
        self.refresh_git_state();
        Ok(())
    }

    /// Unstages one literal file path without altering worktree bytes.
    pub(crate) fn unstage_file(&mut self, relative_path: &str) -> Result<(), String> {
        self.ensure_preflight_fresh()?;
        let repo = self.git.repo().ok_or_else(|| tr("git-repo-unavailable"))?;
        unstage_whole_files(repo, &[relative_path])
            .map_err(|error| format!("unstage failed: {error}"))?;
        self.refresh_git_state();
        Ok(())
    }

    /// Saves the open dirty buffer matching `relative_path` and stages only on confirmed commit.
    pub(crate) fn save_and_stage_file(&mut self, relative_path: &str) -> Result<(), String> {
        let normalized = relative_path.replace('\\', "/");
        let target_doc = self
            .registry
            .documents()
            .find(|doc| doc.display_path().replace('\\', "/") == normalized)
            .map(|doc| (doc.document_id(), doc.resource_id()));
        if let Some((doc_id, res_id)) = target_doc {
            let outcome = {
                let tab = self
                    .registry
                    .document_mut(doc_id)
                    .ok_or_else(|| "open document is unavailable".to_owned())?;
                tab.buffer_mut()
                    .save()
                    .map_err(|error| format!("save before stage failed: {error}"))?
            };
            self.record_save_outcome(doc_id, res_id, &outcome);
            ensure_save_outcome_stageable(&outcome)?;
        }
        self.stage_file_disk(relative_path)
    }

    /// Toggles staging across all non-conflict descendants of `folder` without clobbering partial staging.
    pub(crate) fn toggle_stage_folder(&mut self, folder: &str) -> Result<(), String> {
        self.ensure_preflight_fresh()?;
        let repo = self.git.repo().ok_or_else(|| tr("git-repo-unavailable"))?;
        let entries = self.git.commit_entries().to_vec();
        let current = self
            .git
            .folder_summaries()
            .get(folder)
            .copied()
            .map(kode_git::FolderStateSummary::state)
            .unwrap_or(StageCheckState::Unstaged);
        let result = if current == StageCheckState::FullyStaged {
            unstage_folder(repo, folder, &entries)
        } else {
            // Never silently stage over existing partial hunk/line selections in this folder.
            let prefix = if folder.trim_matches('/').is_empty() {
                String::new()
            } else {
                format!("{}/", folder.trim_matches('/'))
            };
            let has_partial = entries.iter().any(|entry| {
                (prefix.is_empty() || entry.path().starts_with(&prefix))
                    && entry.stage_state() == StageCheckState::PartiallyStaged
            });
            let safe_entries: Vec<kode_git::ChangeTreeEntry> = entries
                .into_iter()
                .filter(|entry| entry.stage_state() != StageCheckState::PartiallyStaged)
                .collect();
            let count = stage_folder(repo, folder, &safe_entries);
            match count {
                Ok(0) if has_partial => {
                    return Err(
                        "folder contains partially staged files; stage or unstage them explicitly"
                            .to_owned(),
                    );
                }
                other => other,
            }
        };
        result.map_err(|error| format!("folder stage update failed: {error}"))?;
        self.refresh_git_state();
        Ok(())
    }

    /// Commits against the reviewed UI preflight snapshot and optionally pushes to its pre-captured target.
    ///
    /// Synchronous variant retained for direct unit/integration coverage; the live Commit button uses
    /// `begin_commit_async` so the UI thread never waits on the Git subprocesses.
    pub(crate) fn commit_and_optionally_push(
        &mut self,
        message: &str,
        amend: bool,
        push_mode: CommitPushMode,
    ) -> Result<CommitExecution, String> {
        let Some(reviewed) = self.git.reviewed_preflight().cloned() else {
            self.refresh_git_state();
            return Err(
                "no reviewed commit snapshot is available; refresh and review before committing"
                    .to_owned(),
            );
        };
        if !amend && self.git.staged_entry_count() == 0 {
            // Accurate staged-count guard (E0-014): nothing staged cannot produce a commit, so
            // report the actionable error locally instead of spawning a doomed Git subprocess.
            self.refresh_git_state();
            return Err("no staged changes to commit".to_owned());
        }
        let branch = self.git.branch().to_owned();
        let allow_hooks = self.git_allow_repository_hooks();
        let mode = if amend {
            CommitMode::Amend
        } else {
            CommitMode::Create
        };
        let result = {
            let repo = self.git.repo().ok_or_else(|| tr("git-repo-unavailable"))?;
            execute_commit_against(
                repo,
                &reviewed,
                message,
                mode,
                push_mode,
                allow_hooks,
                &branch,
            )
        };
        self.refresh_git_state();
        result
    }

    /// Starts the full verified commit (+ optional oid-bound push) on a background worker.
    ///
    /// Re-verifies index/status against the reviewed snapshot off the UI thread (E0-014) so the
    /// 1501ms UI block disappears; the outcome is delivered through `poll_commit_completion`.
    pub(crate) fn begin_commit_async(
        &mut self,
        message: String,
        amend: bool,
        push_mode: CommitPushMode,
    ) -> Result<(), String> {
        let Some(reviewed) = self.git.reviewed_preflight().cloned() else {
            self.refresh_git_state();
            return Err(
                "no reviewed commit snapshot is available; refresh and review before committing"
                    .to_owned(),
            );
        };
        if message.trim().is_empty() {
            return Err("commit message cannot be empty".to_owned());
        }
        if !amend && self.git.staged_entry_count() == 0 {
            self.refresh_git_state();
            return Err("no staged changes to commit".to_owned());
        }
        if self
            .git
            .commit_entries()
            .iter()
            .any(|entry| entry.stage_state() == StageCheckState::Conflict)
        {
            return Err("resolve merge conflicts before committing".to_owned());
        }
        let root = {
            let repo = self.git.repo().ok_or_else(|| tr("git-repo-unavailable"))?;
            repo.worktree_dir().to_path_buf()
        };
        let branch = self.git.branch().to_owned();
        let allow_hooks = self.git_allow_repository_hooks;
        let wake = self.wake.clone();
        let job_message = message.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("kode-git-commit".to_owned())
            .spawn(move || {
                let outcome = (|| -> Result<CommitExecution, String> {
                    let repo = kode_git::GitCliRepo::open(&root)
                        .map_err(|err| format!("Git repository open failed: {err}"))?;
                    let mode = if amend {
                        CommitMode::Amend
                    } else {
                        CommitMode::Create
                    };
                    execute_commit_against(
                        &repo,
                        &reviewed,
                        &message,
                        mode,
                        push_mode,
                        allow_hooks,
                        &branch,
                    )
                })();
                let payload = CommitJobOutcome {
                    message: job_message,
                    result: outcome.map(to_job_result),
                };
                let _ = tx.send(payload);
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }
            })
            .map_err(|err| format!("failed to spawn commit worker: {err}"))?;
        self.git.install_commit_job(rx);
        Ok(())
    }

    /// Non-blockingly drains a completed background commit and re-syncs the Git projection.
    pub(crate) fn poll_commit_completion(&mut self) -> Option<CommitJobOutcome> {
        if !self.git.is_committing() {
            return None;
        }
        let outcome = self.git.poll_commit_job();
        if let Some(job) = outcome.as_ref() {
            let succeeded = job.result.is_ok();
            self.git_log_mut().note_commit_outcome(succeeded);
            self.git_refresh_dirty = true;
            if succeeded {
                let committed_root = self
                    .git
                    .repo()
                    .map(|repo| repo.worktree_dir().to_path_buf());
                self.refresh_git_state();
                self.git_log_mut()
                    .refresh_after_commit_async(committed_root.as_deref());
            }
            if self.git.has_repo() {
                let wake = self.wake.clone();
                let _ = self.git.request_async_refresh(move || {
                    if let Some(handle) = wake.as_ref() {
                        handle.notify();
                    }
                });
            }
        }
        outcome
    }

    /// Retries pushing the exact already-created commit OID without creating another commit.
    pub(crate) fn retry_push_oid(
        &mut self,
        oid_hex: &str,
        remote: &str,
        branch: &str,
    ) -> Result<PushOutcome, String> {
        let repo = self.git.repo().ok_or_else(|| tr("git-repo-unavailable"))?;
        let oid = repo
            .status()
            .ok()
            .and_then(|s| s.branch().head_oid().cloned())
            .filter(|head| head.as_str() == oid_hex)
            .ok_or_else(|| format!("commit {oid_hex} is not the current HEAD commit"))?;
        let outcome = push_commit_oid(repo, &oid, remote, branch)
            .map_err(|error| format!("push retry failed: {error}"))?;
        self.refresh_git_state();
        Ok(outcome)
    }

    /// Pushes the current `HEAD` commit OID to the resolved default remote/branch.
    pub(crate) fn push_head_oid(&mut self) -> Result<PushOutcome, String> {
        let repo = self.git.repo().ok_or_else(|| tr("git-repo-unavailable"))?;
        let oid = repo
            .status()
            .map_err(|error| {
                let msg = error.to_string();
                tr_args("git-err-status-failed", &[("err", ArgValue::Str(&msg))])
            })?
            .branch()
            .head_oid()
            .cloned()
            .ok_or_else(|| tr("git-err-unborn-push"))?;
        let (remote, branch) = resolve_default_push_target(repo).map_err(|error| {
            let msg = error.to_string();
            tr_args("git-err-push-target", &[("err", ArgValue::Str(&msg))])
        })?;
        let outcome = push_commit_oid(repo, &oid, &remote, &branch).map_err(|error| {
            let msg = error.to_string();
            tr_args("git-err-push-failed", &[("err", ArgValue::Str(&msg))])
        })?;
        self.refresh_git_state();
        Ok(outcome)
    }

    /// Switches to `target` branch (full ref preferred), refusing stale or ambiguous targets.
    #[cfg(test)]
    pub(crate) fn checkout_branch_named(&mut self, target: &str) -> Result<String, String> {
        let trimmed = target.trim();
        let resolved_target = if trimmed.starts_with("refs/") {
            trimmed.to_owned()
        } else {
            let matches: Vec<&str> = self
                .git
                .branches()
                .local()
                .iter()
                .chain(self.git.branches().remote().iter())
                .filter(|entry| entry.name() == trimmed)
                .map(kode_git::BranchEntry::full_ref)
                .collect();
            match matches.as_slice() {
                [single] => (*single).to_owned(),
                [] => trimmed.to_owned(),
                _ => {
                    return Err(format!(
                        "checkout failed: branch '{trimmed}' is ambiguous; refresh and select by full ref"
                    ));
                }
            }
        };
        let repo = self.git.repo().ok_or_else(|| tr("git-repo-unavailable"))?;
        kode_git::commit_flow::checkout_branch(repo, &resolved_target)
            .map_err(|error| format!("checkout failed: {error}"))?;
        self.refresh_git_state();
        Ok(self.git.branch().to_owned())
    }

    /// Triggers a single-flight non-blocking Git snapshot refresh on the background worker.
    pub(crate) fn request_git_async_refresh(&mut self) {
        if !self.git.has_repo() {
            return;
        }
        let wake = self.wake.clone();
        let _ = self.git.request_async_refresh(move || {
            if let Some(handle) = wake.as_ref() {
                handle.notify();
            }
        });
    }

    /// Ensures the branch picker shows cached branches immediately and refreshes in background.
    pub(crate) fn ensure_branch_inventory_loaded(&mut self) {
        if let Some(repo) = self.git.repo() {
            let root = repo.worktree_dir().to_path_buf();
            self.git_log_mut().begin_branch_list_refresh(root);
            self.request_git_async_refresh();
        } else {
            self.git.ensure_commit_metadata_loaded();
        }
    }

    /// Refreshes status and commit metadata once without redundant double refreshes.
    pub(crate) fn refresh_git_state(&mut self) {
        if self.registry.active_document_id().is_some() {
            self.refresh_git_boundary();
        } else {
            let _ = self.git.refresh();
        }
        let _ = self.sync_active_repo_multi_cache();
    }

    /// Mirrors live `GitPanel` staging state into `git_multi` for the active repository.
    ///
    /// Guards against overwriting a newly switched repository while its handle is still opening.
    pub(crate) fn sync_active_repo_multi_cache(&mut self) -> bool {
        if self.git_multi.open_rx.is_some() {
            return false;
        }
        let git_gen = self.git.git_gen();
        if self.git_multi.last_synced_git_gen == git_gen {
            return false;
        }
        let Some(repo) = self.git.repo() else {
            return false;
        };
        let active_root = self
            .git_multi
            .active_index
            .and_then(|i| self.git_multi.repos.get(i))
            .map(|r| r.dirs.worktree_root.as_path());
        if active_root != Some(repo.worktree_dir()) {
            return false;
        }
        let entries = self.git.commit_entries_arc();
        let folders = self.git.folder_summaries_arc();
        let branch = self.git.branch().to_owned();
        self.git_multi
            .sync_active_entry_cache(entries, folders, &branch, git_gen)
    }

    /// Returns local branch names after an on-demand picker refresh.
    #[cfg(test)]
    pub(crate) fn local_branch_names_for_test(&self) -> Vec<String> {
        self.git
            .branches()
            .local()
            .iter()
            .map(|branch| branch.name().to_owned())
            .collect()
    }
}

/// Ensures disk staging proceeds only after confirmed durable save publication.
fn ensure_save_outcome_stageable(outcome: &SaveOutcome) -> Result<(), String> {
    match outcome {
        SaveOutcome::Committed { .. } => Ok(()),
        SaveOutcome::Aborted { phase, error } => Err(format!(
            "save aborted at {phase:?} ({error}); file was not staged"
        )),
        SaveOutcome::CommittedRemapPending { .. } => {
            Err("save remap is pending; resolve before staging".to_owned())
        }
        SaveOutcome::CommittedDurabilityUncertain { .. } => {
            Err("save durability is uncertain; retry save before staging".to_owned())
        }
        SaveOutcome::RecoveryRequired { .. } => {
            Err("save requires recovery; file was not staged".to_owned())
        }
    }
}
