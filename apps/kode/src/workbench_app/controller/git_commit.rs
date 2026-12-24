// @author kongweiguang

//! Controller operations for tri-state staging, oid-bound commit/push, updates, and branches.

mod reduce;

use kode_git::{
    GitObjectId, PushOutcome, StageCheckState, UpdateOutcome, capture_commit_preflight,
    checkout_branch, commit_checked, create_branch, push_commit_oid, resolve_default_push_target,
    stage_folder, stage_whole_files, unstage_folder, unstage_whole_files, update_project,
};

pub(crate) use self::reduce::reduce_git_commit_message;
use super::KodeWorkbench;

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
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        stage_whole_files(repo, &[relative_path])
            .map_err(|error| format!("stage failed: {error}"))?;
        self.refresh_git_state();
        Ok(())
    }

    /// Unstages one literal file path without altering worktree bytes.
    pub(crate) fn unstage_file(&mut self, relative_path: &str) -> Result<(), String> {
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        unstage_whole_files(repo, &[relative_path])
            .map_err(|error| format!("unstage failed: {error}"))?;
        self.refresh_git_state();
        Ok(())
    }

    /// Saves the open dirty buffer matching `relative_path` and stages the resulting disk bytes.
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
        }
        self.stage_file_disk(relative_path)
    }

    /// Toggles staging across all non-conflict descendants of `folder` (including collapsed ones).
    pub(crate) fn toggle_stage_folder(&mut self, folder: &str) -> Result<(), String> {
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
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

    /// Captures preflight state, executes a checked commit, and optionally pushes that exact OID.
    pub(crate) fn commit_and_optionally_push(
        &mut self,
        message: &str,
        amend: bool,
        push_mode: CommitPushMode,
    ) -> Result<CommitExecution, String> {
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        let preflight = capture_commit_preflight(repo)
            .map_err(|error| format!("commit preflight failed: {error}"))?;
        let committed = commit_checked(repo, &preflight, message, amend)
            .map_err(|error| format!("commit failed: {error}"))?;
        if committed.tree_modified_by_hook() {
            let warning = committed
                .warning()
                .unwrap_or("commit tree was modified by a hook; auto-push paused")
                .to_owned();
            let oid = committed.oid().clone();
            self.refresh_git_state();
            return Ok(CommitExecution::HookModified { oid, warning });
        }
        let oid = committed.oid().clone();
        if push_mode == CommitPushMode::CommitOnly {
            self.refresh_git_state();
            return Ok(CommitExecution::Committed { oid, pushed: false });
        }
        let execution = self.push_after_commit(&oid);
        self.refresh_git_state();
        Ok(execution)
    }

    /// Attempts an oid-bound push right after a clean verified commit.
    fn push_after_commit(&self, oid: &GitObjectId) -> CommitExecution {
        let Some(repo) = self.git.repo() else {
            return CommitExecution::CommittedPushPending {
                oid: oid.clone(),
                remote: "origin".to_owned(),
                branch: self.git.branch().to_owned(),
                reason: "Git repository is unavailable".to_owned(),
                rejected: false,
            };
        };
        let (remote, branch) = match resolve_default_push_target(repo) {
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
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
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
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        let oid = repo
            .status()
            .map_err(|error| format!("Git status failed: {error}"))?
            .branch()
            .head_oid()
            .cloned()
            .ok_or_else(|| "cannot push an unborn branch".to_owned())?;
        let (remote, branch) = resolve_default_push_target(repo)
            .map_err(|error| format!("cannot resolve push target: {error}"))?;
        let outcome = push_commit_oid(repo, &oid, &remote, &branch)
            .map_err(|error| format!("push failed: {error}"))?;
        self.refresh_git_state();
        Ok(outcome)
    }

    /// Runs `git pull --ff-only` and refreshes live Git projections.
    pub(crate) fn update_project_ff_only(&mut self) -> Result<UpdateOutcome, String> {
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        let outcome = update_project(repo).map_err(|error| format!("update failed: {error}"))?;
        self.refresh_git_state();
        Ok(outcome)
    }

    /// Creates a new local branch and optionally checks it out.
    pub(crate) fn create_branch_named(
        &mut self,
        name: &str,
        checkout: bool,
    ) -> Result<String, String> {
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        create_branch(repo, name, None, checkout)
            .map_err(|error| format!("create branch failed: {error}"))?;
        self.refresh_git_state();
        Ok(name.trim().to_owned())
    }

    /// Switches to `target` branch, refusing cleanly on active ops or worktree occupation.
    pub(crate) fn checkout_branch_named(&mut self, target: &str) -> Result<String, String> {
        let repo = self
            .git
            .repo()
            .ok_or_else(|| "Git repository is unavailable".to_owned())?;
        checkout_branch(repo, target).map_err(|error| format!("checkout failed: {error}"))?;
        self.refresh_git_state();
        Ok(target.trim().to_owned())
    }

    /// Refreshes both short status and full tri-state commit/branch metadata.
    pub(crate) fn refresh_git_state(&mut self) {
        let _ = self.git.refresh();
        self.refresh_git_boundary();
    }
}
