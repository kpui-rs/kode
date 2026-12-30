// @author kongweiguang
#![deny(unsafe_code)]

//! Channel, wake handle, and cached snapshot state for non-blocking Git Log jobs.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{self, Receiver, Sender};

use super::branch::BranchOpState;
use super::load_more::LoadMoreFence;
use super::{AsyncGitEvent, CachedHeadMeta, DiffExtrasKey};
use crate::fixture::host::AsyncWakeHandle;
use crate::workbench_app::git::exec_worker::DiffExtraPayloads;
use crate::workbench_app::services::notifications::ToastSeverity;

use kode_git::GitLogFilter;

/// Per-controller queue and cached snapshots for non-blocking background Git jobs.
#[derive(Debug)]
pub(crate) struct AsyncGitState {
    pub(crate) tx: Sender<AsyncGitEvent>,
    pub(crate) rx: Receiver<AsyncGitEvent>,
    pub(crate) wake: Option<AsyncWakeHandle>,
    pub(crate) fetch_in_flight: bool,
    pub(crate) active_jobs: usize,
    pub(crate) pending_notices: VecDeque<String>,
    pub(crate) pending_toasts: VecDeque<(ToastSeverity, String)>,
    pub(crate) head_meta: CachedHeadMeta,
    pub(crate) head_msg_in_flight: bool,
    pub(crate) merged_refs: BTreeSet<String>,
    pub(crate) merged_in_flight: bool,
    pub(crate) initial_load_in_flight: bool,
    pub(crate) load_requested: bool,
    pub(crate) pending_filter: Option<GitLogFilter>,
    pub(crate) latest_log_gen: u64,
    pub(crate) latest_details_gen: u64,
    pub(crate) log_cancel_gen: Arc<AtomicU64>,
    pub(crate) details_cancel_gen: Arc<AtomicU64>,
    pub(crate) load_more_in_flight: Option<LoadMoreFence>,
    pub(crate) load_more_failed: bool,
    pub(crate) load_more_spawn_count: u64,
    pub(crate) diff_extras_cache: Option<(DiffExtrasKey, DiffExtraPayloads)>,
    pub(crate) diff_extras_in_flight: Option<DiffExtrasKey>,
    pub(crate) diff_open_in_flight: Option<u64>,
    pub(crate) pending_buffer_reload: bool,
    pub(crate) console_gen: u64,
    pub(crate) branch: BranchOpState,
}

impl Default for AsyncGitState {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            wake: None,
            fetch_in_flight: false,
            active_jobs: 0,
            pending_notices: VecDeque::new(),
            pending_toasts: VecDeque::new(),
            head_meta: CachedHeadMeta::default(),
            head_msg_in_flight: false,
            merged_refs: BTreeSet::new(),
            merged_in_flight: false,
            initial_load_in_flight: false,
            load_requested: false,
            pending_filter: None,
            latest_log_gen: 0,
            latest_details_gen: 0,
            log_cancel_gen: Arc::new(AtomicU64::new(0)),
            details_cancel_gen: Arc::new(AtomicU64::new(0)),
            load_more_in_flight: None,
            load_more_failed: false,
            load_more_spawn_count: 0,
            diff_extras_cache: None,
            diff_extras_in_flight: None,
            diff_open_in_flight: None,
            pending_buffer_reload: false,
            console_gen: 0,
            branch: BranchOpState::default(),
        }
    }
}

impl AsyncGitState {
    /// Reports whether a worker-backed branch operation is active for idle draining.
    #[cfg(test)]
    pub(crate) const fn branch_active(&self) -> bool {
        self.branch.has_active_operation()
    }

    /// Sends one completion payload and wakes the host loop without blocking the worker.
    pub(crate) fn send_and_wake(
        tx: &Sender<AsyncGitEvent>,
        wake: Option<&AsyncWakeHandle>,
        event: AsyncGitEvent,
    ) {
        let _ = tx.send(event);
        if let Some(handle) = wake {
            handle.notify();
        }
    }
}
