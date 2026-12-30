// @author kongweiguang
#![deny(unsafe_code)]

//! Declarative `SettingSpec` schema, layered Default/User/Workspace loader with
//! precise line/column `ConfigProblem` diagnostics, and corrupt-safe atomic writes.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use crate::workbench::jsonc::{JsonValue, JsonValueKind, JsoncParser, update_jsonc_setting};

pub use super::schema_specs::BUILTIN_SETTING_SPECS;
use super::schema_16::SettingsCategory16;
use super::tiers::{
    ConfigTier5, DiskConflictStatus, EffectiveTieredConfig, TieredConfigMerger,
    detect_disk_conflict, fnv1a_64_bytes,
};

/// Value type and UI control metadata for one declarative setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingKind {
    Bool,
    IntRange { min: i64, max: i64 },
    Choice { options: &'static [&'static str] },
    String,
    Path,
    Keymap,
    /// JSON array of strings (for example `plugins.enabled` and `plugins.disabled`).
    StringArray,
    /// Nested JSON object (for example per-plugin `pluginSettings` overrides).
    Object,
    /// Credentials are never stored in JSONC or assigned a schema default.
    Secret,
}

/// Layering rule for one setting key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingTierPolicy {
    /// Allowed only in user/global layers; rejected in workspace configs.
    UserOnly,
    /// May be overridden in workspace configs.
    WorkspaceAllowed,
}

/// Built-in default value referenced by `SettingSpec`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingDefault {
    None,
    Bool(bool),
    Int(i64),
    Str(&'static str),
    /// Empty JSON array `[]` default for list-valued settings.
    EmptyArray,
}

impl SettingDefault {
    fn to_json_value(self) -> Option<JsonValue> {
        let kind = match self {
            Self::None => return None,
            Self::Bool(v) => JsonValueKind::Bool(v),
            Self::Int(v) => JsonValueKind::Number(v.to_string()),
            Self::Str(s) => JsonValueKind::String(s.to_owned()),
            Self::EmptyArray => JsonValueKind::Array(Vec::new()),
        };
        Some(JsonValue {
            kind,
            line: 0,
            column: 0,
        })
    }
}

/// Single-source schema record driving validation, layering, and Settings UI generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingSpec {
    pub key: &'static str,
    pub category: SettingsCategory16,
    pub title_key: &'static str,
    pub desc_key: &'static str,
    pub keywords: &'static str,
    pub kind: SettingKind,
    pub default: SettingDefault,
    pub tier_policy: SettingTierPolicy,
}

/// Looks up one schema record by dotted setting key.
#[must_use]
pub fn setting_spec(key: &str) -> Option<&'static SettingSpec> {
    BUILTIN_SETTING_SPECS.iter().find(|spec| spec.key == key)
}

/// Returns all schema entries belonging to `category` in display order.
#[must_use]
pub fn specs_for_category(category: SettingsCategory16) -> Vec<&'static SettingSpec> {
    BUILTIN_SETTING_SPECS
        .iter()
        .filter(|spec| spec.category == category)
        .collect()
}

/// Case-insensitively filters schema entries by key, title key, or keywords.
#[must_use]
pub fn search_setting_specs(query: &str) -> Vec<&'static SettingSpec> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return BUILTIN_SETTING_SPECS.iter().collect();
    }
    BUILTIN_SETTING_SPECS
        .iter()
        .filter(|spec| {
            spec.key.to_ascii_lowercase().contains(&needle)
                || spec.title_key.to_ascii_lowercase().contains(&needle)
                || spec.keywords.to_ascii_lowercase().contains(&needle)
        })
        .collect()
}

/// Severity level for a configuration diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigProblemSeverity {
    Error,
    Warning,
}

/// Actionable configuration diagnostic anchored to a one-based line and column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigProblem {
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub field: Option<String>,
    pub severity: ConfigProblemSeverity,
    pub message: String,
}

/// Merged layered configuration together with validation diagnostics and observed file hashes.
#[derive(Clone, Debug)]
pub struct LayeredConfigResult {
    pub effective: EffectiveTieredConfig,
    pub problems: Vec<ConfigProblem>,
    pub observed_hashes: BTreeMap<ConfigTier5, u64>,
}

/// Parses, validates, and merges `Default -> Global -> Profile -> Workspace -> Session` sources.
///
/// Unknown keys are retained for forward compatibility; invalid values emit line/column
/// `ConfigProblem` entries and are skipped so valid siblings still load.
#[must_use]
pub fn load_layered_config(sources: &[(ConfigTier5, &str, &str)]) -> LayeredConfigResult {
    let mut problems = Vec::new();
    let mut observed_hashes = BTreeMap::new();
    let mut layers: Vec<(ConfigTier5, BTreeMap<String, JsonValue>)> =
        vec![(ConfigTier5::Default, default_layer_map())];

    for &(tier, path, text) in sources {
        observed_hashes.insert(tier, fnv1a_64_bytes(text.as_bytes()));
        let parsed = match JsoncParser.parse(text) {
            Ok(value) => value,
            Err(err) => {
                problems.push(ConfigProblem {
                    path: path.to_owned(),
                    line: err.line(),
                    column: err.column(),
                    field: None,
                    severity: ConfigProblemSeverity::Error,
                    message: format!("invalid JSONC syntax: {err}"),
                });
                continue;
            }
        };
        let Some(root) = parsed.as_object() else {
            problems.push(ConfigProblem {
                path: path.to_owned(),
                line: parsed.line(),
                column: parsed.column(),
                field: None,
                severity: ConfigProblemSeverity::Error,
                message: "root settings value must be a JSON object".to_owned(),
            });
            continue;
        };
        let mut flat = BTreeMap::new();
        flatten_object("", root, &mut flat);
        let validated = validate_layer(tier, path, flat, &mut problems);
        layers.push((tier, validated));
    }

    LayeredConfigResult {
        effective: TieredConfigMerger::merge(&layers),
        problems,
        observed_hashes,
    }
}

fn default_layer_map() -> BTreeMap<String, JsonValue> {
    let mut map = BTreeMap::new();
    for spec in BUILTIN_SETTING_SPECS {
        if let Some(value) = spec.default.to_json_value() {
            map.insert(spec.key.to_owned(), value);
        }
    }
    map
}

fn flatten_object(
    prefix: &str,
    object: &BTreeMap<String, JsonValue>,
    out: &mut BTreeMap<String, JsonValue>,
) {
    for (key, value) in object {
        let full = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        if let Some(nested) = value.as_object() {
            // Preserve schema-typed object settings (such as `pluginSettings`) intact so
            // validation checks the container type instead of flattening arbitrary plugin keys.
            if setting_spec(&full).is_some_and(|spec| spec.kind == SettingKind::Object) {
                out.insert(full, value.clone());
            } else {
                flatten_object(&full, nested, out);
            }
        } else {
            out.insert(full, value.clone());
        }
    }
}

fn validate_layer(
    tier: ConfigTier5,
    path: &str,
    flat: BTreeMap<String, JsonValue>,
    problems: &mut Vec<ConfigProblem>,
) -> BTreeMap<String, JsonValue> {
    let mut kept = BTreeMap::new();
    for (key, value) in flat {
        if let Some(spec) = setting_spec(&key) {
            if spec.kind == SettingKind::Secret {
                problems.push(problem_at(
                    path,
                    &value,
                    &key,
                    ConfigProblemSeverity::Error,
                    "secret settings must not be stored in JSONC files",
                ));
                continue;
            }
            if tier == ConfigTier5::Workspace && spec.tier_policy == SettingTierPolicy::UserOnly {
                problems.push(problem_at(
                    path,
                    &value,
                    &key,
                    ConfigProblemSeverity::Warning,
                    "user-only setting ignored in workspace config",
                ));
                continue;
            }
            if let Err(reason) = validate_value(spec.kind, &value) {
                problems.push(problem_at(
                    path,
                    &value,
                    &key,
                    ConfigProblemSeverity::Error,
                    &reason,
                ));
                continue;
            }
        }
        kept.insert(key, value);
    }
    kept
}

fn validate_value(kind: SettingKind, value: &JsonValue) -> Result<(), String> {
    match kind {
        SettingKind::Bool => value
            .as_bool()
            .map(|_| ())
            .ok_or_else(|| "expected boolean value".to_owned()),
        SettingKind::IntRange { min, max } => {
            let n = value
                .as_i64()
                .ok_or_else(|| format!("expected integer in {min}..={max}"))?;
            if (min..=max).contains(&n) {
                Ok(())
            } else {
                Err(format!("integer {n} out of allowed range {min}..={max}"))
            }
        }
        SettingKind::Choice { options } => {
            let text = match value.kind() {
                JsonValueKind::String(s) => s.clone(),
                JsonValueKind::Number(n) => n.clone(),
                _ => return Err(format!("expected one of {options:?}")),
            };
            if options.contains(&text.as_str()) {
                Ok(())
            } else {
                Err(format!("value `{text}` is not in allowed options {options:?}"))
            }
        }
        SettingKind::String | SettingKind::Path | SettingKind::Keymap => value
            .as_str()
            .map(|_| ())
            .ok_or_else(|| "expected string value".to_owned()),
        SettingKind::StringArray => value
            .as_array()
            .filter(|items| items.iter().all(|item| item.as_str().is_some()))
            .map(|_| ())
            .ok_or_else(|| "expected array of strings".to_owned()),
        SettingKind::Object => value
            .as_object()
            .map(|_| ())
            .ok_or_else(|| "expected JSON object".to_owned()),
        SettingKind::Secret => Err("secret settings cannot appear in JSONC".to_owned()),
    }
}

fn problem_at(
    path: &str,
    value: &JsonValue,
    field: &str,
    severity: ConfigProblemSeverity,
    message: &str,
) -> ConfigProblem {
    ConfigProblem {
        path: path.to_owned(),
        line: value.line(),
        column: value.column(),
        field: Some(field.to_owned()),
        severity,
        message: message.to_owned(),
    }
}

/// Failure modes for checked atomic settings persistence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigWriteError {
    /// Existing file cannot be parsed as valid JSONC; refuse overwrite to protect user data.
    CorruptJsonc,
    /// Existing file changed on disk since `observed_hash` was captured.
    ExternalModified,
    /// Attempted to write a `SettingKind::Secret` key into JSONC.
    SecretKeyRejected,
    /// Comment-preserving edit failed.
    EditFailed(String),
    /// Filesystem I/O failure during read, sync, or atomic replace.
    Io(String),
}

/// Updates one JSONC setting atomically after verifying disk hash and JSONC validity.
///
/// Writes to a sibling temporary file, calls `sync_all()`, and atomically renames it over
/// `path`, deleting the temp file on failure so the original file stays intact.
pub fn write_setting_atomic_checked(
    path: &Path,
    observed_hash: Option<u64>,
    key: &str,
    value_literal: &str,
) -> Result<u64, ConfigWriteError> {
    if setting_spec(key).is_some_and(|spec| spec.kind == SettingKind::Secret) {
        return Err(ConfigWriteError::SecretKeyRejected);
    }
    let existing = match fs::read(path) {
        Ok(bytes) => {
            match detect_disk_conflict(observed_hash, &bytes) {
                DiskConflictStatus::CorruptJsonc => return Err(ConfigWriteError::CorruptJsonc),
                DiskConflictStatus::ExternalModified => {
                    return Err(ConfigWriteError::ExternalModified);
                }
                DiskConflictStatus::Clean => {}
            }
            String::from_utf8(bytes).map_err(|_| ConfigWriteError::CorruptJsonc)?
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => "{\n}\n".to_owned(),
        Err(err) => return Err(ConfigWriteError::Io(err.to_string())),
    };
    let updated = update_jsonc_setting(&existing, key, value_literal)
        .map_err(|e| ConfigWriteError::EditFailed(e.to_string()))?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| ConfigWriteError::Io(e.to_string()))?;
    }
    let tmp_path = path.with_extension(format!("jsonc.tmp.{}", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp_path)?;
        file.write_all(updated.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp_path, path)
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(ConfigWriteError::Io(err.to_string()));
    }
    Ok(fnv1a_64_bytes(updated.as_bytes()))
}

#[cfg(test)]
#[path = "schema_tests.rs"]
mod tests;
