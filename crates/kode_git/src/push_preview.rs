// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-repo outgoing push preview model, `-u` upstream flags, and `Undo Last Commit` guard.

use crate::RepoId;

/// One outgoing commit summarized inside the `520x480` Multi-Repo Push Preview dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingCommitItem {
    pub oid: String,
    pub short_oid: String,
    pub subject: String,
    pub author: String,
    pub time_label: String,
}

/// Outgoing push preview state for one repository branch mapping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingRepoPreview {
    pub repo_id: RepoId,
    pub label: String,
    pub remote: String,
    pub local_branch: String,
    pub remote_branch: String,
    pub needs_set_upstream: bool,
    pub diverged: bool,
    pub force_with_lease: bool,
    pub skip: bool,
    pub commits: Vec<OutgoingCommitItem>,
}

/// Aggregate footer counters computed across all previews in the push dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PushPreviewSummary {
    pub total_commits: usize,
    pub selected_repos: usize,
    pub needs_upstream_count: usize,
    pub has_diverged: bool,
}

/// Validated CLI-intent plan emitted for one repository when confirming push.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushExecutionPlan {
    Skip,
    BlockedDiverged,
    Push {
        remote: String,
        refspec: String,
        set_upstream: bool,
        force_with_lease: bool,
    },
}

/// Computes footer totals across all outgoing repository previews.
#[must_use]
pub fn summarize_push_previews(previews: &[OutgoingRepoPreview]) -> PushPreviewSummary {
    let mut summary = PushPreviewSummary::default();
    for preview in previews {
        if preview.skip {
            continue;
        }
        summary.selected_repos += 1;
        summary.total_commits += preview.commits.len();
        if preview.needs_set_upstream {
            summary.needs_upstream_count += 1;
        }
        if preview.diverged {
            summary.has_diverged = true;
        }
    }
    summary
}

/// Resolves safe push execution arguments, forbidding silent force-push on diverged refs.
#[must_use]
pub fn plan_push_execution(preview: &OutgoingRepoPreview) -> PushExecutionPlan {
    if preview.skip {
        return PushExecutionPlan::Skip;
    }
    if preview.diverged && !preview.force_with_lease {
        return PushExecutionPlan::BlockedDiverged;
    }
    PushExecutionPlan::Push {
        remote: preview.remote.clone(),
        refspec: format!("{}:{}", preview.local_branch, preview.remote_branch),
        set_upstream: preview.needs_set_upstream,
        force_with_lease: preview.diverged && preview.force_with_lease,
    }
}

/// Guarded decision for the `Last: ... · Undo` bar above the Commit composer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoLastCommitPlan {
    /// Hide bar completely (unborn repository or HEAD already pushed to upstream).
    Hidden,
    /// Safe soft reset (`git reset --soft HEAD~1`) keeping any unrelated partial staging intact.
    SoftResetHeadParent { preserve_partial_staging: bool },
    /// Root commit has no parent: button disabled with explicit tooltip; optional confirmed delete.
    RootCommitDisabled { tooltip: &'static str },
}

/// Repository state inputs evaluated by `plan_undo_last_commit`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UndoCommitInputs {
    pub is_unborn: bool,
    pub has_parent: bool,
    pub ahead_of_upstream: u32,
    pub has_upstream: bool,
    pub has_partial_staging: bool,
}

/// Computes the exact safety guard for `Undo Last Commit`.
#[must_use]
pub const fn plan_undo_last_commit(inputs: UndoCommitInputs) -> UndoLastCommitPlan {
    if inputs.is_unborn {
        return UndoLastCommitPlan::Hidden;
    }
    if inputs.has_upstream && inputs.ahead_of_upstream == 0 {
        return UndoLastCommitPlan::Hidden;
    }
    if !inputs.has_parent {
        return UndoLastCommitPlan::RootCommitDisabled {
            tooltip: "Cannot soft-reset root commit — confirm `git update-ref -d HEAD` to return to unborn",
        };
    }
    UndoLastCommitPlan::SoftResetHeadParent {
        preserve_partial_staging: inputs.has_partial_staging,
    }
}
