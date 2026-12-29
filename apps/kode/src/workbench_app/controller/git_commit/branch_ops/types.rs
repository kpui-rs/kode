// @author kongweiguang

//! Shared branch-operation contracts crossing the controller, async worker, and shell state.

use kode_git::OutgoingRepoPreview;

/// Kind of tracked branch operation displayed in progress and close negotiation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BranchOpKind {
    List,
    Checkout,
    StashSwitch,
    Create,
    Fetch,
    Update,
    PushPreview,
    Push,
}

impl BranchOpKind {
    /// Returns the localized action label used in progress and busy notices.
    pub(crate) fn label(self) -> String {
        crate::workbench_app::i18n::tr(match self {
            Self::List => "git-branch-section-local",
            Self::Checkout => "git-branch-switch",
            Self::StashSwitch => "git-branch-smart-stash",
            Self::Create => "git-branch-new",
            Self::Fetch => "git-branch-fetch",
            Self::Update => "git-branch-action-update",
            Self::PushPreview | Self::Push => "git-branch-push",
        })
    }
}

/// Lifecycle stage of one branch operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BranchOpStage {
    Queued,
    Checking,
    Running,
    AwaitingDecision,
    Completed,
    Failed,
    Cancelled,
}

impl BranchOpStage {}

/// Owned snapshot of the currently running branch operation for UI and close reporting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BranchOpSnapshot {
    pub(crate) id: u64,
    pub(crate) repo_root: String,
    pub(crate) kind: BranchOpKind,
    pub(crate) target: String,
    pub(crate) initial_stage: BranchOpStage,
    pub(crate) stage: BranchOpStage,
    pub(crate) cancellable: bool,
}

/// User-confirmed push target bound to an exact commit OID at preview time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PushConfirmRequest {
    pub(crate) expected_oid: String,
    pub(crate) remote: String,
    pub(crate) local_branch: String,
    pub(crate) remote_branch: String,
    pub(crate) set_upstream: bool,
}

/// Validated push preview plus its exact confirmation plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PushPlan {
    pub(crate) preview: OutgoingRepoPreview,
    pub(crate) confirm: PushConfirmRequest,
}

/// Work item submitted to the tracked background branch worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BranchOpRequest {
    Checkout {
        target: String,
        dirty_open: Vec<String>,
    },
    StashSwitch {
        target: String,
        stash_message: String,
    },
    Create {
        name: String,
        start_point: Option<String>,
        checkout: bool,
    },
    Fetch,
    Update,
    PushPreview,
    PushConfirm(PushConfirmRequest),
}

impl BranchOpRequest {
    /// Returns the operation kind for tracking and labels.
    pub(crate) const fn kind(&self) -> BranchOpKind {
        match self {
            Self::Checkout { .. } => BranchOpKind::Checkout,
            Self::StashSwitch { .. } => BranchOpKind::StashSwitch,
            Self::Create { .. } => BranchOpKind::Create,
            Self::Fetch => BranchOpKind::Fetch,
            Self::Update => BranchOpKind::Update,
            Self::PushPreview => BranchOpKind::PushPreview,
            Self::PushConfirm(_) => BranchOpKind::Push,
        }
    }

    /// Returns the human-readable target used in progress and close details.
    pub(crate) fn target_label(&self) -> String {
        match self {
            Self::Checkout { target, .. } | Self::StashSwitch { target, .. } => target.clone(),
            Self::Create { name, .. } => name.clone(),
            Self::Fetch => "fetch".to_owned(),
            Self::Update => "update".to_owned(),
            Self::PushPreview => "push preview".to_owned(),
            Self::PushConfirm(request) => format!(
                "{} -> {}/{}",
                request.local_branch, request.remote, request.remote_branch
            ),
        }
    }

    /// Returns a retry descriptor, except for read-only list/preview discovery.
    pub(crate) fn retry_descriptor(&self) -> Option<BranchRetry> {
        match self {
            Self::Checkout { target, .. } => Some(BranchRetry::Checkout {
                target: target.clone(),
            }),
            Self::StashSwitch {
                target,
                stash_message,
            } => Some(BranchRetry::StashSwitch {
                target: target.clone(),
                stash_message: stash_message.clone(),
            }),
            Self::Create {
                name,
                start_point,
                checkout,
            } => Some(BranchRetry::Create {
                name: name.clone(),
                start_point: start_point.clone(),
                checkout: *checkout,
            }),
            Self::Fetch => Some(BranchRetry::Fetch),
            Self::Update => Some(BranchRetry::Update),
            Self::PushPreview => Some(BranchRetry::PushPreview),
            Self::PushConfirm(request) => Some(BranchRetry::PushConfirm(request.clone())),
        }
    }
}

/// Retry descriptor preserved after a branch operation failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BranchRetry {
    Checkout {
        target: String,
    },
    StashSwitch {
        target: String,
        stash_message: String,
    },
    Create {
        name: String,
        start_point: Option<String>,
        checkout: bool,
    },
    Fetch,
    Update,
    PushPreview,
    PushConfirm(PushConfirmRequest),
}

impl BranchRetry {
    /// Rebuilds the operation request with fresh unsaved-buffer paths for checkout retries.
    pub(crate) fn to_request(&self, dirty_open: Vec<String>) -> BranchOpRequest {
        match self {
            Self::Checkout { target } => BranchOpRequest::Checkout {
                target: target.clone(),
                dirty_open,
            },
            Self::StashSwitch {
                target,
                stash_message,
            } => BranchOpRequest::StashSwitch {
                target: target.clone(),
                stash_message: stash_message.clone(),
            },
            Self::Create {
                name,
                start_point,
                checkout,
            } => BranchOpRequest::Create {
                name: name.clone(),
                start_point: start_point.clone(),
                checkout: *checkout,
            },
            Self::Fetch => BranchOpRequest::Fetch,
            Self::Update => BranchOpRequest::Update,
            Self::PushPreview => BranchOpRequest::PushPreview,
            Self::PushConfirm(request) => BranchOpRequest::PushConfirm(request.clone()),
        }
    }
}

/// Typed result of one tracked branch operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BranchOpResult {
    ListRefreshed {
        branch_count: usize,
    },
    CheckedOut {
        full_ref: String,
        name: String,
        upstream: Option<String>,
    },
    DecisionRequired {
        target: String,
        display_name: String,
        would_overwrite: Vec<String>,
        dirty_buffers: Vec<String>,
        git_detail: String,
        can_stash: bool,
        remote_tracking: bool,
    },
    StashSwitched {
        target: String,
        name: String,
        stash_saved: bool,
        stash_message: String,
        upstream: Option<String>,
    },
    Created {
        name: String,
        full_ref: String,
        checked_out: bool,
        upstream: Option<String>,
    },
    BranchAlreadyExists {
        name: String,
        full_ref: String,
    },
    Fetched {
        output: String,
    },
    UpdatedUpToDate,
    UpdatedFastForwarded {
        from: String,
        to: String,
    },
    UpdatedDiverged {
        ahead: u64,
        behind: u64,
        detail: String,
    },
    UpdatedNoUpstream {
        detail: String,
    },
    PushPreviewReady(PushPlan),
    Pushed {
        oid: String,
        remote: String,
        branch: String,
        set_upstream: bool,
        upstream_configured: bool,
    },
    PushRejected {
        oid: String,
        remote: String,
        branch: String,
        reason: String,
        retry: PushConfirmRequest,
    },
    PushFailed {
        oid: String,
        remote: String,
        branch: String,
        reason: String,
        retry: PushConfirmRequest,
    },
    Failed {
        kind: BranchOpKind,
        message: String,
        retry: Option<BranchRetry>,
    },
    Cancelled {
        kind: BranchOpKind,
    },
}

impl BranchOpResult {
    /// Returns the terminal stage that matches this result.
    pub(crate) const fn terminal_stage(&self) -> BranchOpStage {
        match self {
            Self::DecisionRequired { .. } => BranchOpStage::AwaitingDecision,
            Self::PushRejected { .. } | Self::PushFailed { .. } | Self::Failed { .. } => {
                BranchOpStage::Failed
            }
            Self::Cancelled { .. } => BranchOpStage::Cancelled,
            _ => BranchOpStage::Completed,
        }
    }
}

/// Completed branch operation record delivered from the worker to the UI reducer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BranchOpResultRecord {
    pub(crate) id: u64,
    pub(crate) repo_root: String,
    pub(crate) kind: BranchOpKind,
    pub(crate) target: String,
    pub(crate) initial_stage: BranchOpStage,
    pub(crate) stage: BranchOpStage,
    pub(crate) result: BranchOpResult,
}
