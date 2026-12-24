// @author kongweiguang
#![deny(unsafe_code)]

//! Version-one to version-two panel identity migration.

use super::{SessionError, SessionSplit, valid_ratio};
use crate::workbench::dock::{
    EDITOR_PANEL_ID, is_placeholder_panel, is_plugin_panel, is_stable_panel,
};

mod codec;

/// The result of classifying one persisted panel identity.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PanelMigration {
    /// A tool-window panel retained in the dock layout.
    ToolPanel(String),
    /// Editor documents belong to editor topology rather than a duplicate tool window.
    EditorTopology,
    /// A slot retained until its implementation becomes available.
    Placeholder(String),
}

impl PanelMigration {
    /// Returns the persisted panel ID, or `None` for editor topology.
    #[must_use]
    pub fn panel_id(&self) -> Option<&str> {
        match self {
            Self::ToolPanel(id) | Self::Placeholder(id) => Some(id),
            Self::EditorTopology => None,
        }
    }

    /// Returns whether this entry represents editor topology.
    #[must_use]
    pub const fn is_editor_topology(&self) -> bool {
        matches!(self, Self::EditorTopology)
    }

    /// Returns whether this entry is a placeholder slot.
    #[must_use]
    pub const fn is_placeholder_panel(&self) -> bool {
        matches!(self, Self::Placeholder(_))
    }
}

/// Classifies a legacy or current panel ID using the frozen migration table.
#[must_use]
pub fn classify_panel_migration(panel_id: &str) -> PanelMigration {
    match panel_id {
        "explorer" => PanelMigration::ToolPanel(String::from("project")),
        "extensions" => PanelMigration::ToolPanel(String::from("plugins")),
        "source-control" => PanelMigration::ToolPanel(String::from("commit")),
        "run" => PanelMigration::Placeholder(String::from("placeholder:run")),
        EDITOR_PANEL_ID => PanelMigration::EditorTopology,
        _ if is_placeholder_panel(panel_id) => PanelMigration::Placeholder(String::from(panel_id)),
        _ => PanelMigration::ToolPanel(String::from(panel_id)),
    }
}

/// Returns the migrated persistent ID; editor remains identifiable for topology handling.
#[must_use]
pub fn migrate_panel_id(panel_id: &str) -> String {
    match classify_panel_migration(panel_id) {
        PanelMigration::ToolPanel(id) | PanelMigration::Placeholder(id) => id,
        PanelMigration::EditorTopology => String::from(EDITOR_PANEL_ID),
    }
}

/// Migrates a complete v1 JSONC snapshot into the normalized session model.
pub fn migrate_v1_to_v2(source: &str) -> Result<super::SessionSnapshot, SessionError> {
    codec::parse_session(source, false)
}

/// Alias with an explicit session-oriented name.
pub fn migrate_session_v1_to_v2(source: &str) -> Result<super::SessionSnapshot, SessionError> {
    migrate_v1_to_v2(source)
}

/// Migrates v1 JSONC and returns deterministic v2 JSONC text.
pub fn migrate_v1_to_v2_jsonc(source: &str) -> Result<String, SessionError> {
    migrate_v1_to_v2(source)?.to_jsonc()
}

/// Returns whether a key is a runtime-only scope field that must never be persisted.
#[must_use]
pub fn is_runtime_scope_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "scopeid"
            | "scope_id"
            | "scope-id"
            | "panelscope"
            | "panel_scope"
            | "panel-scope"
            | "runtimescope"
            | "runtime_scope"
            | "runtime_scope_id"
    )
}

/// Returns whether a panel value itself contains a runtime scope identity.
#[must_use]
pub fn is_runtime_scope_id(value: &str) -> bool {
    let normalized = value.trim().to_ascii_lowercase();
    normalized.starts_with("scopeid")
        || normalized.starts_with("scope:")
        || normalized.starts_with("scope_")
        || normalized.starts_with("scope-")
        || normalized.contains("runtime.scope")
}

/// Normalizes active and split panel IDs, removes editor duplicates, and deduplicates aliases.
pub(super) fn normalize_layout(
    active_panel: Option<String>,
    split_layout: Vec<SessionSplit>,
) -> Result<(Option<String>, Vec<SessionSplit>), SessionError> {
    let active_panel = match active_panel {
        Some(panel_id) => normalize_active(panel_id)?,
        None => None,
    };
    let mut normalized: Vec<(SessionSplit, bool)> = Vec::with_capacity(split_layout.len());
    for split in split_layout {
        let panel_id = split.panel_id;
        let ratio = split.ratio;
        if !valid_ratio(ratio) {
            return Err(SessionError::InvalidSplit);
        }
        if is_runtime_scope_id(&panel_id) {
            return Err(SessionError::InvalidIdentity);
        }
        let explicit_v2 = is_explicit_v2(&panel_id);
        let migration = classify_panel_migration(&panel_id);
        let Some(migrated_id) = migration.panel_id() else {
            continue;
        };
        validate_persistent_id(migrated_id)?;
        let migrated = SessionSplit {
            panel_id: String::from(migrated_id),
            ratio,
        };
        upsert_split(&mut normalized, migrated, explicit_v2);
    }
    Ok((
        active_panel,
        normalized.into_iter().map(|(split, _)| split).collect(),
    ))
}

/// Normalizes the optional active panel while retaining editor topology as no tool-window active ID.
fn normalize_active(panel_id: String) -> Result<Option<String>, SessionError> {
    if is_runtime_scope_id(&panel_id) {
        return Err(SessionError::InvalidIdentity);
    }
    let migration = classify_panel_migration(&panel_id);
    let Some(migrated_id) = migration.panel_id() else {
        return Ok(None);
    };
    validate_persistent_id(migrated_id)?;
    Ok(Some(String::from(migrated_id)))
}

/// Replaces a legacy alias only when an explicit v2 entry supplies the duplicate.
fn upsert_split(splits: &mut Vec<(SessionSplit, bool)>, split: SessionSplit, explicit_v2: bool) {
    if let Some(index) = splits
        .iter()
        .position(|(existing, _)| existing.panel_id == split.panel_id)
    {
        if explicit_v2 && !splits[index].1 {
            splits[index] = (split, true);
        }
    } else {
        splits.push((split, explicit_v2));
    }
}

/// Identifies entries whose spelling is already explicit in the v2 catalog or plugin namespace.
fn is_explicit_v2(panel_id: &str) -> bool {
    is_stable_panel(panel_id) || is_plugin_panel(panel_id) || is_placeholder_panel(panel_id)
}

/// Validates persistent IDs without restricting extension-owned or temporarily unavailable names.
fn validate_persistent_id(panel_id: &str) -> Result<(), SessionError> {
    if panel_id.is_empty()
        || panel_id.len() > 128
        || panel_id.chars().any(|character| character <= '\u{001f}')
        || is_runtime_scope_id(panel_id)
    {
        return Err(SessionError::InvalidIdentity);
    }
    Ok(())
}

impl super::SessionSnapshot {
    /// Loads only a v1 snapshot through the explicit migration entry point.
    pub fn migrate_v1_to_v2(source: &str) -> Result<Self, SessionError> {
        codec::parse_session(source, false)
    }
}
