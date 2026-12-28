// @author kongweiguang
#![deny(unsafe_code)]

//! Background discovery and startup for the active document's language server.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{
    Arc,
    mpsc::{self, Receiver, TryRecvError},
};
use std::time::{Duration, Instant};

use kode_core::workbench::{JsonValue, JsoncParser, workspace_settings_path};
use kode_lsp::{
    DiscoverySource, LspLifecycleState, LspServerConfig, builtin_server_configs,
    discover_lsp_servers,
};

use super::KodeWorkbench;
use crate::workbench_app::lsp::{LspIntegration, LspServerStatus};

/// Keeps at most one launch in flight and fences its result by workspace and language.
#[derive(Debug)]
pub(super) struct AutoLspState {
    enabled: bool,
    user_settings: String,
    attempted: Option<(PathBuf, String)>,
    pending: Option<PendingLaunch>,
    crash_attempts: usize,
    retry_at: Option<Instant>,
    #[cfg(test)]
    test_enabled: bool,
}

/// Carries cancellation and identity alongside the receiver to fence rapid tab changes.
#[derive(Debug)]
struct PendingLaunch {
    receiver: Receiver<LaunchResult>,
    identity: (PathBuf, String),
    cancelled: Arc<AtomicBool>,
}

#[derive(Debug)]
struct LaunchResult {
    identity: (PathBuf, String),
    outcome: Result<Option<LspIntegration>, String>,
}

impl Default for AutoLspState {
    /// Enables language services by default while leaving test instances inert until requested.
    fn default() -> Self {
        Self {
            enabled: true,
            user_settings: String::new(),
            attempted: None,
            pending: None,
            crash_attempts: 0,
            retry_at: None,
            #[cfg(test)]
            test_enabled: false,
        }
    }
}

impl Drop for AutoLspState {
    /// Stops a pending launch from publishing or starting after its workbench closes.
    fn drop(&mut self) {
        if let Some(pending) = &self.pending {
            pending.cancelled.store(true, Ordering::Release);
        }
    }
}

impl KodeWorkbench {
    /// Carries persisted language settings into background discovery.
    pub(super) fn configure_lsp_auto_start(&mut self, enabled: bool, source: String) {
        if let Some(pending) = &self.lsp_auto.pending {
            pending.cancelled.store(true, Ordering::Release);
        }
        self.lsp_auto.enabled = enabled;
        self.lsp_auto.user_settings = source;
        self.lsp_auto.attempted = None;
        self.lsp_auto.crash_attempts = 0;
        self.lsp_auto.retry_at = None;
    }

    /// Applies the current enabled preference and permits a fresh attempt when re-enabled.
    pub(super) fn set_lsp_auto_enabled(&mut self, enabled: bool) {
        self.lsp_auto.enabled = enabled;
        self.lsp_auto.attempted = None;
        self.lsp_auto.crash_attempts = 0;
        self.lsp_auto.retry_at = None;
        if !enabled && let Some(pending) = &self.lsp_auto.pending {
            pending.cancelled.store(true, Ordering::Release);
        }
    }

    /// Clears crash backoff and requests a fresh launch after a user-initiated Restart.
    #[allow(dead_code, reason = "Wired to the status details Restart action")]
    pub(crate) fn restart_lsp(&mut self) {
        self.lsp_auto.crash_attempts = 0;
        self.lsp_auto.retry_at = None;
        self.lsp_auto.attempted = None;
        self.lsp.set_lifecycle(LspLifecycleState::Stopped);
        self.request_lsp_auto_start();
        self.notify_wake();
    }

    /// Schedules an exponential-backoff restart after an unexpected server crash.
    fn schedule_lsp_crash_retry(&mut self) {
        let attempt = self.lsp_auto.crash_attempts.saturating_add(1);
        self.lsp_auto.crash_attempts = attempt;
        self.lsp_auto.attempted = None;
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

    /// Starts at most one worker, keeping filesystem discovery and the handshake off the UI thread.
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
        if self.lsp_auto.attempted.as_ref() == Some(&identity) {
            return;
        }
        let previous = if self.lsp.is_external_running() {
            let Ok(mut replacement) = LspIntegration::new() else {
                self.push_service_error("LSP fallback session could not start".to_owned());
                return;
            };
            if let Some(wake) = self.wake.clone() {
                replacement.set_wake_handle(wake);
            }
            Some(std::mem::replace(&mut self.lsp, replacement))
        } else {
            None
        };
        self.lsp_auto.attempted = Some(identity.clone());
        let source = self.lsp_auto.user_settings.clone();
        let wake = self.wake.clone();
        let (sender, receiver) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let worker_identity = identity.clone();
        let spawned = std::thread::Builder::new()
            .name("kode-lsp-start".to_owned())
            .spawn(move || {
                if let Some(mut previous) = previous {
                    previous.stop_external_server();
                }
                let outcome = launch_for_language(
                    &worker_identity.0,
                    &worker_identity.1,
                    &source,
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
            Err(error) => self.push_service_error(format!("LSP worker could not start: {error}")),
        }
    }

    /// Publishes only a result for the still-active workspace and language, then synchronizes its tab.
    pub(super) fn poll_lsp_auto_start(&mut self) -> bool {
        if self.lsp.poll_idle_shutdown(Instant::now()) {
            self.lsp_auto.attempted = None;
            return true;
        }
        if self.lsp.observe_session() {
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
            Some(Err(TryRecvError::Empty)) | None => return false,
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
        if cancelled {
            self.lsp_auto.attempted = None;
            self.request_lsp_auto_start();
            return false;
        }
        if !self.lsp_auto.enabled || self.lsp_identity().as_ref() != Some(&result.identity) {
            self.request_lsp_auto_start();
            return false;
        }
        match result.outcome {
            Ok(Some(mut integration)) => {
                if let Some(wake) = self.wake.clone() {
                    integration.set_wake_handle(wake);
                }
                self.lsp_auto.crash_attempts = 0;
                self.lsp_auto.retry_at = None;
                self.lsp.stop_external_server();
                self.lsp = integration;
                self.sync_active_doc_to_lsp();
            }
            Ok(None) => {
                self.lsp.note_missing(&result.identity.1);
                return true;
            }
            Err(error) => {
                self.lsp.note_failure(&result.identity.1, &error);
                self.push_service_error(error);
            }
        }
        true
    }

    /// Derives a stable identity only for real file-backed documents with a known language.
    fn lsp_identity(&self) -> Option<(PathBuf, String)> {
        let path = self.active_tab()?.buffer().metadata().path()?;
        let language = kode_editor::Language::from_path(path.to_string_lossy().as_ref())
            .map(kode_editor::Language::id)?;
        Some((self.root.clone(), language.to_owned()))
    }
}

/// Resolves the highest-precedence server for one language: user, project, then PATH discovery.
fn resolve_language_server(
    root: &Path,
    language: &str,
    user_source: &str,
) -> Option<kode_lsp::DiscoveredServer> {
    let mut claimed: Vec<String> = Vec::new();
    let mut configured: Vec<LspServerConfig> = Vec::new();
    if let Some((servers, names)) = parse_server_settings(user_source, root) {
        configured.extend(servers);
        claimed.extend(names);
    }
    let workspace_file = workspace_settings_path(root);
    if let Some(source) = std::fs::metadata(&workspace_file)
        .ok()
        .filter(|metadata| metadata.is_file() && metadata.len() <= 2 * 1024 * 1024)
        .and_then(|_| std::fs::read_to_string(&workspace_file).ok())
        && let Some((servers, names)) = parse_server_settings(&source, root)
    {
        for server in servers {
            if !claimed.contains(&server.server_name) {
                claimed.push(server.server_name.clone());
                configured.push(server);
            }
        }
        for name in names {
            if !claimed.contains(&name) {
                claimed.push(name);
            }
        }
    }
    for builtin in builtin_server_configs() {
        if !claimed.contains(&builtin.server_name) {
            configured.push(builtin);
        }
    }
    discover_lsp_servers(&configured)
        .into_iter()
        .find(|server| {
            (!claimed.contains(&server.server_name)
                || server.source == DiscoverySource::ConfigOverride)
                && (server.languages.is_empty()
                    || server
                        .languages
                        .iter()
                        .any(|item| item.eq_ignore_ascii_case(language)))
        })
}

/// Resolves a matching server and starts it using direct arguments without a shell.
fn launch_for_language(
    root: &Path,
    language: &str,
    user_source: &str,
    cancelled: &AtomicBool,
) -> Result<Option<LspIntegration>, String> {
    if cancelled.load(Ordering::Acquire) {
        return Ok(None);
    }
    let Some(server) = resolve_language_server(root, language, user_source) else {
        return Ok(None);
    };
    if cancelled.load(Ordering::Acquire) {
        return Ok(None);
    }
    let mut integration = LspIntegration::new()?;
    integration.set_language(language);
    integration.start_external_server_in_dir_with_markers(
        &server.resolved_path.to_string_lossy(),
        &server.args,
        &server.root_markers,
        Some(root),
    )?;
    if cancelled.load(Ordering::Acquire) {
        integration.stop_external_server();
        return Ok(None);
    }
    integration.status = LspServerStatus::Running(server.server_name);
    Ok(Some(integration))
}

/// Parses bounded JSONC server entries without joining command arguments into a shell string.
fn parse_server_settings(source: &str, root: &Path) -> Option<(Vec<LspServerConfig>, Vec<String>)> {
    let document = JsoncParser.parse(source).ok()?;
    let servers = document
        .get("lsp.servers")
        .or_else(|| document.get("lsp")?.get("servers"))?
        .as_array()?;
    let mut out = Vec::new();
    let mut claimed = Vec::new();
    for entry in servers.iter().take(64) {
        let executable = entry
            .get("executable")
            .or_else(|| entry.get("command"))
            .and_then(JsonValue::as_str);
        let name = entry
            .get("name")
            .or_else(|| entry.get("id"))
            .and_then(JsonValue::as_str)
            .or(executable);
        let Some(name) = name.filter(|name| !name.trim().is_empty()) else {
            continue;
        };
        claimed.push(name.to_owned());
        if entry
            .get("autoStart")
            .is_some_and(|value| value.as_bool() != Some(true))
        {
            continue;
        }
        let Some(executable) = executable else {
            continue;
        };
        if executable.trim().is_empty() || executable.contains('\0') {
            continue;
        }
        let (Some(args), Some(languages)) = (
            string_array(entry.get("args")),
            string_array(entry.get("languages")),
        ) else {
            continue;
        };
        let Some(root_markers) = string_array(
            entry
                .get("rootMarkers")
                .or_else(|| entry.get("root_markers")),
        ) else {
            continue;
        };
        let path = Path::new(executable);
        let program = if !path.is_absolute() && executable.contains(['/', '\\']) {
            root.join(path).to_string_lossy().into_owned()
        } else {
            executable.to_owned()
        };
        out.push(
            LspServerConfig::new(name, program)
                .with_args(args)
                .with_languages(languages)
                .with_root_markers(root_markers),
        );
    }
    Some((out, claimed))
}

/// Rejects malformed vectors and embedded NULs instead of silently changing arguments.
fn string_array(value: Option<&JsonValue>) -> Option<Vec<String>> {
    let Some(value) = value else {
        return Some(Vec::new());
    };
    let items = value.as_array()?;
    if items.len() > 128 {
        return None;
    }
    items
        .iter()
        .map(|item| {
            item.as_str()
                .filter(|text| !text.contains('\0'))
                .map(str::to_owned)
        })
        .collect()
}

#[cfg(test)]
mod tests;
