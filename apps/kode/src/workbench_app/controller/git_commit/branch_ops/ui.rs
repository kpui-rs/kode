// @author kongweiguang

//! Presentation state for tracked branch operations, smart-checkout prompts, and errors.

use super::types::{BranchOpResultRecord, BranchOpSnapshot, BranchRetry, PushPlan};

/// User-facing pre-checkout safety prompt choices and details.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CheckoutPromptUi {
    pub(crate) target_ref: String,
    pub(crate) target_name: String,
    pub(crate) would_overwrite: Vec<String>,
    pub(crate) dirty_buffers: Vec<String>,
    pub(crate) git_detail: String,
    pub(crate) can_stash: bool,
    pub(crate) remote_tracking: bool,
}

/// Last branch operation error with an optional retry descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BranchFlowErrorUi {
    pub(crate) message: String,
    pub(crate) retry: Option<BranchRetry>,
}

/// Active inline dialog form rendered inside the topbar Branch popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BranchInlineForm {
    /// Inline `git checkout <ref>` form for tags, branches, or commit OIDs.
    CheckoutTag {
        input: String,
        error: Option<String>,
    },
    /// Inline `git worktree add <path> <branch>` form targeting the active sub-repo.
    NewWorktree {
        branch: String,
        path: String,
        focus_path: bool,
        path_edited: bool,
        create_branch: bool,
        error: Option<String>,
    },
    /// Inline `git branch -m <old> <new>` form renaming a local branch.
    RenameBranch {
        full_ref: String,
        old_name: String,
        new_name: String,
        error: Option<String>,
    },
}

/// Shell-owned branch workflow presentation state rendered by the Branch and Push popups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BranchFlowUi {
    pub(crate) active: Option<BranchOpSnapshot>,
    pub(crate) list_refreshing: bool,
    pub(crate) prompt: Option<CheckoutPromptUi>,
    pub(crate) error: Option<BranchFlowErrorUi>,
    pub(crate) push_plan: Option<PushPlan>,
    pub(crate) pending_after_commit: Option<String>,
    pub(crate) last_op: Option<BranchOpResultRecord>,
    pub(crate) inline_form: Option<BranchInlineForm>,
    pub(crate) selected_row: Option<usize>,
    pub(crate) w23: super::w23_safety::W23GitSafetyUi,
}

impl BranchFlowUi {
    /// Returns `true` when a tracked mutating or network branch operation is in flight.
    pub(crate) const fn is_busy(&self) -> bool {
        self.active.is_some()
    }

    /// Clears the pending prompt and error without touching an in-flight operation.
    pub(crate) fn clear_prompt_and_error(&mut self) {
        self.prompt = None;
        self.error = None;
    }

    /// Clears any open Wave 22 inline form and resets transient keyboard selection state.
    pub(crate) fn reset_popup_nav(&mut self) {
        self.inline_form = None;
        self.selected_row = None;
    }
}
