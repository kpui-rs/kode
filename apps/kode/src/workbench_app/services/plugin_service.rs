// @author kongweiguang
#![deny(unsafe_code)]

//! Live plugin discovery, background hot-reload, and decoupled host proxy wiring.

use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use kode_core::WorkbenchContributions;
use kode_core::plugins::{
    ActivePluginCommand, ActivePluginContextMenuItem, ActivePluginFormatter, ActivePluginLspServer,
    ActivePluginPanel, ActivePluginSettingsSection, ActivePluginStatusBarItem, ActivePluginTheme,
    CommandProxy, ContextMenuProxy, FormatterProxy, LanguageServerProxy, PanelProxy,
    PluginConfigState, PluginContributionSnapshot, PluginDescriptor, PluginId,
    PluginLifecycleEvent, PluginRegistry, PluginReloadReport, SettingsProxy, StatusBarProxy,
    ThemeProxy,
};
use kode_core::workbench::resolve_user_data_dir;
use kode_lsp::{DynamicFormatterSpec, DynamicLspServerSpec, DynamicToolCatalog};

use crate::theme::theme_catalog::{CatalogThemeEntry, PluginThemeSource, ThemeCatalogSnapshot};

/// Filter chip selection inside Settings -> Plugins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PluginFilterTab {
    #[default]
    All,
    Installed,
    Builtin,
    User,
}

/// Host-side proxy sink collecting all active plugin contributions into runtime catalogs.
#[derive(Clone, Debug, Default)]
pub(crate) struct WorkbenchPluginProxy {
    pub(crate) commands: Vec<ActivePluginCommand>,
    pub(crate) panels: Vec<ActivePluginPanel>,
    pub(crate) status_items: Vec<ActivePluginStatusBarItem>,
    pub(crate) context_menus: Vec<ActivePluginContextMenuItem>,
    pub(crate) themes: Vec<ActivePluginTheme>,
    pub(crate) settings_sections: Vec<ActivePluginSettingsSection>,
    pub(crate) tools: DynamicToolCatalog,
}

impl CommandProxy for WorkbenchPluginProxy {
    fn clear_commands(&mut self) { self.commands.clear(); }
    fn register_command(&mut self, command: &ActivePluginCommand) { self.commands.push(command.clone()); }
}

impl PanelProxy for WorkbenchPluginProxy {
    fn clear_panels(&mut self) { self.panels.clear(); }
    fn register_panel(&mut self, panel: &ActivePluginPanel) { self.panels.push(panel.clone()); }
}

impl StatusBarProxy for WorkbenchPluginProxy {
    fn clear_status_bar_items(&mut self) { self.status_items.clear(); }
    fn register_status_bar_item(&mut self, item: &ActivePluginStatusBarItem) { self.status_items.push(item.clone()); }
}

impl ContextMenuProxy for WorkbenchPluginProxy {
    fn clear_context_menu_items(&mut self) { self.context_menus.clear(); }
    fn register_context_menu_item(&mut self, item: &ActivePluginContextMenuItem) { self.context_menus.push(item.clone()); }
}

impl ThemeProxy for WorkbenchPluginProxy {
    fn clear_themes(&mut self) { self.themes.clear(); }
    fn register_theme(&mut self, theme: &ActivePluginTheme) { self.themes.push(theme.clone()); }
}

impl LanguageServerProxy for WorkbenchPluginProxy {
    fn clear_lsp_servers(&mut self) {
        self.tools.lsp_servers.clear();
    }
    fn register_lsp_server(&mut self, server: &ActivePluginLspServer) {
        self.tools.lsp_servers.push(DynamicLspServerSpec {
            plugin_id: server.plugin_id.as_str().to_owned(),
            server_name: server.server_name.clone(),
            display_label: server.display_label.clone(),
            languages: server.languages.clone(),
            executables: server.executables.clone(),
            args: server.args.clone(),
            install_hint: server.install_hint.clone(),
            config_section: server.config_section.clone(),
        });
    }
}

impl FormatterProxy for WorkbenchPluginProxy {
    fn clear_formatters(&mut self) {
        self.tools.formatters.clear();
    }
    fn register_formatter(&mut self, formatter: &ActivePluginFormatter) {
        self.tools.formatters.push(DynamicFormatterSpec {
            plugin_id: formatter.plugin_id.as_str().to_owned(),
            formatter_id: formatter.formatter_id.clone(),
            display_label: formatter.display_label.clone(),
            languages: formatter.languages.clone(),
            executable: formatter.executable.clone(),
            args: formatter.args.clone(),
            stdin_mode: DynamicFormatterSpec::parse_stdin_mode(&formatter.stdin_mode),
        });
    }
}

impl SettingsProxy for WorkbenchPluginProxy {
    fn clear_settings_sections(&mut self) {
        self.settings_sections.clear();
    }
    fn register_settings_section(&mut self, section: &ActivePluginSettingsSection) {
        self.settings_sections.push(section.clone());
    }
}

/// Read-only snapshot projected into `RenderContext` for Settings, Palette, `StatusBar`, and Menus.
#[derive(Clone, Debug)]
pub(crate) struct PluginServiceSnapshot {
    pub(crate) generation: u64,
    pub(crate) descriptors: Vec<PluginDescriptor>,
    pub(crate) contributions: Arc<PluginContributionSnapshot>,
    pub(crate) theme_catalog: Arc<ThemeCatalogSnapshot>,
    pub(crate) tools: Arc<DynamicToolCatalog>,
    pub(crate) diagnostics: Vec<String>,
    pub(crate) user_plugins_dir: Option<PathBuf>,
    pub(crate) workspace_plugins_dir: Option<PathBuf>,
    pub(crate) workspace_plugins_dir_exists: bool,
    pub(crate) scanning: bool,
    pub(crate) selected_id: Option<String>,
    pub(crate) filter: PluginFilterTab,
    pub(crate) last_message: Option<String>,
}

impl Default for PluginServiceSnapshot {
    fn default() -> Self {
        Self {
            generation: 0,
            descriptors: Vec::new(),
            contributions: Arc::new(PluginContributionSnapshot::default()),
            theme_catalog: Arc::new(ThemeCatalogSnapshot::default()),
            tools: Arc::new(DynamicToolCatalog::default()),
            diagnostics: Vec::new(),
            user_plugins_dir: None,
            workspace_plugins_dir: None,
            workspace_plugins_dir_exists: false,
            scanning: false,
            selected_id: None,
            filter: PluginFilterTab::All,
            last_message: None,
        }
    }
}

impl PluginServiceSnapshot {
    /// Filters descriptors by active chip and optional case-insensitive search query.
    #[must_use]
    pub(crate) fn filtered_descriptors(&self, query: &str) -> Vec<&PluginDescriptor> {
        let needle = query.trim().to_ascii_lowercase();
        self.descriptors
            .iter()
            .filter(|desc| match self.filter {
                PluginFilterTab::All => true,
                PluginFilterTab::Installed => !desc.source.is_builtin(),
                PluginFilterTab::Builtin => desc.source.is_builtin(),
                PluginFilterTab::User => desc.source.is_user(),
            })
            .filter(|desc| {
                needle.is_empty()
                    || desc.manifest.id.as_str().contains(&needle)
                    || desc.manifest.name.to_ascii_lowercase().contains(&needle)
                    || desc
                        .manifest
                        .description
                        .to_ascii_lowercase()
                        .contains(&needle)
            })
            .collect()
    }

    /// Returns the currently selected descriptor, falling back to the first visible plugin.
    #[must_use]
    pub(crate) fn selected_descriptor(&self) -> Option<&PluginDescriptor> {
        if let Some(id) = self.selected_id.as_deref()
            && let Some(found) = self
                .descriptors
                .iter()
                .find(|d| d.manifest.id.as_str() == id)
        {
            return Some(found);
        }
        self.descriptors.first()
    }

    /// Returns the active command matching `command_id` (or `<plugin_id>:<command_id>`).
    #[must_use]
    pub(crate) fn find_active_command(&self, command_id: &str) -> Option<&ActivePluginCommand> {
        self.contributions.commands.iter().find(|cmd| {
            cmd.id == command_id
                || format!("{}:{}", cmd.plugin_id, cmd.id) == command_id
        })
    }

    /// Returns active plugin-contributed themes loaded under root confinement.
    #[must_use]
    pub(crate) fn plugin_themes(&self) -> Vec<&CatalogThemeEntry> {
        self.theme_catalog.plugin_entries().collect()
    }

    /// Returns the active plugin-contributed theme at `idx` in deterministic sorted order.
    #[must_use]
    pub(crate) fn plugin_theme_at(&self, idx: usize) -> Option<&CatalogThemeEntry> {
        self.theme_catalog.plugin_entries().nth(idx)
    }

    /// Looks up an active plugin-contributed theme by its catalog ID (`plugin:<pid>:<tid>`).
    #[must_use]
    pub(crate) fn find_plugin_theme(&self, id: &str) -> Option<&CatalogThemeEntry> {
        id.starts_with("plugin:").then(|| self.theme_catalog.entries.get(id)).flatten()
    }

    /// Returns the live overlay of plugin-contributed LSP servers and formatters.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn dynamic_tools(&self) -> &DynamicToolCatalog { &self.tools }
}

/// Returns whether a loaded plugin theme palette declares or inherits dark polarity.
#[must_use]
pub(crate) fn is_plugin_theme_dark(entry: &CatalogThemeEntry) -> bool {
    entry.palette.raw.dark
}

type ReloadOutcome = (PluginRegistry, PluginReloadReport);

/// Coordinates `PluginRegistry`, background reloads, and `WorkbenchContributions` sync.
#[derive(Debug)]
pub(crate) struct PluginService {
    registry: PluginRegistry,
    contributions_hub: WorkbenchContributions,
    proxy: WorkbenchPluginProxy,
    base_theme_catalog: ThemeCatalogSnapshot,
    snapshot: Arc<PluginServiceSnapshot>,
    user_plugins_dir: Option<PathBuf>,
    workspace_plugins_dir: Option<PathBuf>,
    safe_mode: bool,
    pending_reload: Option<Receiver<ReloadOutcome>>,
    #[cfg(test)]
    scan_count: u64,
    #[cfg(test)]
    snapshot_rebuild_count: u64,
}

impl PluginService {
    /// Creates a plugin service seeded with built-ins and performs an initial confined scan.
    #[must_use]
    pub(crate) fn new(
        workspace_root: Option<&Path>,
        config: &PluginConfigState,
        safe_mode: bool,
    ) -> Self {
        let user_plugins_dir = resolve_user_data_dir().map(|dir| dir.join("plugins"));
        let workspace_plugins_dir = workspace_root.map(|root| root.join(".kode").join("plugins"));
        Self::with_dirs(user_plugins_dir, workspace_plugins_dir, config, safe_mode)
    }

    /// Creates a plugin service pinned to explicit plugin directories (ideal for tests).
    #[must_use]
    pub(crate) fn with_dirs(
        user_plugins_dir: Option<PathBuf>,
        workspace_plugins_dir: Option<PathBuf>,
        config: &PluginConfigState,
        safe_mode: bool,
    ) -> Self {
        let mut service = Self {
            registry: PluginRegistry::new(),
            contributions_hub: WorkbenchContributions::with_builtins(),
            proxy: WorkbenchPluginProxy::default(),
            base_theme_catalog: ThemeCatalogSnapshot::load(None),
            snapshot: Arc::new(PluginServiceSnapshot::default()),
            user_plugins_dir,
            workspace_plugins_dir,
            safe_mode,
            pending_reload: None,
            #[cfg(test)]
            scan_count: 0,
            #[cfg(test)]
            snapshot_rebuild_count: 0,
        };
        let _ = service.reload_sync(config);
        service
    }

    /// Returns the latest non-blocking snapshot reference for UI emission.
    #[must_use]
    pub(crate) fn snapshot(&self) -> &PluginServiceSnapshot { &self.snapshot }

    /// Returns the live host proxy sink (commands, menus, themes, and dynamic tools).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn proxy(&self) -> &WorkbenchPluginProxy { &self.proxy }

    /// Returns the active plugin-contributed LSP server and formatter catalog overlay.
    #[must_use]
    pub(crate) fn dynamic_tools(&self) -> &DynamicToolCatalog { &self.proxy.tools }

    /// Shares the immutable snapshot via `Arc::clone` without copying descriptors or vectors.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn snapshot_arc(&self) -> Arc<PluginServiceSnapshot> { Arc::clone(&self.snapshot) }

    /// Returns the registry publication generation, unchanged by UI filter or selection edits.
    #[must_use]
    pub(crate) fn generation(&self) -> u64 { self.snapshot.generation }

    /// Returns cumulative filesystem scans and snapshot rebuilds for hot-path tests.
    #[cfg(test)]
    pub(crate) const fn stats(&self) -> (u64, u64) { (self.scan_count, self.snapshot_rebuild_count) }

    /// Performs a synchronous confined scan and atomically updates all host proxies.
    pub(crate) fn reload_sync(&mut self, config: &PluginConfigState) -> PluginReloadReport {
        #[cfg(test)]
        { self.scan_count = self.scan_count.saturating_add(1); }
        let report = self.registry.reload(
            self.user_plugins_dir.as_deref(), self.workspace_plugins_dir.as_deref(), config, self.safe_mode,
        );
        self.sync_outputs(None, false, Some(&report));
        report
    }

    /// Drains a completed background scan without blocking the UI thread.
    pub(crate) fn poll(&mut self) -> bool {
        let Some(rx) = self.pending_reload.as_ref() else { return false; };
        match rx.try_recv() {
            Ok((next_registry, report)) => {
                self.pending_reload = None;
                self.registry = next_registry;
                let msg = format!("Reloaded {} plugins ({} active)", report.total_plugins, report.active_plugins);
                self.sync_outputs(Some(msg), false, None);
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.pending_reload = None;
                Arc::make_mut(&mut self.snapshot).scanning = false;
                false
            }
        }
    }

    /// Enables or disables a plugin live and immediately updates all host proxy projections.
    pub(crate) fn set_plugin_enabled(&mut self, id: &str, enabled: bool) -> Result<PluginLifecycleEvent, String> {
        let parsed = PluginId::parse(id).map_err(|err| err.to_string())?;
        let event = self.registry.set_enabled(&parsed, enabled).map_err(|err| err.to_string())?;
        let msg = if enabled { format!("Enabled plugin `{id}`") } else { format!("Disabled plugin `{id}`") };
        self.sync_outputs(Some(msg), self.snapshot.scanning, None);
        Ok(event)
    }

    /// Updates the active filter chip in Settings -> Plugins without bumping `generation`.
    pub(crate) fn set_filter(&mut self, filter: PluginFilterTab) {
        if self.snapshot.filter == filter { return; }
        Arc::make_mut(&mut self.snapshot).filter = filter;
    }

    /// Updates the active detail-pane selection in Settings -> Plugins without bumping `generation`.
    pub(crate) fn select_plugin(&mut self, id: String) {
        if self.snapshot.selected_id.as_deref() == Some(id.as_str()) { return; }
        Arc::make_mut(&mut self.snapshot).selected_id = Some(id);
    }

    /// Ensures `<user_data_dir>/plugins/` exists and opens it in the host file manager.
    pub(crate) fn open_plugins_folder(&self) -> Result<PathBuf, String> {
        let dir = self.user_plugins_dir.clone().ok_or_else(|| "user plugins directory is unavailable".to_owned())?;
        std::fs::create_dir_all(&dir).map_err(|err| format!("could not create plugins folder: {err}"))?;
        let _ = open_directory_in_os(&dir);
        Ok(dir)
    }

    fn sync_outputs(
        &mut self,
        explicit_message: Option<String>,
        scanning: bool,
        reload_report: Option<&PluginReloadReport>,
    ) {
        #[cfg(test)]
        {
            self.snapshot_rebuild_count = self.snapshot_rebuild_count.saturating_add(1);
        }
        self.registry.sync_to_proxy(&mut self.proxy);
        let _ = self.registry.sync_to_workbench_contributions(&self.contributions_hub);
        // Always rebuild diagnostics from the authoritative registry so stale or theme warnings never accumulate.
        let mut diagnostics = self.registry.diagnostics().to_vec();
        let theme_catalog = Arc::new(build_plugin_theme_catalog(
            &self.base_theme_catalog,
            &self.registry,
            &self.proxy.themes,
            &mut diagnostics,
        ));
        let last_message = explicit_message
            .or_else(|| reload_report.map(|report| format_reload_message(report, &self.proxy)));
        let descriptors = self.registry.descriptors().to_vec();
        let selected_id = self
            .snapshot
            .selected_id
            .clone()
            .filter(|id| descriptors.iter().any(|d| d.manifest.id.as_str() == id))
            .or_else(|| {
                descriptors
                    .first()
                    .map(|d| d.manifest.id.as_str().to_owned())
            });
        self.snapshot = Arc::new(PluginServiceSnapshot {
            generation: self.registry.generation(),
            descriptors,
            contributions: self.registry.active_contributions(),
            theme_catalog,
            tools: Arc::new(self.proxy.tools.clone()),
            diagnostics,
            user_plugins_dir: self.user_plugins_dir.clone(),
            workspace_plugins_dir: self.workspace_plugins_dir.clone(),
            workspace_plugins_dir_exists: self
                .workspace_plugins_dir
                .as_deref()
                .is_some_and(Path::is_dir),
            scanning,
            selected_id,
            filter: self.snapshot.filter,
            last_message,
        });
    }
}

fn build_plugin_theme_catalog(
    base: &ThemeCatalogSnapshot,
    registry: &PluginRegistry,
    themes: &[ActivePluginTheme],
    diagnostics: &mut Vec<String>,
) -> ThemeCatalogSnapshot {
    let mut catalog = base.clone();
    for theme in themes {
        let Some(root_dir) = registry.get(&theme.plugin_id).and_then(|d| d.root_dir.as_deref()) else {
            diagnostics.push(format!("plugin theme '{}:{}' skipped: missing root dir", theme.plugin_id, theme.id));
            continue;
        };
        let Some(resolved) = theme.resolved_path.as_deref() else {
            diagnostics.push(format!("plugin theme '{}:{}' rejected: path unavailable or outside root", theme.plugin_id, theme.id));
            continue;
        };
        if let Err(err) = catalog.apply_plugin_theme(PluginThemeSource {
            plugin_id: theme.plugin_id.as_str(), theme_id: &theme.id, label: &theme.label,
            plugin_root: root_dir, theme_path: resolved,
        }) {
            diagnostics.push(format!("plugin theme '{}:{}' rejected: {err}", theme.plugin_id, theme.id));
        }
    }
    catalog
}

fn format_reload_message(report: &PluginReloadReport, proxy: &WorkbenchPluginProxy) -> String {
    let theme_count = proxy.themes.len();
    let tool_count = proxy.tools.lsp_servers.len() + proxy.tools.formatters.len();
    if report.diagnostics.is_empty() {
        format!(
            "Loaded {} plugins ({} active, {} themes, {} tools)",
            report.total_plugins, report.active_plugins, theme_count, tool_count
        )
    } else {
        format!(
            "Loaded {} plugins with {} warnings",
            report.total_plugins,
            report.diagnostics.len()
        )
    }
}

#[cfg(target_os = "windows")]
fn open_directory_in_os(dir: &Path) -> std::io::Result<()> {
    ProcessCommand::new("explorer.exe").arg(dir).spawn()?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn open_directory_in_os(dir: &Path) -> std::io::Result<()> {
    ProcessCommand::new("open").arg(dir).spawn()?;
    Ok(())
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn open_directory_in_os(dir: &Path) -> std::io::Result<()> {
    ProcessCommand::new("xdg-open").arg(dir).spawn()?;
    Ok(())
}
