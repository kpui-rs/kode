// @author kongweiguang

//! Controller operations for tri-state staging, oid-bound commit/push, updates, and branches.

pub(crate) mod branch_ops;
pub(crate) mod quick_ops;
mod reduce;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod w9_tests;

use kode_buffer::SaveOutcome;
use kode_core::i18n::ArgValue;
use kode_git::{
    CommitMode, GitObjectId, PushOutcome, StageCheckState, UpdateOutcome, checkout_branch,
    commit_checked_with_hooks, create_branch, push_commit_oid, resolve_default_push_target,
    stage_folder, stage_whole_files, unstage_folder, unstage_whole_files, update_project,
};

pub(crate) use self::reduce::reduce_git_commit_message;
use super::KodeWorkbench;
use crate::workbench_app::i18n::{tr, tr_args};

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
        let repo = self.git.repo().ok_or_else(|| tr("git-repo-unavailable"))?;
        stage_whole_files(repo, &[relative_path])
            .map_err(|error| format!("stage failed: {error}"))?;
        self.refresh_git_state();
        Ok(())
    }

    /// Unstages one literal file path without altering worktree bytes.
    pub(crate) fn unstage_file(&mut self, relative_path: &str) -> Result<(), String> {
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

    /// Toggles staging across all non-conflict descendants of `folder` (including collapsed ones).
    pub(crate) fn toggle_stage_folder(&mut self, folder: &str) -> Result<(), String> {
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
            stage_folder(repo, folder, &entries)
        };
        result.map_err(|error| format!("folder stage update failed: {error}"))?;
        self.refresh_git_state();
        Ok(())
    }

    /// Commits against the reviewed UI preflight snapshot and optionally pushes to its pre-captured target.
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
        let repo = self.git.repo().ok_or_else(|| tr("git-repo-unavailable"))?;
        // Capture intended remote/branch BEFORE running `git commit` so post-commit drift cannot retarget push.
        let planned_push_target =
            (push_mode == CommitPushMode::CommitAndPush).then(|| resolve_default_push_target(repo));
        let mode = if amend { CommitMode::Amend } else { CommitMode::Create };
        let committed = match commit_checked_with_hooks(
            repo,
            &reviewed,
            message,
            mode,
            self.git_allow_repository_hooks(),
        ) {
            Ok(result) => result,
            Err(error) => {
                self.refresh_git_state();
                return Err(format!("commit failed: {error}"));
            }
        };
        let oid = committed.oid().clone();
        if !committed.auto_push_allowed() {
            let warning = committed
                .warning()
                .unwrap_or("commit state drifted during commit; auto-push paused for review")
                .to_owned();
            self.refresh_git_state();
            return Ok(CommitExecution::HookModified { oid, warning });
        }
        let Some(target_result) = planned_push_target else {
            self.refresh_git_state();
            return Ok(CommitExecution::Committed { oid, pushed: false });
        };
        let execution = self.push_after_commit(&oid, target_result);
        self.refresh_git_state();
        Ok(execution)
    }

    /// Attempts an oid-bound push right after a clean verified commit using the pre-captured target.
    fn push_after_commit(
        &self,
        oid: &GitObjectId,
        target_result: Result<(String, String), kode_git::GitError>,
    ) -> CommitExecution {
        let Some(repo) = self.git.repo() else {
            return CommitExecution::CommittedPushPending {
                oid: oid.clone(),
                remote: "origin".to_owned(),
                branch: self.git.branch().to_owned(),
                reason: tr("git-repo-unavailable"),
                rejected: false,
            };
        };
        let (remote, branch) = match target_result {
            Ok(target) => target,
            Err(error) => {
                return CommitExecution::CommittedPushPending {
                    oid: oid.clone(),
                    remote: "origin".to_owned(),
                    branch: self.git.branch().to_owned(),
                    reason: error.to_string(),
                    rejected: false,
                };
            }
        };
        match push_commit_oid(repo, oid, &remote, &branch) {
            Ok(PushOutcome::Pushed { .. }) => CommitExecution::Committed {
                oid: oid.clone(),
                pushed: true,
            },
            Ok(PushOutcome::Rejected { reason, .. }) => CommitExecution::CommittedPushPending {
                oid: oid.clone(),
                remote,
                branch,
                reason,
                rejected: true,
            },
            Ok(PushOutcome::Failed { reason, .. }) => CommitExecution::CommittedPushPending {
                oid: oid.clone(),
                remote,
                branch,
                reason,
                rejected: false,
            },
            Err(error) => CommitExecution::CommittedPushPending {
                oid: oid.clone(),
                remote,
                branch,
                reason: error.to_string(),
                rejected: false,
            },
            _ => CommitExecution::CommittedPushPending {
                oid: oid.clone(),
                remote,
                branch,
                reason: "push returned an unknown outcome".to_owned(),
                rejected: false,
            },
        }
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

    /// Runs `git pull --ff-only` and refreshes live Git projections.
    pub(crate) fn update_project_ff_only(&mut self) -> Result<UpdateOutcome, String> {
        let repo = self.git.repo().ok_or_else(|| tr("git-repo-unavailable"))?;
        let outcome = update_project(repo).map_err(|error| format!("update failed: {error}"))?;
        self.refresh_git_state();
        Ok(outcome)
    }

    /// Creates a new local branch at `start_point` (or `HEAD`) and optionally checks it out.
    pub(crate) fn create_branch_at(
        &mut self,
        name: &str,
        start_point: Option<&str>,
        checkout: bool,
    ) -> Result<String, String> {
        let repo = self.git.repo().ok_or_else(|| tr("git-repo-unavailable"))?;
        create_branch(repo, name, start_point, checkout)
            .map_err(|error| format!("create branch failed: {error}"))?;
        self.refresh_git_state();
        Ok(name.trim().to_owned())
    }

    /// Switches to `target` branch (full ref preferred), refusing stale or ambiguous targets.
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
        checkout_branch(repo, &resolved_target)
            .map_err(|error| format!("checkout failed: {error}"))?;
        self.refresh_git_state();
        Ok(self.git.branch().to_owned())
    }

    /// Ensures the branch picker has a live local/remote inventory before it is emitted.
    pub(crate) fn ensure_branch_inventory_loaded(&mut self) {
        self.git.ensure_commit_metadata_loaded();
        if self.git.repo().is_some()
            && self.git.branches().local().is_empty()
            && self.git.branches().remote().is_empty()
        {
            self.git.refresh_commit_metadata();
        }
    }

    /// Refreshes status and commit metadata once without redundant double refreshes.
    pub(crate) fn refresh_git_state(&mut self) {
        if self.registry.active_document_id().is_some() {
            self.refresh_git_boundary();
        } else {
            let _ = self.git.refresh();
        }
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
