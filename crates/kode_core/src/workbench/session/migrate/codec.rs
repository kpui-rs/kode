// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic session JSONC codec with legacy panel migration at the parse boundary.

use std::fmt::Write as _;

use super::super::{
    RecoveryEntry, RecoveryReason, SessionError, SessionSnapshot, SessionSplit, valid_ratio,
};
use super::{is_runtime_scope_id, is_runtime_scope_key, normalize_layout};
use crate::workbench::jsonc::{JsonValue, JsonValueKind, JsoncParser};

impl SessionSnapshot {
    /// Serializes normalized state as version 2 without runtime scope identities.
    pub fn to_jsonc(&self) -> Result<String, SessionError> {
        Self::validate_parts(&self.open_tabs, &self.split_layout, &self.dirty_recovery)?;
        let (active_panel, split_layout) =
            normalize_layout(self.active_panel.clone(), self.split_layout.clone())?;
        let mut output = String::from("{\"version\":2,\"openTabs\":[");
        push_tabs(&mut output, &self.open_tabs);
        output.push_str("],\"activePanel\":");
        match active_panel {
            Some(panel) => push_json_string(&mut output, &panel),
            None => output.push_str("null"),
        }
        output.push_str(",\"splitLayout\":[");
        push_splits(&mut output, &split_layout);
        output.push_str("],\"dirtyRecovery\":[");
        push_recovery(&mut output, &self.dirty_recovery);
        output.push_str("]}");
        Ok(output)
    }

    /// Parses either a legacy v1 or current v2 snapshot without modifying live state.
    pub fn from_jsonc(source: &str) -> Result<Self, SessionError> {
        parse_session(source, true)
    }
}

/// Parses and validates a complete candidate before constructing the normalized snapshot.
pub(super) fn parse_session(source: &str, allow_v2: bool) -> Result<SessionSnapshot, SessionError> {
    let root = JsoncParser.parse(source).map_err(SessionError::Parse)?;
    let object = root.as_object().ok_or(SessionError::InvalidShape)?;
    validate_root_keys(object)?;
    let version = required_u64(&root, "version")?;
    if version != 1 && !(allow_v2 && version == 2) {
        return Err(SessionError::UnsupportedVersion);
    }
    let tabs = required_array(&root, "openTabs")?
        .iter()
        .map(required_string)
        .collect::<Result<Vec<_>, _>>()?;
    let active_panel = parse_active(&root)?;
    let splits = required_array(&root, "splitLayout")?
        .iter()
        .map(parse_split)
        .collect::<Result<Vec<_>, _>>()?;
    let recovery = required_array(&root, "dirtyRecovery")?
        .iter()
        .map(parse_recovery)
        .collect::<Result<Vec<_>, _>>()?;
    SessionSnapshot::new(tabs, active_panel, splits, recovery)
}

/// Rejects unknown persisted fields but permits explicit topology notes and runtime fields to strip.
fn validate_root_keys(
    object: &std::collections::BTreeMap<String, JsonValue>,
) -> Result<(), SessionError> {
    for key in object.keys() {
        if !matches!(
            key.as_str(),
            "version"
                | "openTabs"
                | "activePanel"
                | "splitLayout"
                | "dirtyRecovery"
                | "editorTopology"
        ) && !is_runtime_scope_key(key)
        {
            return Err(SessionError::InvalidShape);
        }
    }
    Ok(())
}

/// Reads the nullable active panel without coercing invalid JSON types.
fn parse_active(root: &JsonValue) -> Result<Option<String>, SessionError> {
    match root.get("activePanel") {
        Some(value) if matches!(value.kind(), JsonValueKind::Null) => Ok(None),
        Some(value) => required_string(value).map(Some),
        None => Err(SessionError::InvalidShape),
    }
}

/// Parses a split while discarding runtime-only scope fields and retaining unavailable panels.
fn parse_split(value: &JsonValue) -> Result<SessionSplit, SessionError> {
    let object = value.as_object().ok_or(SessionError::InvalidField)?;
    for key in object.keys() {
        if !matches!(key.as_str(), "panelId" | "ratio" | "isPlaceholderPanel")
            && !is_runtime_scope_key(key)
        {
            return Err(SessionError::InvalidShape);
        }
    }
    let panel_id = required_string(value.get("panelId").ok_or(SessionError::InvalidField)?)?;
    if is_runtime_scope_id(&panel_id) {
        return Err(SessionError::InvalidIdentity);
    }
    let ratio = value
        .get("ratio")
        .and_then(JsonValue::as_f64)
        .ok_or(SessionError::InvalidField)?;
    if !valid_ratio(ratio) {
        return Err(SessionError::InvalidSplit);
    }
    Ok(SessionSplit { panel_id, ratio })
}

/// Reconstructs dirty state only when saved and current revisions remain ordered.
fn parse_recovery(value: &JsonValue) -> Result<RecoveryEntry, SessionError> {
    let object = value.as_object().ok_or(SessionError::InvalidField)?;
    if object.len() != 5 {
        return Err(SessionError::InvalidShape);
    }
    let reason =
        match required_string(value.get("reason").ok_or(SessionError::InvalidField)?)?.as_str() {
            "crash" => RecoveryReason::Crash,
            "externalChange" => RecoveryReason::ExternalChange,
            _ => return Err(SessionError::InvalidField),
        };
    RecoveryEntry::new(
        required_string(value.get("documentId").ok_or(SessionError::InvalidField)?)?,
        required_string(value.get("path").ok_or(SessionError::InvalidField)?)?,
        required_u64(value, "savedRevision")?,
        required_u64(value, "currentRevision")?,
        reason,
    )
}

/// Reads only arrays so malformed persisted collections fail before store replacement.
fn required_array<'a>(value: &'a JsonValue, key: &str) -> Result<&'a [JsonValue], SessionError> {
    value
        .get(key)
        .and_then(JsonValue::as_array)
        .ok_or(SessionError::InvalidField)
}

/// Accepts the serialized string type without lossy coercion.
fn required_string(value: &JsonValue) -> Result<String, SessionError> {
    value
        .as_str()
        .map(String::from)
        .ok_or(SessionError::InvalidField)
}

/// Reads an exact unsigned revision field for recovery consistency.
fn required_u64(value: &JsonValue, key: &str) -> Result<u64, SessionError> {
    value
        .get(key)
        .and_then(JsonValue::as_u64)
        .ok_or(SessionError::InvalidField)
}

/// Writes the open-tab array in its original order.
fn push_tabs(output: &mut String, tabs: &[String]) {
    for (index, path) in tabs.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        push_json_string(output, path);
    }
}

/// Writes only persistent panel identity and ratio fields.
fn push_splits(output: &mut String, splits: &[SessionSplit]) {
    for (index, split) in splits.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        output.push_str("{\"panelId\":");
        push_json_string(output, split.panel_id());
        let _ = write!(output, ",\"ratio\":{}}}", split.ratio());
    }
}

/// Writes recovery records with their ordered revision pair.
fn push_recovery(output: &mut String, entries: &[RecoveryEntry]) {
    for (index, entry) in entries.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        output.push_str("{\"documentId\":");
        push_json_string(output, entry.document_id());
        output.push_str(",\"path\":");
        push_json_string(output, entry.path());
        let reason = match entry.reason() {
            RecoveryReason::Crash => "crash",
            RecoveryReason::ExternalChange => "externalChange",
        };
        let _ = write!(
            output,
            ",\"savedRevision\":{},\"currentRevision\":{},\"reason\":\"{}\"}}",
            entry.saved_revision(),
            entry.current_revision(),
            reason
        );
    }
}

/// Escapes control characters using JSON spellings without a serialization dependency.
fn push_json_string(output: &mut String, value: &str) {
    output.push('"');
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            character if character <= '\u{001f}' => {
                let _ = write!(output, "\\u{:04X}", u32::from(character));
            }
            character => output.push(character),
        }
    }
    output.push('"');
}
