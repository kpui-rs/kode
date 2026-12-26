// @author kongweiguang
#![deny(unsafe_code)]

//! Declarative workbench services over frozen KH-01 host contracts.

pub mod command_registry;
pub mod config;
pub mod dock;
pub mod jsonc;
pub mod keymap;
mod pack;
pub mod palette;
mod pipeline;
pub mod registry;
pub mod runtime;
pub mod session;
pub mod theme;
pub mod trust;

pub use config::{
    BUILTIN_KODE_THEMES, ConfigDiagnostic, ConfigSource, ConfigTier, ConfigTier5,
    DEFAULT_CJK_FALLBACK, DEFAULT_EDITOR_FONT_SIZE_PX, DEFAULT_EDITOR_LINE_HEIGHT_PX,
    DEFAULT_KEYMAP_PRESET, DEFAULT_THEME_ID, DensityMetrics, DiagnosticSeverity,
    DiskConflictStatus, EditorFontConfig, EffectiveTieredConfig, ExecutableDescriptor,
    ExecutableKind, FONT_SIZE_MAX_PX, FONT_SIZE_MIN_PX, FONT_SIZE_PRESETS,
    LEGACY_SETTINGS_FILE_NAME, MONO_FONT_PRESETS, ModuleFlags, ReloadError, ReloadStage,
    ResolvedSetting, SETTINGS_FILE_NAME, SETTINGS_SEARCH_DEBOUNCE_MS, SettingsCategory16,
    TieredConfigMerger, TieredSettingValue, UiDensity, WorkbenchConfigSnapshot,
    detect_disk_conflict, existing_settings_path, fnv1a_64_bytes, is_restricted_v5_setting,
    legacy_settings_fallback_path, line_height_for_size, native_user_settings_path,
    native_user_settings_path_for, native_user_settings_path_for_os,
    native_user_settings_path_with, native_user_settings_path_with_os, resolve_user_data_dir,
    resolve_user_data_dir_for, set_user_data_dir_override, user_data_dir_override,
    workspace_settings_path,
};
pub use dock::{
    DockError, DockPane, DockPreset, EDITOR_PANEL_ID, LAYOUT_COMPAT_PANEL_IDS, LEGACY_PANEL_IDS,
    MAX_DOCK_PANELS, PANEL_IDS, PLACEHOLDER_PANEL_PREFIX, PLUGIN_PANEL_PREFIX, is_known_panel,
    is_legacy_panel, is_placeholder_panel, is_plugin_panel, is_session_panel, is_stable_panel,
};
pub use jsonc::{
    JsonValue, JsonValueKind, JsoncError, JsoncErrorKind, JsoncParser, MAX_JSONC_BYTES,
    MAX_JSONC_DEPTH, update_jsonc_setting,
};
pub use command_registry::{
    CommandSpec, UnifiedCommandError, UnifiedCommandRegistry, UnifiedMenuEntry, UnifiedPaletteEntry,
};
pub use keymap::catalog::{
    EffectiveKeymap, KeymapLoadError, KeymapPresetEntry, KeymapTier, ResolvedKeyBinding,
    format_sequence_label, parse_keymap_jsonc,
};
pub use keymap::conflict::{KeymapConflict, KeymapConflictKind, detect_conflicts};
pub use keymap::when::{WhenParseError, parse_when_expression};
pub use keymap::{KeySequence, KeyStroke, KeymapBinding, KeymapError, TargetOsProfile};
pub use palette::{CommandPalette, CommandPaletteItem, CommandPaletteView};
pub use registry::{
    DockPresetRegistry, ExecutableRegistry, KeymapRegistry, ProcessAuthorizationError,
    TaskRegistry, ThemeRegistry,
};
pub use runtime::{
    MAX_CONFIG_PACKS, MAX_RELOAD_BYTES, MAX_RELOAD_CONTRIBUTIONS, MAX_RELOAD_DIAGNOSTICS,
    ReloadReport, WorkbenchConfigStore, WorkbenchRuntime, is_process_spawning_kind,
};
pub use session::migrate::{
    PanelMigration, classify_panel_migration, is_runtime_scope_id, is_runtime_scope_key,
    migrate_panel_id, migrate_session_v1_to_v2, migrate_v1_to_v2, migrate_v1_to_v2_jsonc,
};
pub use session::{
    MAX_RECOVERY_ENTRIES, MAX_SESSION_SPLITS, MAX_SESSION_TABS, RecoveryEntry, RecoveryManager,
    RecoveryPrompt, RecoveryReason, SessionError, SessionSnapshot, SessionSplit, SessionStore,
};
pub use theme::{DEFAULT_DESIGN_TOKENS, DesignTokens, Theme, ThemeError, TokenColorRule};
pub use trust::{
    CapabilityAuthorizationError, RESTRICTED_CAPABILITY_KEYS, RESTRICTED_KEYS,
    RESTRICTED_SETTING_KEYS, TrustRevocationReport, WorkspaceTrustManager, authorize_capability,
    authorize_capability_for, is_allowed_in_untrusted_workspace, is_restricted_capability,
    is_restricted_key, is_restricted_setting,
};
