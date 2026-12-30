// @author kongweiguang
#![deny(unsafe_code)]

//! Concurrent multi-language background discovery and pooled startup for active documents.

mod control;
mod discovery;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{
    Arc,
    mpsc::{self, Receiver, TryRecvError},
};
use std::time::{Duration, Instant};

use kode_lsp::LspLifecycleState;

use super::KodeWorkbench;
use crate::workbench_app::lsp::hub_bridge::{LspHubPool, LspPoolKey};
use crate::workbench_app::lsp::LspIntegration;
use control::discover_and_start_worker;
#[cfg(test)]
use control::launch_for_language;
#[cfg(test)]
use discovery::{parse_server_settings, resolve_language_server};

/// Identity captured for one active document's language server launch or pool checkout.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct LaunchIdentity {
    workspace_root: PathBuf,
    doc_path: PathBuf,
    language: String,
}

/// Manages pooled concurrent servers keyed by `(server_name, project_root)` plus one active launch.
#[derive(Debug)]
pub(super) struct AutoLspState {
    enabled: bool,
    disabled_languages: BTreeSet<String>,
    user_settings: String,
    pool: LspHubPool,
    attempted_failed: BTreeSet<LspPoolKey>,
    attempted_missing: BTreeSet<(PathBuf, String)>,
    identity_to_key: BTreeMap<LaunchIdentity, LspPoolKey>,
    last_failed_identities: BTreeSet<LaunchIdentity>,
    pending: Option<PendingLaunch>,
    pub(super) manager: crate::workbench_app::services::lsp_manager::LspProbeService,
    pub(super) formatter: crate::workbench_app::services::format_service::FormatterProbeService,
    crash_attempts: usize,
    retry_at: Option<Instant>,
    #[cfg(test)]
    test_enabled: bool,
}

/// Carries cancellation and identity alongside the receiver to fence rapid tab changes.
#[derive(Debug)]
struct PendingLaunch {
    receiver: Receiver<LaunchResult>,
    identity: LaunchIdentity,
    cancelled: Arc<AtomicBool>,
}

/// Outcome computed strictly on the background discovery and launch worker thread.
#[derive(Debug)]
enum LaunchOutcome {
    MissingServer,
    AlreadyActive(LspPoolKey),
    SkippedFailed(LspPoolKey),
    UseParked(LspPoolKey),
    Started {
        pool_key: LspPoolKey,
        outcome: Result<Option<Box<LspIntegration>>, String>,
    },
}

#[derive(Debug)]
struct LaunchResult {
    identity: LaunchIdentity,
    outcome: LaunchOutcome,
}

impl Default for AutoLspState {
    /// Launches with LSP disabled by default for instant zero-overhead viewing.
    fn default() -> Self {
        Self {
            enabled: false,
            disabled_languages: BTreeSet::new(),
            user_settings: String::new(),
            pool: LspHubPool::new(),
            attempted_failed: BTreeSet::new(),
            attempted_missing: BTreeSet::new(),
            identity_to_key: BTreeMap::new(),
            last_failed_identities: BTreeSet::new(),
            pending: None,
            manager: crate::workbench_app::services::lsp_manager::LspProbeService::new(),
            formatter: crate::workbench_app::services::format_service::FormatterProbeService::new(),
            crash_attempts: 0,
            retry_at: None,
            #[cfg(test)]
            test_enabled: false,
        }
    }
}

impl AutoLspState {
    /// Cancels pending auto-start discovery and stops pooled LSP servers before exit.
    pub(super) fn shutdown_for_exit(&mut self) {
        if let Some(pending) = &self.pending {
            pending.cancelled.store(true, Ordering::Release);
        }
        self.pool.stop_all();
    }
}

impl Drop for AutoLspState {
    /// Stops pending launches and parked server processes when the workbench closes.
    fn drop(&mut self) {
        self.shutdown_for_exit();
    }
}

impl KodeWorkbench {
    /// Carries persisted language settings into background discovery.
    pub(super) fn configure_lsp_auto_start(&mut self, enabled: bool, source: String) {
        if let Some(pending) = &self.lsp_auto.pending {
            pending.cancelled.store(true, Ordering::Release);
        }
        self.lsp_auto.enabled = enabled;
        self.sync_lsp_catalog_for_settings(enabled, &source);
        self.lsp_auto.user_settings = source;
        self.clear_lsp_discovery_caches();
        self.lsp_auto.crash_attempts = 0;
        self.lsp_auto.retry_at = None;
    }

    /// Clears cached resolution/failure sets so subsequent auto-start ticks re-probe cleanly.
    pub(super) fn clear_lsp_discovery_caches(&mut self) {
        self.lsp_auto.attempted_failed.clear();
        self.lsp_auto.attempted_missing.clear();
        self.lsp_auto.identity_to_key.clear();
        self.lsp_auto.last_failed_identities.clear();
    }

    /// Applies the current enabled preference and stops all pooled servers when disabled.
    pub(super) fn set_lsp_auto_enabled(&mut self, enabled: bool) {
        self.lsp_auto.enabled = enabled;
        self.clear_lsp_discovery_caches();
        self.lsp_auto.crash_attempts = 0;
        self.lsp_auto.retry_at = None;
        self.refresh_lsp_catalog_probes(enabled);
        if !enabled {
            if let Some(pending) = &self.lsp_auto.pending {
                pending.cancelled.store(true, Ordering::Release);
            }
            self.lsp_auto.pool.stop_all();
        }
    }

    /// Clears crash backoff and requests a fresh launch after a user-initiated Restart.
    #[allow(dead_code, reason = "Wired to the status details Restart action")]
    pub(crate) fn restart_lsp(&mut self) {
        self.lsp_auto.crash_attempts = 0;
        self.lsp_auto.retry_at = None;
        self.clear_lsp_discovery_caches();
        if let Some(active_key) = self.lsp_auto.pool.active_key().cloned() {
            self.lsp_auto.pool.set_active_key(None);
            let _ = self.lsp_auto.pool.take_parked(&active_key);
        }
        self.lsp.stop_external_server();
        self.lsp.set_lifecycle(LspLifecycleState::Stopped);
        self.request_lsp_auto_start();
        self.notify_wake();
    }

    /// Schedules an exponential-backoff restart after an unexpected server crash.
    fn schedule_lsp_crash_retry(&mut self) {
        let attempt = self.lsp_auto.crash_attempts.saturating_add(1);
        self.lsp_auto.crash_attempts = attempt;
        if attempt > kode_lsp::MAX_CRASH_RETRIES {
            self.lsp.set_lifecycle(LspLifecycleState::Stopped);
            self.lsp_auto.retry_at = None;
            self.push_service_error(
                "Language server crashed repeatedly; use Restart to try again".to_owned(),
            );
            return;
        }
        let delay_ms = kode_lsp::CRASH_BACKOFF_MS
            .get(attempt.saturating_sub(1))
            .copied()
            .unwrap_or(5_000);
        self.lsp_auto.retry_at = Some(Instant::now() + Duration::from_millis(delay_ms));
    }

    /// Retains user preferences when a workspace switch replaces the controller.
    pub(super) fn inherit_lsp_auto_preferences(&mut self, previous: &Self) {
        self.configure_lsp_auto_start(
            previous.lsp_auto.enabled,
            previous.lsp_auto.user_settings.clone(),
        );
        self.lsp.set_enabled(previous.lsp_auto.enabled);
    }

    /// Switches immediately to a ready pooled server or launches a new concurrent server.
    ///
    /// Previously active servers remain alive and parked inside `LspHubPool` keyed by
    /// `(server_name, project_root)` so switching between Rust, `TypeScript`, JSON, or Java tabs
    /// never kills or restarts running servers.
    pub(super) fn request_lsp_auto_start(&mut self) {
        #[cfg(test)]
        if !self.lsp_auto.test_enabled {
            return;
        }
        if !self.lsp_auto.enabled || self.wake.is_none() {
            return;
        }
        if let Some(retry_at) = self.lsp_auto.retry_at {
            if Instant::now() < retry_at {
                return;
            }
            self.lsp_auto.retry_at = None;
        }
        let identity = self.lsp_identity();
        if let Some(pending) = &self.lsp_auto.pending {
            if identity.as_ref() != Some(&pending.identity) {
                pending.cancelled.store(true, Ordering::Release);
            }
            return;
        }
        let Some(identity) = identity else {
            return;
        };
        if self
            .lsp_auto
            .disabled_languages
            .contains(&identity.language.to_ascii_lowercase())
        {
            return;
        }
        if self
            .lsp_auto
            .attempted_missing
            .contains(&(identity.workspace_root.clone(), identity.language.clone()))
            || self.lsp_auto.last_failed_identities.contains(&identity)
        {
            return;
        }
        // Fast in-memory cache path: avoid disk/PATH probing on repeated UI poll ticks.
        if let Some(target_key) = self.lsp_auto.identity_to_key.get(&identity).cloned() {
            if self.lsp_auto.pool.active_key() == Some(&target_key) && self.lsp.is_external_running()
            {
                return;
            }
            if self.lsp_auto.attempted_failed.contains(&target_key) {
                return;
            }
            if self.lsp_auto.pool.has_running(&target_key) {
                self.switch_to_pooled_server(&target_key);
                return;
            }
        }
        self.spawn_concurrent_launch(identity);
    }

    /// Parks the active server and activates a ready server already running in the pool.
    fn switch_to_pooled_server(&mut self, target_key: &LspPoolKey) {
        let Ok(mut placeholder) = LspIntegration::new() else {
            return;
        };
        if let Some(wake) = self.wake.clone() {
            placeholder.set_wake_handle(wake);
        }
        let previous = std::mem::replace(&mut self.lsp, placeholder);
        if let Some(ready) = self.lsp_auto.pool.swap_to_parked(target_key, previous) {
            self.lsp = ready;
            self.lsp_auto.crash_attempts = 0;
            self.lsp_auto.retry_at = None;
            self.sync_active_doc_to_lsp();
            self.notify_wake();
        }
    }

    /// Runs workspace discovery, root-marker probing, and server handshake off the UI thread.
    fn spawn_concurrent_launch(&mut self, identity: LaunchIdentity) {
        let wake = self.wake.clone();
        let (sender, receiver) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let worker_identity = identity.clone();
        let user_settings = self.lsp_auto.user_settings.clone();
        let dynamic_servers = self.plugin_service.dynamic_tools().lsp_servers.clone();
        let attempted_failed = self.lsp_auto.attempted_failed.clone();
        let parked_keys = self.lsp_auto.pool.running_keys();
        let active_key = self
            .lsp_auto
            .pool
            .active_key()
            .filter(|_| self.lsp.is_external_running())
            .cloned();
        let spawned = std::thread::Builder::new()
            .name("kode-lsp-start".to_owned())
            .spawn(move || {
                let outcome = discover_and_start_worker(
                    &worker_identity,
                    &user_settings,
                    &dynamic_servers,
                    &attempted_failed,
                    &parked_keys,
                    active_key.as_ref(),
                    &worker_cancelled,
                );
                let _ = sender.send(LaunchResult {
                    identity: worker_identity,
                    outcome,
                });
                if let Some(wake) = wake {
                    wake.notify();
                }
            });
        match spawned {
            Ok(_) => {
                self.lsp_auto.pending = Some(PendingLaunch {
                    receiver,
                    identity,
                    cancelled,
                });
            }
            Err(error) => {
                self.lsp_auto.last_failed_identities.insert(identity);
                self.push_service_error(format!("LSP worker could not start: {error}"));
            }
        }
    }

    /// Maintains active and parked pooled servers and publishes completed launches.
    pub(super) fn poll_lsp_auto_start(&mut self) -> bool {
        let mut changed = self.lsp_auto.manager.poll() | self.lsp_auto.formatter.poll() | self.poll_plugins();
        changed |= self.lsp_auto.pool.poll_parked_diagnostics() > 0;
        let removed = self.lsp_auto.pool.maintain_parked(Instant::now());
        changed |= !removed.is_empty();
        if self.lsp.poll_idle_shutdown(Instant::now()) {
            self.lsp_auto.pool.set_active_key(None);
            changed = true;
        }
        if self.lsp.observe_session() {
            if let Some(active_key) = self.lsp_auto.pool.active_key().cloned() {
                self.lsp_auto.pool.set_active_key(None);
                self.lsp_auto.attempted_failed.remove(&active_key);
            }
            self.schedule_lsp_crash_retry();
            return true;
        }
        if let Some(retry_at) = self.lsp_auto.retry_at
            && Instant::now() >= retry_at
        {
            self.lsp_auto.retry_at = None;
            self.request_lsp_auto_start();
        }
        let result = match self
            .lsp_auto
            .pending
            .as_ref()
            .map(|pending| pending.receiver.try_recv())
        {
            Some(Ok(result)) => result,
            Some(Err(TryRecvError::Empty)) | None => return changed,
            Some(Err(TryRecvError::Disconnected)) => {
                self.lsp_auto.pending = None;
                self.push_service_error("LSP startup worker stopped unexpectedly".to_owned());
                return true;
            }
        };
        let cancelled = self
            .lsp_auto
            .pending
            .as_ref()
            .is_some_and(|pending| pending.cancelled.load(Ordering::Acquire));
        self.lsp_auto.pending = None;
        self.apply_launch_result(result, cancelled)
    }

    /// Commits or parks a finished background launch after checking cancellation and identity.
    fn apply_launch_result(&mut self, result: LaunchResult, cancelled: bool) -> bool {
        if cancelled
            || !self.lsp_auto.enabled
            || self.lsp_identity().as_ref() != Some(&result.identity)
        {
            if self.lsp_auto.enabled
                && let LaunchOutcome::Started {
                    pool_key,
                    outcome: Ok(Some(integration)),
                } = result.outcome
            {
                self.lsp_auto.pool.insert_parked(pool_key, *integration);
            }
            self.request_lsp_auto_start();
            return false;
        }
        match result.outcome {
            LaunchOutcome::MissingServer => {
                self.lsp_auto
                    .attempted_missing
                    .insert((result.identity.workspace_root, result.identity.language.clone()));
                self.lsp.note_missing(&result.identity.language);
            }
            LaunchOutcome::AlreadyActive(key) => {
                self.lsp_auto.identity_to_key.insert(result.identity, key);
                return false;
            }
            LaunchOutcome::SkippedFailed(key) => {
                self.lsp_auto.last_failed_identities.insert(result.identity.clone());
                self.lsp_auto.identity_to_key.insert(result.identity, key);
                return false;
            }
            LaunchOutcome::UseParked(key) => {
                self.lsp_auto.identity_to_key.insert(result.identity, key.clone());
                if self.lsp_auto.pool.has_running(&key) {
                    self.switch_to_pooled_server(&key);
                } else {
                    self.request_lsp_auto_start();
                }
            }
            LaunchOutcome::Started { pool_key, outcome } => {
                self.lsp_auto
                    .identity_to_key
                    .insert(result.identity.clone(), pool_key.clone());
                match outcome {
                    Ok(Some(mut integration)) => {
                        if let Some(wake) = self.wake.clone() {
                            integration.set_wake_handle(wake);
                        }
                        let previous = std::mem::replace(&mut self.lsp, *integration);
                        self.lsp_auto.pool.park_if_running(previous);
                        self.lsp_auto.pool.set_active_key(Some(pool_key));
                        self.lsp_auto.crash_attempts = 0;
                        self.lsp_auto.retry_at = None;
                        self.sync_active_doc_to_lsp();
                    }
                    Ok(None) => {
                        self.lsp.note_missing(&result.identity.language);
                    }
                    Err(error) => {
                        self.lsp_auto.attempted_failed.insert(pool_key);
                        self.lsp_auto.last_failed_identities.insert(result.identity.clone());
                        self.lsp.note_failure(&result.identity.language, &error);
                        self.push_service_error(error);
                    }
                }
            }
        }
        true
    }

    /// Derives a stable identity carrying the real document path for nested root detection.
    fn lsp_identity(&self) -> Option<LaunchIdentity> {
        let path = self.active_tab()?.buffer().metadata().path()?.to_path_buf();
        let language = kode_editor::Language::from_path(path.to_string_lossy().as_ref())
            .map(kode_editor::Language::id)?;
        Some(LaunchIdentity {
            workspace_root: self.root.clone(),
            doc_path: path,
            language: language.to_owned(),
        })
    }

    /// Returns the number of live parked background servers kept concurrent by `LspHubPool`.
    #[cfg(test)]
    #[allow(dead_code, reason = "Diagnostics helper for concurrent pool tests")]
    pub(crate) fn parked_lsp_server_count(&self) -> usize {
        self.lsp_auto.pool.parked_len()
    }

    /// Returns negotiated `(completion_triggers, signature_triggers)` for the active LSP server.
    #[must_use]
    pub(crate) fn lsp_server_triggers(&self) -> (Vec<char>, Vec<char>) {
        (self.lsp.completion_triggers(), self.lsp.signature_triggers())
    }
}

#[cfg(test)]
mod tests;
