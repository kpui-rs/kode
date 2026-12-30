// @author kongweiguang
#![deny(unsafe_code)]

//! Controller facade delegating plugin lifecycle, discovery, and live proxy sync.

use std::path::PathBuf;
#[cfg(test)]
use std::sync::Arc;

use kode_core::plugins::PluginLifecycleEvent;

use super::KodeWorkbench;
use crate::workbench_app::services::plugin_service::{PluginFilterTab, PluginServiceSnapshot};
use crate::workbench_app::shell_state::plugins_config::PluginSettingsConfig;

impl KodeWorkbench {
    /// Returns the latest non-blocking plugin service snapshot reference for UI projection.
    #[must_use]
    pub(crate) fn plugin_snapshot(&self) -> &PluginServiceSnapshot {
        self.plugin_service.snapshot()
    }

    /// Returns a zero-copy `Arc` handle to the immutable plugin snapshot.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn plugin_snapshot_arc(&self) -> Arc<PluginServiceSnapshot> {
        self.plugin_service.snapshot_arc()
    }

    /// Returns the monotonic plugin registry publication generation for statusbar gating.
    #[must_use]
    pub(crate) fn plugin_generation(&self) -> u64 {
        self.plugin_service.generation()
    }

    /// Synchronizes plugin enable/disable preferences from `settings.jsonc` and rescans if needed.
    pub(crate) fn sync_plugins_from_settings(&mut self, jsonc_source: &str) {
        let cfg = PluginSettingsConfig::hydrate_from_jsonc(jsonc_source).to_core_config();
        let _ = self.plugin_service.reload_sync(&cfg);
        self.clear_lsp_discovery_caches();
        self.notify_wake();
    }

    /// Toggles a plugin immediately and updates active commands, status bar, menus, and tools.
    pub(crate) fn set_plugin_enabled(
        &mut self,
        id: &str,
        enabled: bool,
    ) -> Result<PluginLifecycleEvent, String> {
        let res = self.plugin_service.set_plugin_enabled(id, enabled);
        if res.is_ok() {
            self.clear_lsp_discovery_caches();
        }
        self.notify_wake();
        res
    }

    /// Selects the active filter chip in Settings -> Plugins.
    pub(crate) fn set_plugins_filter(&mut self, filter: PluginFilterTab) {
        self.plugin_service.set_filter(filter);
    }

    /// Selects a plugin row for inspection in the Settings -> Plugins detail pane.
    pub(crate) fn select_plugin(&mut self, id: String) {
        self.plugin_service.select_plugin(id);
    }

    /// Ensures the user plugins directory exists and opens it in the host file manager.
    pub(crate) fn open_plugins_folder(&self) -> Result<PathBuf, String> {
        self.plugin_service.open_plugins_folder()
    }

    /// Executes a live background plugin reload poll step.
    pub(crate) fn poll_plugins(&mut self) -> bool {
        let changed = self.plugin_service.poll();
        if changed {
            self.clear_lsp_discovery_caches();
        }
        changed
    }
}
