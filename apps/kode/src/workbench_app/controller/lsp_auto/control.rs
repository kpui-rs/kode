// @author kongweiguang
#![deny(unsafe_code)]

//! Per-language LSP enable/disable, running-server inspection, and targeted restart helpers.

#[cfg(test)]
use std::sync::atomic::Ordering;

use kode_lsp::LspLifecycleState;

use super::KodeWorkbench;
use crate::workbench_app::lsp::LspServerStatus;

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
    pub(crate) fn disabled_lsp_languages(&self) -> &std::collections::BTreeSet<String> {
        &self.lsp_auto.disabled_languages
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
