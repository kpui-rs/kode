// @author kongweiguang
#![deny(unsafe_code)]

//! Decoupled host proxy traits and flat immutable contribution projections.
//!
//! Keeps `PluginRegistry` independent of UI crates so activation, deactivation, and headless
//! unit tests drive all 8 extension points through narrow, testable contracts.

use std::path::PathBuf;

use crate::contributions::{DockSlot, StatusbarAlignment};

use super::types::{ContextMenuTarget, PluginId, PluginSettingField};

/// Active command contribution materialized from an enabled plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivePluginCommand {
    pub plugin_id: PluginId,
    pub id: String,
    pub title: String,
    pub category: String,
    pub icon: Option<String>,
    pub when_expr: Option<String>,
    pub keywords: Vec<String>,
}

/// Active panel contribution materialized from an enabled plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivePluginPanel {
    pub plugin_id: PluginId,
    pub id: String,
    pub title: String,
    pub icon_id: String,
    pub default_slot: DockSlot,
    pub order: i32,
    pub closable: bool,
}

/// Active status bar item materialized from an enabled plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivePluginStatusBarItem {
    pub plugin_id: PluginId,
    pub id: String,
    pub text: String,
    pub tooltip: String,
    pub alignment: StatusbarAlignment,
    pub priority: i32,
    pub command_id: Option<String>,
    pub hideable: bool,
}

/// Active context menu item materialized from an enabled plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivePluginContextMenuItem {
    pub plugin_id: PluginId,
    pub id: String,
    pub menu: ContextMenuTarget,
    pub command_id: String,
    pub title: String,
    pub group: String,
    pub order: i32,
    pub when_expr: Option<String>,
}

/// Active language contribution materialized from an enabled plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivePluginLanguage {
    pub plugin_id: PluginId,
    pub id: String,
    pub display_name: String,
    pub extensions: Vec<String>,
    pub file_names: Vec<String>,
    pub line_comments: Vec<String>,
    pub block_comment: Option<(String, String)>,
    pub tab_size: u8,
    pub syntax_query_path: Option<PathBuf>,
}

/// Active LSP server contribution materialized from an enabled plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivePluginLspServer {
    pub plugin_id: PluginId,
    pub server_name: String,
    pub display_label: String,
    pub languages: Vec<String>,
    pub executables: Vec<String>,
    pub args: Vec<String>,
    pub install_hint: String,
    pub config_section: Option<String>,
}

/// Active formatter contribution materialized from an enabled plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivePluginFormatter {
    pub plugin_id: PluginId,
    pub formatter_id: String,
    pub display_label: String,
    pub languages: Vec<String>,
    pub executable: String,
    pub args: Vec<String>,
    pub stdin_mode: String,
}

/// Active theme contribution with resolved path confined to the plugin root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivePluginTheme {
    pub plugin_id: PluginId,
    pub id: String,
    pub label: String,
    pub path: String,
    pub resolved_path: Option<PathBuf>,
}

/// Active namespaced settings section materialized from an enabled plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivePluginSettingsSection {
    pub plugin_id: PluginId,
    pub id: String,
    pub title: String,
    pub fields: Vec<PluginSettingField>,
}

/// Immutable flat projection of every enabled plugin's live contributions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginContributionSnapshot {
    pub generation: u64,
    pub commands: Vec<ActivePluginCommand>,
    pub panels: Vec<ActivePluginPanel>,
    pub status_bar_items: Vec<ActivePluginStatusBarItem>,
    pub context_menu_items: Vec<ActivePluginContextMenuItem>,
    pub languages: Vec<ActivePluginLanguage>,
    pub lsp_servers: Vec<ActivePluginLspServer>,
    pub formatters: Vec<ActivePluginFormatter>,
    pub themes: Vec<ActivePluginTheme>,
    pub settings_sections: Vec<ActivePluginSettingsSection>,
}

/// Proxy trait receiving active command registrations.
pub trait CommandProxy {
    fn clear_commands(&mut self);
    fn register_command(&mut self, command: &ActivePluginCommand);
}

/// Proxy trait receiving active panel registrations.
pub trait PanelProxy {
    fn clear_panels(&mut self);
    fn register_panel(&mut self, panel: &ActivePluginPanel);
}

/// Proxy trait receiving active status bar item registrations.
pub trait StatusBarProxy {
    fn clear_status_bar_items(&mut self);
    fn register_status_bar_item(&mut self, item: &ActivePluginStatusBarItem);
}

/// Proxy trait receiving active context menu registrations.
pub trait ContextMenuProxy {
    fn clear_context_menu_items(&mut self);
    fn register_context_menu_item(&mut self, item: &ActivePluginContextMenuItem);
}

/// Proxy trait receiving active theme registrations.
pub trait ThemeProxy {
    fn clear_themes(&mut self);
    fn register_theme(&mut self, theme: &ActivePluginTheme);
}

/// Proxy trait receiving active LSP server descriptors.
pub trait LanguageServerProxy {
    fn clear_lsp_servers(&mut self);
    fn register_lsp_server(&mut self, server: &ActivePluginLspServer);
}

/// Proxy trait receiving active formatter descriptors.
pub trait FormatterProxy {
    fn clear_formatters(&mut self);
    fn register_formatter(&mut self, formatter: &ActivePluginFormatter);
}

/// Proxy trait receiving active namespaced settings sections.
pub trait SettingsProxy {
    fn clear_settings_sections(&mut self);
    fn register_settings_section(&mut self, section: &ActivePluginSettingsSection);
}

/// Combined host proxy receiving atomic generation updates from `PluginRegistry`.
pub trait PluginHostProxy:
    CommandProxy
    + PanelProxy
    + StatusBarProxy
    + ContextMenuProxy
    + ThemeProxy
    + LanguageServerProxy
    + FormatterProxy
    + SettingsProxy
{
    /// Replaces every proxy domain with the contents of `snapshot`.
    fn sync_snapshot(&mut self, snapshot: &PluginContributionSnapshot) {
        self.clear_commands();
        self.clear_panels();
        self.clear_status_bar_items();
        self.clear_context_menu_items();
        self.clear_themes();
        self.clear_lsp_servers();
        self.clear_formatters();
        self.clear_settings_sections();
        for item in &snapshot.commands {
            self.register_command(item);
        }
        for item in &snapshot.panels {
            self.register_panel(item);
        }
        for item in &snapshot.status_bar_items {
            self.register_status_bar_item(item);
        }
        for item in &snapshot.context_menu_items {
            self.register_context_menu_item(item);
        }
        for item in &snapshot.themes {
            self.register_theme(item);
        }
        for item in &snapshot.lsp_servers {
            self.register_lsp_server(item);
        }
        for item in &snapshot.formatters {
            self.register_formatter(item);
        }
        for item in &snapshot.settings_sections {
            self.register_settings_section(item);
        }
    }
}

impl<T> PluginHostProxy for T where
    T: CommandProxy
        + PanelProxy
        + StatusBarProxy
        + ContextMenuProxy
        + ThemeProxy
        + LanguageServerProxy
        + FormatterProxy
        + SettingsProxy
{
}
