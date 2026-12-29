// @author kongweiguang
#![deny(unsafe_code)]

//! Per-language LSP enable/disable, running-server inspection, and targeted restart helpers.

#[cfg(test)]
use std::sync::atomic::Ordering;

#[cfg(test)]
use kode_lsp::LspLifecycleState;

use super::KodeWorkbench;
use crate::workbench_app::lsp::LspServerStatus;

impl KodeWorkbench {
    /// Hydrates per-language LSP toggles and formatter settings and refreshes probe state.
    pub(super) fn sync_lsp_catalog_for_settings(&mut self, enabled: bool, source: &str) {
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
    #[cfg(test)]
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
