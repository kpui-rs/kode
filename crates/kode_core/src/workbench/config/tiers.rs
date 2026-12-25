// @author kongweiguang
#![deny(unsafe_code)]

//! Five-tier configuration merger (`Default < Global < Profile < Workspace < Session`),
//! workspace trust restriction filter, and external disk-hash conflict detection.

use std::collections::BTreeMap;

use crate::workbench::jsonc::{JsonValue, JsoncParser};
use crate::workbench::trust::is_restricted_setting;

/// Complete 5-tier precedence ladder for effective workbench configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConfigTier5 {
    Default = 0,
    Global = 1,
    Profile = 2,
    Workspace = 3,
    Session = 4,
}

impl ConfigTier5 {
    /// Stable human-readable provenance label shown in Settings tooltips.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Global => "Global",
            Self::Profile => "Profile",
            Self::Workspace => "Workspace",
            Self::Session => "Session",
        }
    }
}

/// One resolved setting value tagged with its winning tier and trust lock state.
#[derive(Clone, Debug, PartialEq)]
pub struct TieredSettingValue {
    pub value: JsonValue,
    pub origin: ConfigTier5,
    pub is_modified: bool,
    pub locked_by_trust: bool,
}

/// Outcome of comparing observed settings bytes against live disk bytes before saving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskConflictStatus {
    /// Disk content matches the snapshot observed when Settings loaded.
    Clean,
    /// Disk content was modified externally; prompt Reload / Overwrite / Diff.
    ExternalModified,
    /// Disk content is malformed JSONC; refuse overwrite to protect user file.
    CorruptJsonc,
}

/// Effective merged configuration map produced across all 5 tiers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectiveTieredConfig {
    values: BTreeMap<String, TieredSettingValue>,
    blocked_keys: Vec<String>,
}

impl EffectiveTieredConfig {
    /// Returns the resolved setting record for `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&TieredSettingValue> {
        self.values.get(key)
    }

    /// Returns the winning string value for `key`.
    #[must_use]
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.values.get(key).and_then(|v| v.value.as_str())
    }

    /// Returns the winning boolean value for `key`.
    #[must_use]
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.values.get(key).and_then(|v| v.value.as_bool())
    }

    /// Returns the winning unsigned integer value for `key`.
    #[must_use]
    pub fn get_u64(&self, key: &str) -> Option<u64> {
        self.values.get(key).and_then(|v| v.value.as_u64())
    }

    /// Returns all keys blocked by Workspace Trust policy during merge.
    #[must_use]
    pub fn blocked_keys(&self) -> &[String] {
        &self.blocked_keys
    }

    /// Returns total resolved keys.
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Returns `true` when empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// Checks whether `key` requires explicit Workspace Trust (includes dynamic wildcard prefixes).
#[must_use]
pub fn is_restricted_v5_setting(key: &str) -> bool {
    if is_restricted_setting(key) {
        return true;
    }
    key == "terminal.shell"
        || key == "ai.endpoint"
        || (key.starts_with("format.") && key.ends_with(".command"))
        || (key.starts_with("lsp.") && key.ends_with(".serverPath"))
        || (key.starts_with("debug.") && key.ends_with(".adapter"))
}

/// Stateless merger applying `Default < Global < Profile < Workspace < Session`.
#[derive(Clone, Copy, Debug, Default)]
pub struct TieredConfigMerger;

impl TieredConfigMerger {
    /// Merges ordered `(tier, key_values)` layers while filtering restricted keys in untrusted workspaces.
    #[must_use]
    pub fn merge(
        layers: &[(ConfigTier5, BTreeMap<String, JsonValue>)],
        workspace_trusted: bool,
    ) -> EffectiveTieredConfig {
        let mut sorted: Vec<&(ConfigTier5, BTreeMap<String, JsonValue>)> = layers.iter().collect();
        sorted.sort_by_key(|(tier, _)| *tier);
        let mut out = EffectiveTieredConfig::default();
        for (tier, map) in sorted {
            for (key, value) in map {
                let restricted = is_restricted_v5_setting(key);
                if *tier == ConfigTier5::Workspace && restricted && !workspace_trusted {
                    out.blocked_keys.push(key.clone());
                    continue;
                }
                out.values.insert(
                    key.clone(),
                    TieredSettingValue {
                        value: value.clone(),
                        origin: *tier,
                        is_modified: *tier != ConfigTier5::Default,
                        locked_by_trust: restricted && !workspace_trusted,
                    },
                );
            }
        }
        out
    }
}

/// Computes a deterministic 64-bit FNV-1a digest for external settings conflict detection.
#[must_use]
pub fn fnv1a_64_bytes(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &byte in bytes {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Checks whether on-disk `settings.jsonc` diverged or became corrupt before writing back.
#[must_use]
pub fn detect_disk_conflict(
    observed_hash: Option<u64>,
    current_disk_bytes: &[u8],
) -> DiskConflictStatus {
    let Ok(text) = core::str::from_utf8(current_disk_bytes) else {
        return DiskConflictStatus::CorruptJsonc;
    };
    if JsoncParser.parse(text).is_err() {
        return DiskConflictStatus::CorruptJsonc;
    }
    if let Some(expected) = observed_hash
        && fnv1a_64_bytes(current_disk_bytes) != expected
    {
        return DiskConflictStatus::ExternalModified;
    }
    DiskConflictStatus::Clean
}
