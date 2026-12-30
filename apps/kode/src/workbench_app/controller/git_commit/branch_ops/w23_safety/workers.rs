// @author kongweiguang
#![deny(unsafe_code)]

//! Background worker threads and inbox delivery for Wave 23 Git safety and reflog recovery.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use kode_core::i18n::ArgValue;
use kode_git::GitCliRepo;
use kode_git::commit_flow::reflog::{ReflogEntry, load_reflog};
use kode_git::commit_flow::safety::{
    ActiveGitOp, FileContentStamp, SnapshotStamp, abort_active_op, continue_active_op,
    detect_active_git_op, mark_conflict_resolved, skip_active_op,
};

use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchState;

/// Completed background Wave 23 payload tagged with a monotonic `(repo_id, generation)` stamp.
pub(super) enum W23AsyncPayload {
    ActiveOp {
        stamp: SnapshotStamp,
        op: ActiveGitOp,
    },
    Reflog {
        stamp: SnapshotStamp,
        requested_limit: usize,
        result: Result<Vec<ReflogEntry>, String>,
    },
    OpActionDone {
        notice: String,
        needs_refresh: bool,
        console_cmd: String,
        exit_code: Option<i32>,
        output: String,
    },
}

#[derive(Clone, Copy)]
pub(super) enum OpActionKind {
    Continue,
    Skip,
    Abort,
}

fn inbox() -> &'static Mutex<Vec<W23AsyncPayload>> {
    static INBOX: OnceLock<Mutex<Vec<W23AsyncPayload>>> = OnceLock::new();
    INBOX.get_or_init(|| Mutex::new(Vec::new()))
}

fn push_payload(payload: W23AsyncPayload) {
    if let Ok(mut queue) = inbox().lock() {
        queue.push(payload);
    }
}

pub(super) fn drain_payloads() -> Vec<W23AsyncPayload> {
    inbox()
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

pub(super) fn active_repo_root(state: &WorkbenchState) -> Option<PathBuf> {
    state
        .controller
        .try_borrow()
        .ok()
        .map(|c| c.active_branch_repo_root())
}

pub(super) fn lookup_interned(state: &WorkbenchState, id: u64) -> Option<String> {
    state
        .paths
        .try_borrow()
        .ok()
        .and_then(|paths| paths.get(id).map(str::to_owned))
        .filter(|s| !s.trim().is_empty())
}

/// Spawns a background `detect_active_git_op` refresh stamped with `(repo_id, generation)`.
pub(crate) fn request_active_op_refresh(state: &mut WorkbenchState, root: PathBuf) {
    let stamp = state.shell.branch_flow.w23.op_gate.issue(&root);
    let wake = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.wake.clone());
    let _ = std::thread::Builder::new()
        .name("kode-git-op-state".to_owned())
        .spawn(move || {
            if let Ok(repo) = GitCliRepo::open(&root)
                && let Ok(op) = detect_active_git_op(&repo)
            {
                push_payload(W23AsyncPayload::ActiveOp { stamp, op });
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }
            }
        });
}

/// Spawns a background `git reflog` refresh using the active bounded page limit.
pub(crate) fn request_reflog_refresh(state: &mut WorkbenchState, root: PathBuf) {
    let requested_limit = state.shell.branch_flow.w23.effective_reflog_limit();
    let stamp = state.shell.branch_flow.w23.reflog_gate.issue(&root);
    state.shell.branch_flow.w23.reflog_loading = true;
    state.shell.branch_flow.w23.reflog_error = None;
    state.shell.branch_flow.w23.bump_rev();
    let wake = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.wake.clone());
    let _ = std::thread::Builder::new()
        .name("kode-git-reflog".to_owned())
        .spawn(move || {
            let result = GitCliRepo::open(&root)
                .map_err(|err| err.to_string())
                .and_then(|repo| load_reflog(&repo, requested_limit).map_err(|e| e.to_string()));
            push_payload(W23AsyncPayload::Reflog {
                stamp,
                requested_limit,
                result,
            });
            if let Some(handle) = wake.as_ref() {
                handle.notify();
            }
        });
}

pub(super) fn spawn_op_action(state: &mut WorkbenchState, kind: OpActionKind) {
    let Some(root) = active_repo_root(state) else {
        return;
    };
    let op_label = match kind {
        OpActionKind::Continue => tr("git-w23-op-continue"),
        OpActionKind::Skip => tr("git-w23-op-skip"),
        OpActionKind::Abort => tr("git-w23-op-abort"),
    };
    state.shell.notice = Some(tr_args(
        "git-w23-op-started",
        &[("op", ArgValue::Str(&op_label))],
    ));
    let wake = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.wake.clone());
    let op_cmd = match kind {
        OpActionKind::Continue => "git op --continue",
        OpActionKind::Skip => "git op --skip",
        OpActionKind::Abort => "git op --abort",
    };
    let _ = std::thread::Builder::new()
        .name("kode-git-op-action".to_owned())
        .spawn(move || {
            let res = GitCliRepo::open(&root)
                .map_err(|err| err.to_string())
                .and_then(|repo| match kind {
                    OpActionKind::Continue => continue_active_op(&repo).map_err(|e| e.to_string()),
                    OpActionKind::Skip => skip_active_op(&repo).map_err(|e| e.to_string()),
                    OpActionKind::Abort => abort_active_op(&repo).map_err(|e| e.to_string()),
                });
            let (notice, exit_code, output) = match res {
                Ok(out) => (
                    tr_args("git-w23-op-done", &[("op", ArgValue::Str(&op_label))]),
                    Some(0),
                    out,
                ),
                Err(err) => (err.clone(), Some(1), err),
            };
            push_payload(W23AsyncPayload::OpActionDone {
                notice,
                needs_refresh: true,
                console_cmd: op_cmd.to_owned(),
                exit_code,
                output,
            });
            if let Some(handle) = wake.as_ref() {
                handle.notify();
            }
        });
}

pub(super) fn spawn_mark_resolved(state: &mut WorkbenchState, root: PathBuf, rel_path: String) {
    let wake = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.wake.clone());
    let _ = std::thread::Builder::new()
        .name("kode-git-mark-resolved".to_owned())
        .spawn(move || {
            let res = GitCliRepo::open(&root)
                .map_err(|err| err.to_string())
                .and_then(|repo| {
                    let abs = repo.worktree_dir().join(&rel_path);
                    let stamp = FileContentStamp::capture(&abs).ok();
                    mark_conflict_resolved(&repo, &rel_path, stamp).map_err(|e| e.to_string())
                });
            let (notice, exit_code, output) = match res {
                Ok(()) => (
                    tr_args(
                        "git-w23-marked-resolved",
                        &[("path", ArgValue::Str(&rel_path))],
                    ),
                    Some(0),
                    String::new(),
                ),
                Err(err) => (err.clone(), Some(1), err),
            };
            let console_cmd = format!("git add -- {rel_path}");
            push_payload(W23AsyncPayload::OpActionDone {
                notice,
                needs_refresh: true,
                console_cmd,
                exit_code,
                output,
            });
            if let Some(handle) = wake.as_ref() {
                handle.notify();
            }
        });
}

pub(super) fn spawn_reflog_checkout(state: &mut WorkbenchState, root: PathBuf, target: String) {
    state.shell.notice = Some(tr_args(
        "git-w23-reflog-checkout-bg",
        &[("target", ArgValue::Str(&target))],
    ));
    let wake = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.wake.clone());
    let _ = std::thread::Builder::new()
        .name("kode-git-reflog-co".to_owned())
        .spawn(move || {
            let res = super::super::w22_exec::execute_checkout_ref(&root, &target);
            let (notice, exit_code, output) = match res {
                Ok(()) => (
                    tr_args(
                        "git-w23-reflog-checkout-done",
                        &[("target", ArgValue::Str(&target))],
                    ),
                    Some(0),
                    String::new(),
                ),
                Err(err) => (err.clone(), Some(1), err),
            };
            let short: String = target.chars().take(7).collect();
            push_payload(W23AsyncPayload::OpActionDone {
                notice,
                needs_refresh: true,
                console_cmd: format!("git checkout {short}"),
                exit_code,
                output,
            });
            if let Some(handle) = wake.as_ref() {
                handle.notify();
            }
        });
}
