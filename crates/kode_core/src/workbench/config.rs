// @author kongweiguang
#![deny(unsafe_code)]

//! Workbench configuration values, provenance, and deterministic tier resolution.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::services::{ProcessSpec, TaskDescriptor};

use super::dock::DockPreset;
use super::jsonc::JsonValue;
use super::keymap::KeymapBinding;
use super::theme::Theme;

mod paths;
mod resolve;
mod schema_specs;
pub mod schema;
pub mod schema_16;
pub mod sync_validation;
pub mod tiers;
pub mod typography;
pub use paths::{
    LEGACY_SETTINGS_FILE_NAME, SETTINGS_FILE_NAME, existing_settings_path,
    legacy_settings_fallback_path, native_user_settings_path, native_user_settings_path_for,
    native_user_settings_path_for_os, native_user_settings_path_with,
    native_user_settings_path_with_os, resolve_user_data_dir, resolve_user_data_dir_for,
    set_user_data_dir_override, user_data_dir_override, workspace_settings_path,
};
pub(super) use resolve::resolve_packs;
pub use schema_specs::BUILTIN_SETTING_SPECS;
pub use schema::{
    ConfigProblem, ConfigProblemSeverity, ConfigWriteError, LayeredConfigResult, SettingDefault,
    SettingKind, SettingSpec, SettingTierPolicy, load_layered_config, search_setting_specs,
    setting_spec, specs_for_category, write_setting_atomic_checked,
};
pub use schema_16::{
    BUILTIN_KODE_THEMES, BUILTIN_THEME_FAMILIES, DEFAULT_CJK_FALLBACK,
    DEFAULT_EDITOR_FONT_SIZE_PX, DEFAULT_EDITOR_LINE_HEIGHT_PX, DEFAULT_KEYMAP_PRESET,
    DEFAULT_THEME_ID, DensityMetrics, EditorFontConfig, FONT_SIZE_MAX_PX, FONT_SIZE_MIN_PX,
    FONT_SIZE_PRESETS, MONO_FONT_PRESETS, ModuleFlags, SETTINGS_SEARCH_DEBOUNCE_MS,
    SettingsCategory16, UiDensity, is_supported_theme_id, line_height_for_size,
};
pub use sync_validation::{
    SettingValidationError, default_setting_value, reset_setting_override,
    resolve_setting_with_badge, setting_source_badge, validate_settings_jsonc,
    validate_single_setting,
};
pub use typography::{
    DEFAULT_CODE_FAMILY, EditorTypography, ResolvedFontFamily, ZOOM_MAX_PCT, ZOOM_MIN_PCT,
};
pub use tiers::{
    ConfigTier5, DiskConflictStatus, EffectiveTieredConfig, TieredConfigMerger, TieredSettingValue,
    detect_disk_conflict, fnv1a_64_bytes,
};

/// Stable settings and contribution precedence from lowest to highest authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum ConfigTier {
    /// Product-owned defaults.
    BuiltIn,
    /// Installed declarative extension pack.
    ExtensionPack,
    /// User-level preferences.
    User,
    /// Workspace-scoped settings and contributions.
    Workspace,
    /// Temporary current-session choices.
    SessionOverride,
}

/// One JSONC file discovered from a declarative source. Within a tier, pack ids and file paths are ordered lexically; later files win equal-key ties.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ConfigSource {
    pub(super) pack_id: String,
    pub(super) file_path: String,
    pub(super) tier: ConfigTier,
    pub(super) text: String,
}

impl ConfigSource {
    /// Creates a source record; bounds and identity checks run during reload discovery.
    #[must_use]
    pub fn new(
        pack_id: impl Into<String>,
        file_path: impl Into<String>,
        tier: ConfigTier,
        text: impl Into<String>,
    ) -> Self {
        Self {
            pack_id: pack_id.into(),
            file_path: file_path.into(),
            tier,
            text: text.into(),
        }
    }

    /// Returns the stable pack identifier.
    #[must_use]
    pub fn pack_id(&self) -> &str {
        &self.pack_id
    }

    /// Returns the source file path supplied by discovery.
    #[must_use]
    pub fn file_path(&self) -> &str {
        &self.file_path
    }

    /// Returns the precedence tier.
    #[must_use]
    pub const fn tier(&self) -> ConfigTier {
        self.tier
    }
}

/// Warning or error emitted by discovery, parsing, or validation.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ConfigDiagnostic {
    pub(super) pack_id: String,
    pub(super) file_path: String,
    pub(super) field_path: String,
    pub(super) line: usize,
    pub(super) column: usize,
    pub(super) message: String,
    pub(super) severity: DiagnosticSeverity,
}

impl ConfigDiagnostic {
    /// Creates diagnostic provenance for syntax failures produced by the parser stage.
    pub(super) fn new_for_runtime(
        source: &ConfigSource,
        field_path: &str,
        line: usize,
        column: usize,
        message: &str,
        severity: DiagnosticSeverity,
    ) -> Self {
        Self {
            pack_id: source.pack_id.clone(),
            file_path: source.file_path.clone(),
            field_path: field_path.to_owned(),
            line,
            column,
            message: message.to_owned(),
            severity,
        }
    }

    /// Creates a source-less registry diagnostic for generation-level failures.
    pub(super) fn registry_error(pack_id: &str, file_path: &str, message: &str) -> Self {
        Self {
            pack_id: pack_id.to_owned(),
            file_path: file_path.to_owned(),
            field_path: "$".to_owned(),
            line: 1,
            column: 1,
            message: message.to_owned(),
            severity: DiagnosticSeverity::Error,
        }
    }

    /// Returns the declaring pack id.
    #[must_use]
    pub fn pack_id(&self) -> &str {
        &self.pack_id
    }

    /// Returns the source file path.
    #[must_use]
    pub fn file_path(&self) -> &str {
        &self.file_path
    }

    /// Returns a JSON-style field path, such as `$.tasks[0].executable`.
    #[must_use]
    pub fn field_path(&self) -> &str {
        &self.field_path
    }

    /// Returns the one-based source line.
    #[must_use]
    pub const fn line(&self) -> usize {
        self.line
    }

    /// Returns the one-based source column.
    #[must_use]
    pub const fn column(&self) -> usize {
        self.column
    }

    /// Returns the human-readable validation message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Returns whether this diagnostic blocks generation publication.
    #[must_use]
    pub const fn severity(&self) -> DiagnosticSeverity {
        self.severity
    }
}

/// Severity determines whether a complete candidate may publish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiagnosticSeverity {
    /// The issue was safely ignored or blocked without compromising the candidate.
    Warning,
    /// The issue makes the candidate invalid and preserves the prior generation.
    Error,
}

/// Pipeline stage at which a reload stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReloadStage {
    /// Source count, identity, or aggregate input budget validation.
    Discover,
    /// JSONC syntax parsing.
    Parse,
    /// Pack schema validation.
    SchemaValidate,
    /// Command, theme, and panel reference resolution.
    ResolveReferences,
    /// Contribution and source budget checks.
    BudgetCheck,
    /// Candidate registry snapshot construction.
    CompileCandidate,
    /// Generation compare-and-publish.
    Publish,
}

/// A failed atomic reload; diagnostics always point at a source field or discovery root.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReloadError {
    pub(super) stage: ReloadStage,
    pub(super) diagnostics: Vec<ConfigDiagnostic>,
}

impl ReloadError {
    /// Returns the pipeline stage that rejected the candidate.
    #[must_use]
    pub const fn stage(&self) -> ReloadStage {
        self.stage
    }

    /// Returns bounded structured diagnostics for the failed candidate.
    #[must_use]
    pub fn diagnostics(&self) -> &[ConfigDiagnostic] {
        &self.diagnostics
    }
}

impl std::fmt::Display for ReloadError {
    /// Summarizes only the stage; detailed data remains in structured diagnostics.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "workbench reload failed at {:?}", self.stage)
    }
}

impl std::error::Error for ReloadError {}

/// A process-spawning declarative contribution that still requires runtime authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum ExecutableKind {
    /// Language server process descriptor.
    LanguageServer,
    /// Formatter process descriptor.
    Formatter,
}

/// Process descriptor for a language server or formatter; parsing does not authorize launch.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExecutableDescriptor {
    id: String,
    kind: ExecutableKind,
    process: ProcessSpec,
    languages: Vec<String>,
}

impl ExecutableDescriptor {
    /// Creates a shell-free process declaration for a supported executable contribution.
    pub fn new(
        id: impl Into<String>,
        kind: ExecutableKind,
        process: ProcessSpec,
        languages: Vec<String>,
    ) -> Result<Self, &'static str> {
        let id = id.into();
        if id.is_empty() || id.len() > 128 || process.executable.trim().is_empty() {
            return Err("executable descriptor requires an id and executable");
        }
        if languages.is_empty() || languages.len() > 64 || languages.iter().any(String::is_empty) {
            return Err("executable descriptor requires bounded language selectors");
        }
        if process.arguments.len() > 128 || process.executable.len() > 1024 {
            return Err("executable descriptor exceeds the process argument budget");
        }
        Ok(Self {
            id,
            kind,
            process,
            languages,
        })
    }

    /// Returns the stable descriptor id.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the process contribution family.
    #[must_use]
    pub const fn kind(&self) -> ExecutableKind {
        self.kind
    }

    /// Returns the shell-free process launch description.
    #[must_use]
    pub const fn process(&self) -> &ProcessSpec {
        &self.process
    }

    /// Returns the language selectors this descriptor supports.
    #[must_use]
    pub fn languages(&self) -> &[String] {
        &self.languages
    }
}

/// A resolved value and the tier that currently controls it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ResolvedSetting {
    value: JsonValue,
    tier: ConfigTier,
}

impl ResolvedSetting {
    /// Returns the winning parsed JSON value.
    #[must_use]
    pub const fn value(&self) -> &JsonValue {
        &self.value
    }

    /// Returns the winning precedence tier.
    #[must_use]
    pub const fn tier(&self) -> ConfigTier {
        self.tier
    }
}

/// Immutable resolved view tied to one contribution-registry generation.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct WorkbenchConfigSnapshot {
    pub(super) generation: u64,
    pub(super) resolved: Arc<ResolvedWorkbench>,
    pub(super) source: Arc<crate::services::ContributionSnapshot<WorkbenchPack>>,
}

impl WorkbenchConfigSnapshot {
    /// Returns the monotonic generation number.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns a resolved setting by stable key.
    #[must_use]
    pub fn setting(&self, key: &str) -> Option<ResolvedSetting> {
        self.resolved.settings.get(key).map(|item| ResolvedSetting {
            value: item.value.clone(),
            tier: item.tier,
        })
    }

    /// Returns the number of source packs retained by this generation.
    #[must_use]
    pub fn pack_count(&self) -> usize {
        self.source.contributions().len()
    }
}

#[derive(Clone, Debug)]
pub(super) struct ConfigItem<T> {
    pub(super) field_path: String,
    pub(super) line: usize,
    pub(super) column: usize,
    pub(super) value: T,
}

#[derive(Clone, Debug)]
pub(super) struct WorkbenchPack {
    pub(super) source: ConfigSource,
    pub(super) settings: Vec<ConfigItem<(String, JsonValue)>>,
    pub(super) themes: Vec<ConfigItem<Theme>>,
    pub(super) keymaps: Vec<ConfigItem<KeymapBinding>>,
    pub(super) tasks: Vec<ConfigItem<TaskDescriptor>>,
    pub(super) executables: Vec<ConfigItem<ExecutableDescriptor>>,
    pub(super) dock_presets: Vec<ConfigItem<DockPreset>>,
}

#[derive(Clone, Debug)]
pub(super) struct Stamped<T> {
    pub(super) tier: ConfigTier,
    pub(super) order: String,
    pub(super) value: T,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ResolvedWorkbench {
    pub(super) settings: BTreeMap<String, Stamped<JsonValue>>,
    pub(super) themes: BTreeMap<String, Stamped<Theme>>,
    pub(super) keymaps: Vec<Stamped<KeymapBinding>>,
    pub(super) tasks: BTreeMap<String, Stamped<TaskDescriptor>>,
    pub(super) executables: BTreeMap<(ExecutableKind, String), Stamped<ExecutableDescriptor>>,
    pub(super) dock_presets: BTreeMap<String, Stamped<DockPreset>>,
}

impl WorkbenchPack {
    /// Creates one bounded config record with source ownership fixed at discovery.
    pub(super) fn new(source: ConfigSource) -> Self {
        Self {
            source,
            settings: Vec::new(),
            themes: Vec::new(),
            keymaps: Vec::new(),
            tasks: Vec::new(),
            executables: Vec::new(),
            dock_presets: Vec::new(),
        }
    }

    /// Counts typed records before the generation budget check.
    pub(super) fn contribution_count(&self) -> usize {
        self.settings.len()
            + self.themes.len()
            + self.keymaps.len()
            + self.tasks.len()
            + self.executables.len()
            + self.dock_presets.len()
    }

    /// Tags the pack with its primary family while the payload retains all declared records.
    pub(super) fn primary_kind(&self) -> crate::services::ContributionKind {
        use crate::services::ContributionKind;
        if !self.tasks.is_empty() {
            ContributionKind::Task
        } else if self
            .executables
            .iter()
            .any(|item| item.value.kind() == ExecutableKind::LanguageServer)
        {
            ContributionKind::LspDescriptor
        } else if !self.executables.is_empty() {
            ContributionKind::Formatter
        } else if !self.keymaps.is_empty() {
            ContributionKind::Keymap
        } else if !self.dock_presets.is_empty() {
            ContributionKind::DockPreset
        } else {
            ContributionKind::Theme
        }
    }
}
