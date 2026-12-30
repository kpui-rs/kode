// @author kongweiguang
#![deny(unsafe_code)]

//! Per-language LSP enable/disable, running-server inspection, and targeted restart helpers.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use kode_lsp::LspLifecycleState;

use super::discovery::{resolve_language_server_with_plugins, resolve_project_root};
use super::{KodeWorkbench, LaunchIdentity, LaunchOutcome};
use crate::workbench_app::lsp::hub_bridge::LspPoolKey;
use crate::workbench_app::lsp::{LspIntegration, LspServerStatus};

impl KodeWorkbench {
    /// Hydrates per-language LSP toggles and formatter settings and refreshes probe state.
    pub(crate) fn sync_lsp_catalog_for_settings(&mut self, enabled: bool, source: &str) {
        let lang_cfg =
            crate::workbench_app::shell_state::lsp_config::LspLanguageConfig::hydrate_from_jsonc(
                source,
            );
        let fmt_cfg =
            crate::workbench_app::shell_state::lsp_config::FormatterConfig::hydrate_from_jsonc(
                source,
            );
        self.lsp_auto.disabled_languages = lang_cfg.disabled_languages;
        self.lsp_auto
            .formatter
            .set_format_on_save(fmt_cfg.format_on_save);
        if let Some(active_lang) = self.lsp_identity().map(|id| id.language)
            && self
                .lsp_auto
                .disabled_languages
                .contains(&active_lang.to_ascii_lowercase())
        {
            if let Some(active_key) = self.lsp_auto.pool.active_key().cloned() {
                self.lsp_auto.pool.set_active_key(None);
                let _ = self.lsp_auto.pool.take_parked(&active_key);
            }
            self.lsp.stop_external_server();
            self.lsp.set_lifecycle(LspLifecycleState::Stopped);
        }
        self.refresh_lsp_catalog_probes(enabled);
    }

    /// Updates in-memory catalog flags and schedules background `PATH` probes when enabled.
    pub(super) fn refresh_lsp_catalog_probes(&mut self, enabled: bool) {
        let running = self.running_lsp_server_names();
        self.lsp_auto
            .manager
            .refresh_flags_in_memory(enabled, &running, &self.lsp_auto.disabled_languages);
        if enabled {
            self.lsp_auto.manager.request_probe(
                enabled,
                running,
                self.lsp_auto.disabled_languages.clone(),
            );
            self.lsp_auto.formatter.request_probe();
        }
    }

    /// Returns the cached non-blocking LSP catalog snapshot for Settings emission.
    #[must_use]
    pub(crate) const fn lsp_manager_snapshot(
        &self,
    ) -> &crate::workbench_app::services::lsp_manager::LspManagerSnapshot {
        self.lsp_auto.manager.snapshot()
    }

    /// Returns the cached non-blocking formatter catalog snapshot for Settings emission.
    #[must_use]
    pub(crate) const fn formatter_snapshot(
        &self,
    ) -> &crate::workbench_app::services::format_service::FormatServiceSnapshot {
        self.lsp_auto.formatter.snapshot()
    }

    /// Schedules background `PATH` probes for Settings -> Language Servers and Formatting.
    ///
    /// Runs asynchronously regardless of `lsp.enabled` so Settings displays accurate install
    /// availability without blocking the UI thread or spawning language server binaries.
    pub(crate) fn request_settings_catalog_probes(&mut self) {
        let running = self.running_lsp_server_names();
        self.lsp_auto.manager.request_probe(
            self.lsp_auto.enabled,
            running,
            self.lsp_auto.disabled_languages.clone(),
        );
        self.lsp_auto.formatter.request_probe();
        self.notify_wake();
    }

    /// Starts one cancellable background LSP server installer job.
    pub(crate) fn start_lsp_server_install(&mut self, server_name: &str) -> Result<(), String> {
        let result = self.lsp_auto.manager.start_server_install(server_name);
        self.notify_wake();
        result
    }

    /// Cancels an active LSP server installer job, if any.
    pub(crate) fn cancel_lsp_server_install(&mut self) {
        self.lsp_auto.manager.cancel_install();
        self.notify_wake();
    }

    /// Starts one cancellable background formatter installer job.
    pub(crate) fn start_formatter_install(&mut self, formatter_id: &str) -> Result<(), String> {
        let result = self.lsp_auto.formatter.start_formatter_install(formatter_id);
        self.notify_wake();
        result
    }

    /// Cancels an active formatter installer job, if any.
    pub(crate) fn cancel_formatter_install(&mut self) {
        self.lsp_auto.formatter.cancel_install();
        self.notify_wake();
    }

    /// Returns whether LSP auto-start is currently enabled globally.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn is_lsp_auto_enabled(&self) -> bool {
        self.lsp_auto.enabled
    }

    /// Returns a snapshot of currently disabled language IDs.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn disabled_lsp_languages(&self) -> &BTreeSet<String> {
        &self.lsp_auto.disabled_languages
    }

    /// Returns the raw active document ID for revision-guarded async formatting.
    #[must_use]
    pub(crate) fn active_document_id_raw(&self) -> Option<u64> {
        self.registry
            .active_document_id()
            .map(kode_core::services::DocumentId::raw)
    }

    /// Returns whether the active LSP server supports document formatting.
    #[must_use]
    pub(crate) fn lsp_supports_document_formatting(&self) -> bool {
        self.lsp.supports_document_formatting()
    }

    /// Launches a non-blocking external formatter job and wakes the UI on completion.
    pub(crate) fn start_external_format_async(
        &mut self,
        request: crate::workbench_app::services::format_service::ExternalFormatRequest,
    ) -> Result<u64, String> {
        self.lsp_auto.formatter.start_external_format(request)
    }

    /// Drains the newest non-superseded external formatter result without blocking.
    pub(crate) fn poll_external_format_result(
        &mut self,
    ) -> Option<crate::workbench_app::services::format_service::ExternalFormatResult> {
        self.lsp_auto.formatter.poll_format_result()
    }

    /// Returns whether an asynchronous external format job is still running.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn is_external_format_pending(&self) -> bool {
        self.lsp_auto.formatter.is_format_pending()
    }

    /// Enables or disables language server startup for one language without stopping unrelated ones.
    #[cfg(test)]
    pub(crate) fn set_lsp_language_enabled(&mut self, language: &str, enabled: bool) {
        let lang = language.trim().to_ascii_lowercase();
        if lang.is_empty() {
            return;
        }
        if enabled {
            self.lsp_auto.disabled_languages.remove(&lang);
            self.lsp_auto.attempted_missing.clear();
            self.lsp_auto.attempted_failed.clear();
            self.lsp_auto.identity_to_key.clear();
            self.lsp_auto.last_failed_identities.clear();
            self.request_lsp_auto_start();
        } else {
            self.lsp_auto.disabled_languages.insert(lang.clone());
            if let Some(pending) = &self.lsp_auto.pending
                && pending.identity.language.eq_ignore_ascii_case(&lang)
            {
                pending.cancelled.store(true, Ordering::Release);
            }
            let active_matches = self
                .lsp_identity()
                .is_some_and(|id| id.language.eq_ignore_ascii_case(&lang));
            if active_matches {
                if let Some(active_key) = self.lsp_auto.pool.active_key().cloned() {
                    self.lsp_auto.pool.set_active_key(None);
                    let _ = self.lsp_auto.pool.take_parked(&active_key);
                }
                self.lsp.stop_external_server();
                self.lsp.set_lifecycle(LspLifecycleState::Stopped);
            }
        }
        let running = self.running_lsp_server_names();
        self.lsp_auto.manager.refresh_flags_in_memory(
            self.lsp_auto.enabled,
            &running,
            &self.lsp_auto.disabled_languages,
        );
        self.notify_wake();
    }

    /// Returns the logical server names currently running (active only).
    #[must_use]
    pub(crate) fn running_lsp_server_names(&self) -> Vec<String> {
        match self.lsp.server_status() {
            LspServerStatus::Running(name) if self.lsp.is_external_running() => vec![name.clone()],
            _ => Vec::new(),
        }
    }

    /// Restarts the active language server when it serves `server_name` or re-probes cleanly.
    pub(crate) fn restart_lsp_server(&mut self, server_name: &str) {
        self.lsp_auto.crash_attempts = 0;
        self.lsp_auto.retry_at = None;
        self.lsp_auto.attempted_failed.clear();
        self.lsp_auto.attempted_missing.clear();
        self.lsp_auto.identity_to_key.clear();
        self.lsp_auto.last_failed_identities.clear();
        let active_matches = matches!(
            self.lsp.server_status(),
            LspServerStatus::Running(name) if name == server_name
        );
        if active_matches {
            self.restart_lsp();
        } else if self.lsp_auto.enabled {
            self.request_lsp_auto_start();
            self.notify_wake();
        }
    }
}

/// Runs server discovery, root-marker probing, pool lookup, and stdio handshake off the UI thread.
pub(super) fn discover_and_start_worker(
    identity: &LaunchIdentity,
    user_settings: &str,
    dynamic_servers: &[kode_lsp::DynamicLspServerSpec],
    attempted_failed: &BTreeSet<LspPoolKey>,
    parked_keys: &BTreeSet<LspPoolKey>,
    active_key: Option<&LspPoolKey>,
    cancelled: &AtomicBool,
) -> LaunchOutcome {
    if cancelled.load(Ordering::Acquire) {
        return LaunchOutcome::MissingServer;
    }
    let Some(server) = resolve_language_server_with_plugins(
        &identity.workspace_root,
        &identity.language,
        user_settings,
        dynamic_servers,
    ) else {
        return LaunchOutcome::MissingServer;
    };
    let project_root = resolve_project_root(
        &identity.workspace_root,
        Some(&identity.doc_path),
        &server.root_markers,
    );
    let target_key = LspPoolKey::new(&server.server_name, &project_root);
    if active_key == Some(&target_key) {
        return LaunchOutcome::AlreadyActive(target_key);
    }
    if attempted_failed.contains(&target_key) {
        return LaunchOutcome::SkippedFailed(target_key);
    }
    if parked_keys.contains(&target_key) {
        return LaunchOutcome::UseParked(target_key);
    }
    let outcome = start_resolved_server(
        &server,
        &identity.workspace_root,
        Some(&identity.doc_path),
        &identity.language,
        cancelled,
    );
    LaunchOutcome::Started {
        pool_key: target_key,
        outcome: outcome.map(|opt| opt.map(Box::new)),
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
pub(super) fn launch_for_language(
    root: &Path,
    language: &str,
    user_source: &str,
    cancelled: &AtomicBool,
) -> Result<Option<LspIntegration>, String> {
    let Some(server) = resolve_language_server_with_plugins(root, language, user_source, &[]) else {
        return Ok(None);
    };
    start_resolved_server(&server, root, None, language, cancelled)
}
