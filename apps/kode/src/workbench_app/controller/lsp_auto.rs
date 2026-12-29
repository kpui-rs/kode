// @author kongweiguang
#![deny(unsafe_code)]

//! Concurrent multi-language background discovery and pooled startup for active documents.

mod control;
mod discovery;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{
    Arc,
    mpsc::{self, Receiver, TryRecvError},
};
use std::time::{Duration, Instant};

use kode_lsp::LspLifecycleState;

use super::KodeWorkbench;
use crate::workbench_app::lsp::hub_bridge::{LspHubPool, LspPoolKey};
use crate::workbench_app::lsp::{LspIntegration, LspServerStatus};
#[cfg(test)]
use discovery::parse_server_settings;
use discovery::{resolve_language_server, resolve_project_root};

/// Identity captured for one active document's language server launch or pool checkout.
#[derive(Clone, Debug, PartialEq, Eq)]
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

#[derive(Debug)]
struct LaunchResult {
    identity: LaunchIdentity,
    pool_key: Option<LspPoolKey>,
    outcome: Result<Option<LspIntegration>, String>,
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

impl Drop for AutoLspState {
    /// Stops pending launches and parked server processes when the workbench closes.
    fn drop(&mut self) {
        if let Some(pending) = &self.pending {
            pending.cancelled.store(true, Ordering::Release);
        }
        self.pool.stop_all();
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
        self.lsp_auto.attempted_failed.clear();
        self.lsp_auto.attempted_missing.clear();
        self.lsp_auto.crash_attempts = 0;
        self.lsp_auto.retry_at = None;
    }

    /// Applies the current enabled preference and stops all pooled servers when disabled.
    pub(super) fn set_lsp_auto_enabled(&mut self, enabled: bool) {
        self.lsp_auto.enabled = enabled;
        self.lsp_auto.attempted_failed.clear();
        self.lsp_auto.attempted_missing.clear();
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
        self.lsp_auto.attempted_failed.clear();
        self.lsp_auto.attempted_missing.clear();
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
        {
            return;
        }
        let Some(server) = resolve_language_server(
            &identity.workspace_root,
            &identity.language,
            &self.lsp_auto.user_settings,
        ) else {
            self.lsp_auto
                .attempted_missing
                .insert((identity.workspace_root, identity.language.clone()));
            self.lsp.note_missing(&identity.language);
            return;
        };
        let project_root = resolve_project_root(
            &identity.workspace_root,
            Some(&identity.doc_path),
            &server.root_markers,
        );
        let target_key = LspPoolKey::new(&server.server_name, &project_root);
        if self.lsp_auto.pool.active_key() == Some(&target_key) && self.lsp.is_external_running() {
            return;
        }
        if self.lsp_auto.attempted_failed.contains(&target_key) {
            return;
        }
        // Instant zero-restart switch when the target server is already parked and ready.
        if self.lsp_auto.pool.has_running(&target_key) {
            self.switch_to_pooled_server(&target_key);
            return;
        }
        self.spawn_concurrent_launch(identity, server, target_key);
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

    /// Spawns a background handshake for `target_key` without stopping any other live server.
    fn spawn_concurrent_launch(
        &mut self,
        identity: LaunchIdentity,
        server: kode_lsp::DiscoveredServer,
        target_key: LspPoolKey,
    ) {
        let wake = self.wake.clone();
        let (sender, receiver) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let worker_identity = identity.clone();
        let worker_key = target_key.clone();
        let spawned = std::thread::Builder::new()
            .name("kode-lsp-start".to_owned())
            .spawn(move || {
                let outcome = start_resolved_server(
                    &server,
                    &worker_identity.workspace_root,
                    Some(&worker_identity.doc_path),
                    &worker_identity.language,
                    &worker_cancelled,
                );
                let _ = sender.send(LaunchResult {
                    identity: worker_identity,
                    pool_key: Some(worker_key),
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
                self.lsp_auto.attempted_failed.insert(target_key);
                self.push_service_error(format!("LSP worker could not start: {error}"));
            }
        }
    }

    /// Maintains active and parked pooled servers and publishes completed launches.
    pub(super) fn poll_lsp_auto_start(&mut self) -> bool {
        let mut changed = self.lsp_auto.manager.poll() | self.lsp_auto.formatter.poll();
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
                && let (Ok(Some(integration)), Some(key)) = (result.outcome, result.pool_key)
            {
                self.lsp_auto.pool.insert_parked(key, integration);
            }
            self.request_lsp_auto_start();
            return false;
        }
        match result.outcome {
            Ok(Some(mut integration)) => {
                if let Some(wake) = self.wake.clone() {
                    integration.set_wake_handle(wake);
                }
                let previous = std::mem::replace(&mut self.lsp, integration);
                self.lsp_auto.pool.park_if_running(previous);
                self.lsp_auto.pool.set_active_key(result.pool_key);
                self.lsp_auto.crash_attempts = 0;
                self.lsp_auto.retry_at = None;
                self.sync_active_doc_to_lsp();
            }
            Ok(None) => {
                self.lsp.note_missing(&result.identity.language);
            }
            Err(error) => {
                if let Some(key) = result.pool_key {
                    self.lsp_auto.attempted_failed.insert(key);
                }
                self.lsp.note_failure(&result.identity.language, &error);
                self.push_service_error(error);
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
}

/// Starts an already-discovered server rooted from `active_doc_path`'s manifest markers.
fn start_resolved_server(
    server: &kode_lsp::DiscoveredServer,
    workspace_root: &Path,
    active_doc_path: Option<&Path>,
    language: &str,
    cancelled: &AtomicBool,
) -> Result<Option<LspIntegration>, String> {
    if cancelled.load(Ordering::Acquire) {
        return Ok(None);
    }
    let mut integration = LspIntegration::new()?;
    integration.set_language(language);
    integration.start_external_server_in_dir_with_markers_for_doc(
        &server.resolved_path.to_string_lossy(),
        &server.args,
        &server.root_markers,
        Some(workspace_root),
        active_doc_path,
    )?;
    if cancelled.load(Ordering::Acquire) {
        integration.stop_external_server();
        return Ok(None);
    }
    integration.status = LspServerStatus::Running(server.server_name.clone());
    Ok(Some(integration))
}

/// Resolves and launches a matching server for tests without using a shell.
#[cfg(test)]
fn launch_for_language(
    root: &Path,
    language: &str,
    user_source: &str,
    cancelled: &AtomicBool,
) -> Result<Option<LspIntegration>, String> {
    let Some(server) = resolve_language_server(root, language, user_source) else {
        return Ok(None);
    };
    start_resolved_server(&server, root, None, language, cancelled)
}

impl KodeWorkbench {
    /// Returns negotiated `(completion_triggers, signature_triggers)` for the active LSP server.
    #[must_use]
    pub(crate) fn lsp_server_triggers(&self) -> (Vec<char>, Vec<char>) {
        (self.lsp.completion_triggers(), self.lsp.signature_triggers())
    }
}

#[cfg(test)]
mod tests;
