// @author kongweiguang
#![deny(unsafe_code)]

//! Shared path-aware schema validation helpers.

use std::collections::{BTreeMap, BTreeSet};

use crate::workbench::theme::ThemeError;

use super::super::config::WorkbenchPack;
use super::super::jsonc::JsonValue;
use super::SchemaError;

/// Parses a bounded palette object and keeps field spelling stable for consumers.
pub(super) fn parse_string_map(
    value: &JsonValue,
    path: &str,
) -> Result<BTreeMap<String, String>, SchemaError> {
    let object = value
        .as_object()
        .ok_or_else(|| failure(value, path, "color palette must be an object"))?;
    if object.len() > 512 {
        return Err(failure(value, path, "palette count exceeds budget"));
    }
    object
        .iter()
        .map(|(key, value)| {
            if key.is_empty() {
                return Err(failure(value, path, "palette keys cannot be empty"));
            }
            Ok((
                key.clone(),
                required_string(value, &format!("{path}.{key}"))?,
            ))
        })
        .collect()
}

/// Reads a capped string list for process arguments and language selectors.
pub(super) fn parse_string_array(
    value: &JsonValue,
    path: &str,
    limit: usize,
) -> Result<Vec<String>, SchemaError> {
    bounded_array(value, path, limit)?
        .iter()
        .enumerate()
        .map(|(index, item)| required_string(item, &format!("{path}[{index}]")))
        .collect()
}

/// Applies collection bounds before schema code allocates derived records.
pub(super) fn bounded_array<'a>(
    value: &'a JsonValue,
    path: &str,
    limit: usize,
) -> Result<&'a [JsonValue], SchemaError> {
    let values = value
        .as_array()
        .ok_or_else(|| failure(value, path, "field must be an array"))?;
    if values.len() > limit {
        return Err(failure(value, path, "array count exceeds schema budget"));
    }
    Ok(values)
}

/// Rejects unknown fields so unsupported pack semantics cannot be silently ignored.
pub(super) fn strict_object<'a>(
    value: &'a JsonValue,
    path: &str,
    allowed: &[&str],
) -> Result<&'a BTreeMap<String, JsonValue>, SchemaError> {
    let object = value
        .as_object()
        .ok_or_else(|| failure(value, path, "field must be an object"))?;
    for (key, child) in object {
        if !allowed.contains(&key.as_str()) {
            return Err(failure(child, &format!("{path}.{key}"), "unknown field"));
        }
    }
    Ok(object)
}

/// Requires one named text field and points missing-field errors at the containing record.
pub(super) fn string_field(
    object: &BTreeMap<String, JsonValue>,
    parent: &JsonValue,
    key: &str,
    path: &str,
) -> Result<String, SchemaError> {
    object
        .get(key)
        .ok_or_else(|| {
            failure(
                parent,
                &format!("{path}.{key}"),
                "required string field is missing",
            )
        })
        .and_then(|value| required_string(value, &format!("{path}.{key}")))
}

/// Converts only an actual JSON string so coercions cannot alter identifiers.
pub(super) fn required_string(value: &JsonValue, path: &str) -> Result<String, SchemaError> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| failure(value, path, "field must be a string"))
}

/// Rejects duplicate ids within one source while allowing cross-tier overrides.
pub(super) fn check_unique_ids(pack: &WorkbenchPack, root: &JsonValue) -> Result<(), SchemaError> {
    check_unique(
        pack.themes.iter().map(|item| item.value.id()),
        root,
        "$.themes",
    )?;
    check_unique(
        pack.tasks.iter().map(|item| item.value.id.as_str()),
        root,
        "$.tasks",
    )?;
    check_unique(
        pack.executables
            .iter()
            .map(|item| (item.value.kind(), item.value.id())),
        root,
        "$.executables",
    )?;
    check_unique(
        pack.dock_presets.iter().map(|item| item.value.id()),
        root,
        "$.dockPresets",
    )?;
    Ok(())
}

/// Performs one deterministic duplicate check over a bounded record sequence.
fn check_unique<'a, T, I>(values: I, root: &JsonValue, path: &str) -> Result<(), SchemaError>
where
    T: Ord + 'a,
    I: IntoIterator<Item = T>,
{
    let mut seen = BTreeSet::new();
    if values.into_iter().any(|value| !seen.insert(value)) {
        Err(failure(root, path, "duplicate id in pack"))
    } else {
        Ok(())
    }
}

/// Maps theme model errors to source coordinates at the declaring theme record.
pub(super) fn theme_failure(value: &JsonValue, path: &str, error: ThemeError) -> SchemaError {
    failure(value, path, &error.to_string())
}

/// Creates a schema failure carrying its exact field path and source token location.
pub(super) fn failure(value: &JsonValue, path: &str, message: &str) -> SchemaError {
    SchemaError {
        field_path: path.to_owned(),
        line: value.line(),
        column: value.column(),
        message: message.to_owned(),
    }
}
