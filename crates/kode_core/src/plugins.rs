// @author kongweiguang
#![deny(unsafe_code)]

//! Open-closed plugin architecture for Kode: manifests, discovery, capability policy,
//! decoupled host proxy traits, and atomic generation-checked `PluginRegistry`.

pub mod discovery;
pub mod manifest;
mod manifest_settings;
pub mod proxy;
pub mod registry;
mod snapshot;
pub mod theme_colors;
pub mod toml;
pub mod types;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_lifecycle;
#[cfg(test)]
mod tests_theme_colors;

pub use discovery::{
    MAX_PLUGIN_DIRS_PER_ROOT, PLUGIN_MANIFEST_CANDIDATES, builtin_plugin_descriptors,
    discover_external_plugins, resolve_confined_plugin_path,
};
pub use manifest::{
    parse_plugin_jsonc, parse_plugin_manifest_file, parse_plugin_toml, validate_manifest,
};
pub use proxy::{
    ActivePluginCommand, ActivePluginContextMenuItem, ActivePluginFormatter, ActivePluginLanguage,
    ActivePluginLspServer, ActivePluginPanel, ActivePluginSettingsSection,
    ActivePluginStatusBarItem, ActivePluginTheme, CommandProxy, ContextMenuProxy, FormatterProxy,
    LanguageServerProxy, PanelProxy, PluginContributionSnapshot, PluginHostProxy, SettingsProxy,
    StatusBarProxy, ThemeProxy,
};
pub use registry::{PluginConfigState, PluginRegistry};
pub use theme_colors::{
    MAX_PLUGIN_THEME_BYTES, PluginThemePaletteOverrides, Rgba8, parse_hex_rgba8,
    parse_plugin_theme_file_confined, parse_plugin_theme_jsonc,
};
pub use types::{
    ContextMenuTarget, MAX_PLUGIN_MANIFEST_BYTES, PLUGIN_SCHEMA_VERSION, PluginCapability,
    PluginCapabilityPolicy, PluginContribution, PluginDescriptor, PluginId, PluginLifecycleEvent,
    PluginLifecycleRecord, PluginLifecycleStatus, PluginManifest, PluginManifestError,
    PluginReloadReport, PluginSettingField, PluginSettingFieldKind, PluginSource,
    validate_safe_contribution_id, validate_safe_relative_path,
};
