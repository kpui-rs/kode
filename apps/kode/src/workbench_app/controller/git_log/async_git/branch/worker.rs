// @author kongweiguang

//! Worker-thread executor for tracked branch operations using real `kode_git` commands.

use std::fmt::Display;
use std::path::Path;

use kode_git::CancelToken;
use kode_git::commit_flow::{
    PushBranchOutcome, UpdateBranchOutcome, build_push_preview, checkout_branch,
    create_branch_planned, fetch_prune, list_branches, preflight_checkout, push_branch_checked,
    stash_and_switch_branch, update_branch_ff_only,
};

use crate::workbench_app::controller::git_commit::branch_ops::types::{
    BranchOpKind, BranchOpRequest, BranchOpResult, BranchOpStage, BranchRetry, PushConfirmRequest,
    PushPlan,
};

/// Executes one branch request on a worker thread, emitting cooperative stage transitions.
#[allow(
    clippy::too_many_lines,
    reason = "One worker dispatcher keeps stage/cancel handling identical across branch operations"
)]
pub(super) fn execute_branch_request(
    root: &Path,
    request: BranchOpRequest,
    cancel: &CancelToken,
    emit_stage: &dyn Fn(BranchOpStage, bool),
) -> BranchOpResult {
    let kind = request.kind();
    let retry = request.retry_descriptor();
    emit_stage(BranchOpStage::Checking, true);
    if cancel.is_cancelled() {
        return BranchOpResult::Cancelled { kind };
    }
    let repo = match kode_git::GitCliRepo::open(root) {
        Ok(repo) => repo,
        Err(error) => return failure(kind, error, retry),
    };
    match request {
        BranchOpRequest::Checkout { target, dirty_open } => {
            run_checkout(&repo, &target, &dirty_open, kind, retry, cancel, emit_stage)
        }
        BranchOpRequest::StashSwitch {
            target,
            stash_message,
        } => {
            emit_stage(BranchOpStage::Running, false);
            match stash_and_switch_branch(&repo, &target, &stash_message) {
                Ok(outcome) => {
                    let (full_ref, name, upstream) = current_branch_info(&repo, &target);
                    BranchOpResult::StashSwitched {
                        target: full_ref,
                        name,
                        stash_saved: outcome.stash_selector().is_some(),
                        stash_message: outcome.stash_message().to_owned(),
                        upstream,
                    }
                }
                Err(error) => failure(kind, error, retry),
            }
        }
        BranchOpRequest::Create {
            name,
            start_point,
            checkout,
        } => {
            emit_stage(BranchOpStage::Running, false);
            match create_branch_planned(&repo, &name, start_point.as_deref(), checkout) {
                Ok(outcome) if outcome.already_exists() => BranchOpResult::BranchAlreadyExists {
                    name: outcome.name().to_owned(),
                    full_ref: outcome.full_ref().to_owned(),
                },
                Ok(outcome) => BranchOpResult::Created {
                    name: outcome.name().to_owned(),
                    full_ref: outcome.full_ref().to_owned(),
                    checked_out: checkout,
                    upstream: outcome.upstream().map(str::to_owned),
                },
                Err(error) => failure(kind, error, retry),
            }
        }
        BranchOpRequest::Fetch => {
            emit_stage(BranchOpStage::Running, false);
            match fetch_prune(&repo) {
                Ok(output) => BranchOpResult::Fetched { output },
                Err(error) => failure(kind, error, retry),
            }
        }
        BranchOpRequest::Update => {
            emit_stage(BranchOpStage::Running, false);
            match update_branch_ff_only(&repo) {
                Ok(UpdateBranchOutcome::AlreadyUpToDate) => BranchOpResult::UpdatedUpToDate,
                Ok(UpdateBranchOutcome::FastForwarded { from, to }) => {
                    BranchOpResult::UpdatedFastForwarded {
                        from: from.as_str().to_owned(),
                        to: to.as_str().to_owned(),
                    }
                }
                Ok(UpdateBranchOutcome::Diverged {
                    ahead,
                    behind,
                    detail,
                }) => BranchOpResult::UpdatedDiverged {
                    ahead,
                    behind,
                    detail,
                },
                Ok(UpdateBranchOutcome::NoUpstream { detail }) => {
                    BranchOpResult::UpdatedNoUpstream { detail }
                }
                Ok(UpdateBranchOutcome::Failed { detail }) => failure(kind, detail, retry),
                Ok(_) => failure(kind, "update returned an unsupported outcome", retry),
                Err(error) => failure(kind, error, retry),
            }
        }
        BranchOpRequest::PushPreview => {
            emit_stage(BranchOpStage::Running, false);
            match build_push_preview(&repo) {
                Ok(plan) => BranchOpResult::PushPreviewReady(PushPlan {
                    preview: plan.preview().clone(),
                    confirm: PushConfirmRequest {
                        expected_oid: plan.expected_oid().as_str().to_owned(),
                        remote: plan.remote().to_owned(),
                        local_branch: plan.local_branch().to_owned(),
                        remote_branch: plan.remote_branch().to_owned(),
                        set_upstream: plan.set_upstream(),
                    },
                }),
                Err(error) => failure(kind, error, retry),
            }
        }
        BranchOpRequest::PushConfirm(request) => {
            emit_stage(BranchOpStage::Running, false);
            let retry_request = request.clone();
            match push_branch_checked(
                &repo,
                &request.expected_oid,
                &request.remote,
                &request.local_branch,
                &request.remote_branch,
                request.set_upstream,
            ) {
                Ok(PushBranchOutcome::Pushed {
                    oid,
                    remote,
                    branch,
                    set_upstream,
                    upstream_configured,
                }) => BranchOpResult::Pushed {
                    oid: oid.as_str().to_owned(),
                    remote,
                    branch,
                    set_upstream,
                    upstream_configured,
                },
                Ok(PushBranchOutcome::Rejected {
                    oid,
                    remote,
                    branch,
                    reason,
                }) => BranchOpResult::PushRejected {
                    oid: oid.as_str().to_owned(),
                    remote,
                    branch,
                    reason,
                    retry: retry_request,
                },
                Ok(PushBranchOutcome::Failed {
                    oid,
                    remote,
                    branch,
                    reason,
                }) => BranchOpResult::PushFailed {
                    oid: oid.as_str().to_owned(),
                    remote,
                    branch,
                    reason,
                    retry: retry_request,
                },
                Ok(_) => failure(kind, "push returned an unsupported outcome", retry),
                Err(error) => failure(kind, error, retry),
            }
        }
    }
}

/// Runs read-only checkout preflight and either reports a decision or performs the switch.
#[allow(
    clippy::too_many_arguments,
    reason = "Worker stage callback and cancellation token are passed explicitly for clarity"
)]
fn run_checkout(
    repo: &kode_git::GitCliRepo,
    target: &str,
    dirty_open: &[String],
    kind: BranchOpKind,
    retry: Option<BranchRetry>,
    cancel: &CancelToken,
    emit_stage: &dyn Fn(BranchOpStage, bool),
) -> BranchOpResult {
    let preflight = match preflight_checkout(repo, target, dirty_open) {
        Ok(preflight) => preflight,
        Err(error) => return failure(kind, error, retry),
    };
    if cancel.is_cancelled() {
        return BranchOpResult::Cancelled { kind };
    }
    if preflight.already_current() {
        let (full_ref, name, upstream) = current_branch_info(repo, preflight.target_full_ref());
        return BranchOpResult::CheckedOut {
            full_ref,
            name,
            upstream,
        };
    }
    if preflight.requires_prompt() {
        return BranchOpResult::DecisionRequired {
            target: preflight.target_full_ref().to_owned(),
            display_name: preflight.target_name().to_owned(),
            would_overwrite: preflight.would_overwrite().to_vec(),
            dirty_buffers: preflight.dirty_buffers().to_vec(),
            git_detail: preflight.git_detail().to_owned(),
            can_stash: preflight.can_stash(),
            remote_tracking: preflight.is_remote_target(),
        };
    }
    emit_stage(BranchOpStage::Running, false);
    if cancel.is_cancelled() {
        return BranchOpResult::Cancelled { kind };
    }
    match checkout_branch(repo, preflight.target_full_ref()) {
        Ok(_) => {
            let upstream = lookup_upstream(repo, preflight.target_name());
            BranchOpResult::CheckedOut {
                full_ref: preflight.target_full_ref().to_owned(),
                name: preflight.target_name().to_owned(),
                upstream,
            }
        }
        Err(error) => failure(kind, error, retry),
    }
}

/// Resolves current/preflight branch info `(full_ref, short_name, upstream)` for notices.
fn current_branch_info(
    repo: &kode_git::GitCliRepo,
    fallback_ref: &str,
) -> (String, String, Option<String>) {
    if let Ok(list) = list_branches(repo)
        && let Some(current) = list.current_branch()
    {
        let upstream = list
            .local()
            .iter()
            .find(|entry| entry.name() == current)
            .and_then(|entry| entry.upstream().map(str::to_owned));
        return (
            format!("refs/heads/{current}"),
            current.to_owned(),
            upstream,
        );
    }
    let name = fallback_ref
        .strip_prefix("refs/heads/")
        .unwrap_or(fallback_ref)
        .to_owned();
    (fallback_ref.to_owned(), name, None)
}

/// Reads the configured upstream short name for one local branch, if available.
fn lookup_upstream(repo: &kode_git::GitCliRepo, local_name: &str) -> Option<String> {
    let list = list_branches(repo).ok()?;
    list.local()
        .iter()
        .find(|entry| entry.name() == local_name)
        .and_then(|entry| entry.upstream().map(str::to_owned))
}

/// Builds a redacted branch operation failure preserving retry intent.
fn failure(kind: BranchOpKind, error: impl Display, retry: Option<BranchRetry>) -> BranchOpResult {
    BranchOpResult::Failed {
        kind,
        message: kode_git::redact_text(&error.to_string()),
        retry,
    }
}
