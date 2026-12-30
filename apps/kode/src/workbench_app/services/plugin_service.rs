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
    fn clear_commands(&mut self) {
        self.commands.clear();
    }
    fn register_command(&mut self, command: &ActivePluginCommand) {
        self.commands.push(command.clone());
    }
}

impl PanelProxy for WorkbenchPluginProxy {
    fn clear_panels(&mut self) {
        self.panels.clear();
    }
    fn register_panel(&mut self, panel: &ActivePluginPanel) {
        self.panels.push(panel.clone());
    }
}

impl StatusBarProxy for WorkbenchPluginProxy {
    fn clear_status_bar_items(&mut self) {
        self.status_items.clear();
    }
    fn register_status_bar_item(&mut self, item: &ActivePluginStatusBarItem) {
        self.status_items.push(item.clone());
    }
}

impl ContextMenuProxy for WorkbenchPluginProxy {
    fn clear_context_menu_items(&mut self) {
        self.context_menus.clear();
    }
    fn register_context_menu_item(&mut self, item: &ActivePluginContextMenuItem) {
        self.context_menus.push(item.clone());
    }
}

impl ThemeProxy for WorkbenchPluginProxy {
    fn clear_themes(&mut self) {
        self.themes.clear();
    }
    fn register_theme(&mut self, theme: &ActivePluginTheme) {
        self.themes.push(theme.clone());
    }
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
    pub(crate) diagnostics: Vec<String>,
    pub(crate) user_plugins_dir: Option<PathBuf>,
    pub(crate) workspace_plugins_dir: Option<PathBuf>,
    pub(crate) scanning: bool,
    pub(crate) selected_id: Option<String>,
    pub(crate) filter: PluginFilterTab,
    pub(crate) last_message: Option<String>,
}

impl Default for PluginServiceSnapshot {
    fn default() -> Self {
        let registry = PluginRegistry::new();
        let descriptors = registry.descriptors().to_vec();
        let selected_id = descriptors
            .first()
            .map(|d| d.manifest.id.as_str().to_owned());
        Self {
            generation: registry.generation(),
            descriptors,
            contributions: registry.active_contributions(),
            diagnostics: Vec::new(),
            user_plugins_dir: None,
            workspace_plugins_dir: None,
            scanning: false,
            selected_id,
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
}

type ReloadOutcome = (PluginRegistry, PluginReloadReport);

/// Coordinates `PluginRegistry`, background reloads, and `WorkbenchContributions` sync.
#[derive(Debug)]
pub(crate) struct PluginService {
    registry: PluginRegistry,
    contributions_hub: WorkbenchContributions,
    proxy: WorkbenchPluginProxy,
    snapshot: PluginServiceSnapshot,
    user_plugins_dir: Option<PathBuf>,
    workspace_plugins_dir: Option<PathBuf>,
    safe_mode: bool,
    pending_reload: Option<Receiver<ReloadOutcome>>,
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
            snapshot: PluginServiceSnapshot::default(),
            user_plugins_dir,
            workspace_plugins_dir,
            safe_mode,
            pending_reload: None,
        };
        let _ = service.reload_sync(config);
        service
    }

    /// Returns the latest non-blocking snapshot for UI emission.
    #[must_use]
    pub(crate) const fn snapshot(&self) -> &PluginServiceSnapshot {
        &self.snapshot
    }

    /// Performs a synchronous confined scan and atomically updates all host proxies.
    pub(crate) fn reload_sync(&mut self, config: &PluginConfigState) -> PluginReloadReport {
        let report = self.registry.reload(
            self.user_plugins_dir.as_deref(),
            self.workspace_plugins_dir.as_deref(),
            config,
            self.safe_mode,
        );
        self.sync_outputs(report.diagnostics.clone());
        let theme_count = self.proxy.themes.len();
        let tool_count = self.proxy.tools.lsp_servers.len() + self.proxy.tools.formatters.len();
        let msg = if report.diagnostics.is_empty() {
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
        };
        self.snapshot.last_message = Some(msg);
        self.snapshot.scanning = false;
        report
    }

    /// Drains a completed background scan without blocking the UI thread.
    pub(crate) fn poll(&mut self) -> bool {
        let Some(rx) = self.pending_reload.as_ref() else {
            return false;
        };
        match rx.try_recv() {
            Ok((next_registry, report)) => {
                self.pending_reload = None;
                self.registry = next_registry;
                self.snapshot.scanning = false;
                self.sync_outputs(report.diagnostics);
                self.snapshot.last_message = Some(format!(
                    "Reloaded {} plugins ({} active)",
                    report.total_plugins, report.active_plugins
                ));
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.pending_reload = None;
                self.snapshot.scanning = false;
                false
            }
        }
    }

    /// Enables or disables a plugin live and immediately updates all host proxy projections.
    pub(crate) fn set_plugin_enabled(
        &mut self,
        id: &str,
        enabled: bool,
    ) -> Result<PluginLifecycleEvent, String> {
        let parsed = PluginId::parse(id).map_err(|err| err.to_string())?;
        let event = self
            .registry
            .set_enabled(&parsed, enabled)
            .map_err(|err| err.to_string())?;
        self.sync_outputs(self.snapshot.diagnostics.clone());
        self.snapshot.last_message = Some(if enabled {
            format!("Enabled plugin `{id}`")
        } else {
            format!("Disabled plugin `{id}`")
        });
        Ok(event)
    }

    /// Updates the active filter chip in Settings -> Plugins.
    pub(crate) fn set_filter(&mut self, filter: PluginFilterTab) {
        self.snapshot.filter = filter;
    }

    /// Updates the active detail-pane selection in Settings -> Plugins.
    pub(crate) fn select_plugin(&mut self, id: String) {
        self.snapshot.selected_id = Some(id);
    }

    /// Ensures `<user_data_dir>/plugins/` exists and opens it in the host file manager.
    pub(crate) fn open_plugins_folder(&self) -> Result<PathBuf, String> {
        let dir = self
            .user_plugins_dir
            .clone()
            .ok_or_else(|| "user plugins directory is unavailable".to_owned())?;
        std::fs::create_dir_all(&dir)
            .map_err(|err| format!("could not create plugins folder: {err}"))?;
        let _ = open_directory_in_os(&dir);
        Ok(dir)
    }

    fn sync_outputs(&mut self, diagnostics: Vec<String>) {
        self.registry.sync_to_proxy(&mut self.proxy);
        let _ = self
            .registry
            .sync_to_workbench_contributions(&self.contributions_hub);
        let descriptors = self.registry.descriptors().to_vec();
        let selected_id = self
            .snapshot
            .selected_id
            .clone()
            .filter(|id| descriptors.iter().any(|d| d.manifest.id.as_str() == id))
            .or_else(|| {
                descriptors
                    .iter()
                    .find(|d| !d.source.is_builtin())
                    .or_else(|| descriptors.first())
                    .map(|d| d.manifest.id.as_str().to_owned())
            });
        self.snapshot = PluginServiceSnapshot {
            generation: self.registry.generation(),
            descriptors,
            contributions: self.registry.active_contributions(),
            diagnostics,
            user_plugins_dir: self.user_plugins_dir.clone(),
            workspace_plugins_dir: self.workspace_plugins_dir.clone(),
            scanning: self.snapshot.scanning,
            selected_id,
            filter: self.snapshot.filter,
            last_message: self.snapshot.last_message.clone(),
        };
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
