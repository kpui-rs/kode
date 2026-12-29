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
}
