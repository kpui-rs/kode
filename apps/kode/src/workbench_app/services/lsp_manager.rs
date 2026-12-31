// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking background LSP binary probe and cancellable one-click installer service.
//!
//! Keeps PATH probing and package-manager execution off the UI thread while maintaining
//! a bounded log ring and automatically re-probing after a successful installation.

use std::collections::BTreeSet;
use std::env;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use kode_lsp::{
    InstallEvent, InstallHandle, InstallRequest, LspCatalogEntry, LspInstallState,
    PRIMARY_LSP_SERVERS, probe_primary_catalog, resolve_python_installer, start_install,
};

use crate::fixture::host::AsyncWakeHandle;

/// Bounded capacity for background LSP PATH probe results.
const LSP_PROBE_CHANNEL_CAP: usize = 64;

/// UI-ready snapshot for one active or most recent one-click installation job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveInstallSnapshot {
    pub(crate) target: String,
    pub(crate) command: String,
    pub(crate) running: bool,
    pub(crate) recent_lines: Vec<String>,
    pub(crate) error: Option<String>,
}

/// Complete read-only state projected into `pages_lsp::emit_lsp_page`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LspManagerSnapshot {
    pub(crate) entries: Vec<LspCatalogEntry>,
    /// Cached `PATH` probe results preserved independently of master/per-language toggles so
    /// toggling draft `lsp.enabled` ON resolves rows immediately instead of sticking on `Checking`.
    pub(crate) resolved_paths: Vec<(&'static str, Option<PathBuf>)>,
    pub(crate) probing: bool,
    pub(crate) active_install: Option<ActiveInstallSnapshot>,
    pub(crate) last_message: Option<String>,
}

impl LspManagerSnapshot {
    /// Returns whether at least one background `PATH` probe has completed.
    #[must_use]
    pub(crate) fn has_resolved_paths(&self) -> bool {
        !self.resolved_paths.is_empty()
    }

    /// Maps cached `PATH` detection for `server_name` into an enabled catalog state, or
    /// `Checking` when the initial probe has not finished yet.
    #[must_use]
    pub(crate) fn resolved_state_from(
        resolved_paths: &[(&'static str, Option<PathBuf>)],
        server_name: &str,
    ) -> LspInstallState {
        if let Some((_, found)) = resolved_paths.iter().find(|(name, _)| *name == server_name) {
            return match found {
                Some(path) => LspInstallState::Installed(path.clone()),
                None => LspInstallState::NotInstalled,
            };
        }
        LspInstallState::Checking
    }
}

/// Coordinates background catalog probing and a single cancellable installer worker.
#[derive(Debug, Default)]
pub(crate) struct LspProbeService {
    snapshot: LspManagerSnapshot,
    pending_probe: Option<Receiver<Vec<LspCatalogEntry>>>,
    probe_dirty: bool,
    active_installer: Option<InstallHandle>,
    last_master_enabled: bool,
    last_running_servers: Vec<String>,
    last_disabled_languages: BTreeSet<String>,
    wake: Option<AsyncWakeHandle>,
}

impl LspProbeService {
    /// Creates an idle probe service without spawning any threads or processes.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Attaches a UI wake handle signaled as soon as background catalog probing completes.
    pub(crate) fn set_wake_handle(&mut self, wake: AsyncWakeHandle) {
        self.wake = Some(wake);
    }

    /// Returns the latest non-blocking snapshot for UI emission.
    #[must_use]
    pub(crate) const fn snapshot(&self) -> &LspManagerSnapshot {
        &self.snapshot
    }

    /// Schedules a non-blocking background `PATH` probe for the 9 primary language servers.
    ///
    /// Never spawns language server binaries; only checks file existence on `PATH`.
    pub(crate) fn request_probe(
        &mut self,
        master_enabled: bool,
        running_servers: Vec<String>,
        disabled_languages: BTreeSet<String>,
    ) {
        self.last_master_enabled = master_enabled;
        self.last_running_servers = running_servers.clone();
        self.last_disabled_languages = disabled_languages;
        if self.pending_probe.is_some() {
            self.probe_dirty = true;
            return;
        }
        let (tx, rx) = mpsc::sync_channel(LSP_PROBE_CHANNEL_CAP);
        let wake = self.wake.clone();
        let spawned = thread::Builder::new()
            .name("kode-lsp-probe".to_owned())
            .spawn(move || {
                let path_var = env::var_os("PATH");
                let pathext_var = env::var_os("PATHEXT");
                // Probe with master enabled and no disabled languages so binary detection results
                // are retained even when LSP starts OFF and can satisfy draft toggles instantly.
                let entries = probe_primary_catalog(
                    path_var.as_deref(),
                    pathext_var.as_deref(),
                    true,
                    &running_servers,
                    &BTreeSet::new(),
                );
                let _ = tx.try_send(entries);
                if let Some(wake) = wake {
                    wake.notify();
                }
            });
        match spawned {
            Ok(_) => {
                self.pending_probe = Some(rx);
                self.snapshot.probing = true;
            }
            Err(error) => {
                self.snapshot.probing = false;
                self.snapshot.last_message = Some(format!("LSP probe failed: {error}"));
            }
        }
    }

    /// Updates cached entries immediately after toggling master/per-language flags without I/O.
    pub(crate) fn refresh_flags_in_memory(
        &mut self,
        master_enabled: bool,
        running_servers: &[String],
        disabled_languages: &BTreeSet<String>,
    ) {
        self.last_master_enabled = master_enabled;
        self.last_running_servers = running_servers.to_vec();
        self.last_disabled_languages = disabled_languages.clone();
        for entry in &mut self.snapshot.entries {
            let lang_enabled = !entry
                .languages
                .iter()
                .all(|lang| disabled_languages.contains(*lang));
            entry.enabled = lang_enabled;
            let is_running = running_servers
                .iter()
                .any(|running| running == entry.server_name);
            let is_installing = self
                .active_installer
                .as_ref()
                .is_some_and(|handle| !handle.is_finished() && handle.target() == entry.server_name);
            if is_installing {
                entry.state = LspInstallState::Installing;
            } else if !master_enabled || !lang_enabled {
                entry.state = LspInstallState::Disabled;
            } else if is_running && !entry.state.is_running() {
                let path = entry
                    .state
                    .resolved_path()
                    .cloned()
                    .unwrap_or_else(|| entry.server_name.into());
                entry.state = LspInstallState::Running(path);
            } else if matches!(entry.state, LspInstallState::Disabled) {
                entry.state = self
                    .snapshot
                    .resolved_paths
                    .iter()
                    .find(|(name, _)| *name == entry.server_name)
                    .map_or(LspInstallState::Checking, |(_, found)| match found {
                        Some(path) => LspInstallState::Installed(path.clone()),
                        None => LspInstallState::NotInstalled,
                    });
            }
        }
    }

    /// Starts one cancellable background installer for a cataloged server name.
    pub(crate) fn start_server_install(&mut self, server_name: &str) -> Result<(), String> {
        if self
            .active_installer
            .as_ref()
            .is_some_and(|handle| !handle.is_finished())
        {
            return Err("another installation is already running".to_owned());
        }
        let spec = kode_lsp::BUILTIN_SERVERS
            .iter()
            .find(|spec| spec.server_name == server_name && PRIMARY_LSP_SERVERS.contains(&spec.server_name))
            .ok_or_else(|| format!("unknown language server '{server_name}'"))?;
        if spec.install_argv.is_empty() {
            return Err(format!("manual installation required: {}", spec.install_hint));
        }
        let argv = build_installer_argv(spec.server_name, spec.install_argv);
        let request = InstallRequest::new(
            spec.server_name,
            spec.languages.first().copied().unwrap_or(""),
            argv.clone(),
        );
        let handle = start_install(request)?;
        self.snapshot.active_install = Some(ActiveInstallSnapshot {
            target: spec.server_name.to_owned(),
            command: argv.join(" "),
            running: true,
            recent_lines: Vec::new(),
            error: None,
        });
        for entry in &mut self.snapshot.entries {
            if entry.server_name == server_name {
                entry.state = LspInstallState::Installing;
            }
        }
        self.active_installer = Some(handle);
        Ok(())
    }

    /// Cancels the currently running installation process tree, if any.
    pub(crate) fn cancel_install(&mut self) {
        if let Some(handle) = &self.active_installer {
            handle.cancel();
        }
    }

    /// Polls probe and installer channels without blocking; returns `true` if UI state changed.
    pub(crate) fn poll(&mut self) -> bool {
        let mut changed = self.poll_probe();
        changed |= self.poll_installer();
        changed
    }

    fn poll_probe(&mut self) -> bool {
        let Some(rx) = &self.pending_probe else {
            return false;
        };
        match rx.try_recv() {
            Ok(mut entries) => {
                self.pending_probe = None;
                self.snapshot.probing = false;
                self.snapshot.resolved_paths = entries
                    .iter()
                    .map(|entry| (entry.server_name, entry.state.resolved_path().cloned()))
                    .collect();
                self.apply_latest_flags(&mut entries);
                self.snapshot.entries = entries;
                if self.probe_dirty {
                    self.probe_dirty = false;
                    let master = self.last_master_enabled;
                    let running = self.last_running_servers.clone();
                    let disabled = self.last_disabled_languages.clone();
                    self.request_probe(master, running, disabled);
                }
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.pending_probe = None;
                self.snapshot.probing = false;
                if self.probe_dirty {
                    self.probe_dirty = false;
                    let master = self.last_master_enabled;
                    let running = self.last_running_servers.clone();
                    let disabled = self.last_disabled_languages.clone();
                    self.request_probe(master, running, disabled);
                }
                true
            }
        }
    }

    fn apply_latest_flags(&self, entries: &mut [LspCatalogEntry]) {
        let installing_target = self
            .active_installer
            .as_ref()
            .filter(|h| !h.is_finished())
            .map(InstallHandle::target);
        for entry in entries {
            let lang_enabled = !entry
                .languages
                .iter()
                .all(|lang| self.last_disabled_languages.contains(*lang));
            entry.enabled = lang_enabled;
            let is_running = self
                .last_running_servers
                .iter()
                .any(|running| running == entry.server_name);
            if installing_target == Some(entry.server_name) {
                entry.state = LspInstallState::Installing;
            } else if !self.last_master_enabled || !lang_enabled {
                entry.state = LspInstallState::Disabled;
            } else if is_running && !entry.state.is_running() {
                let path = entry
                    .state
                    .resolved_path()
                    .cloned()
                    .unwrap_or_else(|| entry.server_name.into());
                entry.state = LspInstallState::Running(path);
            }
        }
    }

    fn poll_installer(&mut self) -> bool {
        let Some(handle) = self.active_installer.as_mut() else {
            return false;
        };
        let events = handle.poll();
        if events.is_empty() {
            return false;
        }
        let mut re_probe = false;
        for event in events {
            match event {
                InstallEvent::Started { target, command } => {
                    self.snapshot.active_install = Some(ActiveInstallSnapshot {
                        target,
                        command,
                        running: true,
                        recent_lines: Vec::new(),
                        error: None,
                    });
                }
                InstallEvent::Output { line, .. } => {
                    if let Some(active) = self.snapshot.active_install.as_mut() {
                        if active.recent_lines.len() >= 12 {
                            active.recent_lines.remove(0);
                        }
                        active.recent_lines.push(line);
                    }
                }
                InstallEvent::Finished {
                    target,
                    success,
                    error,
                    ..
                } => {
                    if let Some(active) = self.snapshot.active_install.as_mut() {
                        active.running = false;
                        active.error = error.clone();
                    }
                    self.snapshot.last_message = if success {
                        re_probe = true;
                        Some(format!("Installed {target}"))
                    } else {
                        for entry in &mut self.snapshot.entries {
                            if entry.server_name == target {
                                entry.state = LspInstallState::Error(
                                    error.clone().unwrap_or_else(|| "install failed".to_owned()),
                                );
                            }
                        }
                        error
                    };
                }
                InstallEvent::Cancelled { target } => {
                    if let Some(active) = self.snapshot.active_install.as_mut() {
                        active.running = false;
                        active.error = Some("Cancelled".to_owned());
                    }
                    self.snapshot.last_message = Some(format!("Cancelled install for {target}"));
                    re_probe = true;
                }
            }
        }
        if handle.is_finished() {
            self.active_installer = None;
        }
        if re_probe {
            let master = self.last_master_enabled;
            let running = self.last_running_servers.clone();
            let disabled = self.last_disabled_languages.clone();
            self.request_probe(master, running, disabled);
        }
        true
    }
}

/// Probes enabled plugin-contributed LSP servers against an explicit `PATH` and `PATHEXT`.
#[cfg(test)]
#[must_use]
pub(crate) fn probe_dynamic_servers(
    dynamic_tools: &kode_lsp::DynamicToolCatalog,
    path_var: Option<&std::ffi::OsStr>,
    pathext_var: Option<&std::ffi::OsStr>,
    master_enabled: bool,
    running_servers: &[String],
    disabled_languages: &BTreeSet<String>,
) -> Vec<(kode_lsp::DynamicLspServerSpec, LspInstallState)> {
    dynamic_tools.probe_lsp_servers(path_var, pathext_var, master_enabled, running_servers, disabled_languages)
}

/// Adapts Python installer argv to `uv`, `pipx`, or `pip` based on current `PATH`.
fn build_installer_argv(server_name: &str, default_argv: &[&str]) -> Vec<String> {
    if server_name == "pyright" {
        let path_var = env::var_os("PATH");
        let pathext_var = env::var_os("PATHEXT");
        return resolve_python_installer("basedpyright", path_var.as_deref(), pathext_var.as_deref());
    }
    default_argv.iter().map(|part| (*part).to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn background_probe_completes_without_blocking_and_populates_nine_servers() {
        let mut service = LspProbeService::new();
        service.request_probe(false, Vec::new(), BTreeSet::new());
        assert!(service.snapshot().probing);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && service.snapshot().probing {
            let _ = service.poll();
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!service.snapshot().probing);
        assert_eq!(service.snapshot().entries.len(), PRIMARY_LSP_SERVERS.len());
        assert!(
            service
                .snapshot()
                .entries
                .iter()
                .all(|entry| entry.state == LspInstallState::Disabled)
        );
        assert_eq!(
            service.snapshot().resolved_paths.len(),
            PRIMARY_LSP_SERVERS.len()
        );
        // Flipping master ON resolves every row immediately out of Checking from cached paths.
        service.refresh_flags_in_memory(true, &[], &BTreeSet::new());
        assert!(
            service
                .snapshot()
                .entries
                .iter()
                .all(|entry| matches!(
                    entry.state,
                    LspInstallState::Installed(_) | LspInstallState::NotInstalled
                ))
        );
    }

    #[test]
    fn unknown_server_install_returns_clear_error() {
        let mut service = LspProbeService::new();
        assert!(service.start_server_install("does-not-exist").is_err());
        service.cancel_install();
    }

    #[test]
    fn overlapping_probe_reapplies_latest_flags_and_requeues() {
        let mut service = LspProbeService::new();
        service.request_probe(true, Vec::new(), BTreeSet::new());
        let mut disabled = BTreeSet::new();
        disabled.insert("rust".to_owned());
        service.request_probe(true, vec!["gopls".to_owned()], disabled);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && (service.snapshot().probing || service.probe_dirty) {
            let _ = service.poll();
            thread::sleep(Duration::from_millis(10));
        }
        let entries = &service.snapshot().entries;
        let rust = entries.iter().find(|e| e.server_name == "rust-analyzer").unwrap();
        assert!(!rust.enabled);
        assert_eq!(rust.state, LspInstallState::Disabled);
        let go = entries.iter().find(|e| e.server_name == "gopls").unwrap();
        assert!(go.state.is_running());
    }
}
