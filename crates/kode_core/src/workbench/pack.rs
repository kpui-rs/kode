// @author kongweiguang
#![deny(unsafe_code)]

//! Strict schema parsing for themes, keymaps, executable descriptors, and dock presets.

use std::sync::Arc;

use crate::services::{CommandId, ContextPredicate, ContextValue, ProcessSpec, TaskDescriptor};

use super::config::{
    ConfigItem, ConfigSource, ExecutableDescriptor, ExecutableKind, WorkbenchPack,
};
use super::dock::{DockPane, DockPreset};
use super::jsonc::{JsonValue, JsonValueKind};
use super::keymap::{KeySequence, KeymapBinding};
use super::theme::{Theme, TokenColorRule};

mod helpers;
use helpers::{
    bounded_array, check_unique_ids, failure, parse_string_array, parse_string_map,
    required_string, strict_object, string_field, theme_failure,
};

/// Maximum declared settings or individual contribution records in one pack file.
pub(super) const MAX_CONTRIBUTIONS_PER_PACK: usize = 256;

#[derive(Clone, Debug)]
pub(super) struct SchemaError {
    pub(super) field_path: String,
    pub(super) line: usize,
    pub(super) column: usize,
    pub(super) message: String,
}

/// Validates one parsed JSONC document into private immutable candidate records.
pub(super) fn parse_pack(
    source: ConfigSource,
    root: &JsonValue,
) -> Result<WorkbenchPack, SchemaError> {
    validate_root(root)?;
    let mut pack = WorkbenchPack::new(source);
    parse_settings(&mut pack, root)?;
    parse_themes(&mut pack, root)?;
    parse_keymaps(&mut pack, root)?;
    parse_tasks(&mut pack, root)?;
    parse_executables(&mut pack, root)?;
    parse_dock_presets(&mut pack, root)?;
    if pack.contribution_count() > MAX_CONTRIBUTIONS_PER_PACK {
        return Err(failure(root, "$", "pack contribution count exceeds budget"));
    }
    check_unique_ids(&pack, root)?;
    Ok(pack)
}

/// Rejects unknown root keys before any nested record is compiled.
fn validate_root(root: &JsonValue) -> Result<(), SchemaError> {
    let object = root
        .as_object()
        .ok_or_else(|| failure(root, "$", "pack root must be an object"))?;
    for (key, value) in object {
        if !matches!(
            key.as_str(),
            "settings"
                | "themes"
                | "keymaps"
                | "tasks"
                | "lspServers"
                | "formatters"
                | "dockPresets"
        ) {
            return Err(failure(value, &format!("$.{key}"), "unknown pack field"));
        }
    }
    Ok(())
}

/// Keeps settings opaque while attaching each value to its exact JSON field path.
fn parse_settings(pack: &mut WorkbenchPack, root: &JsonValue) -> Result<(), SchemaError> {
    let Some(settings) = root.get("settings") else {
        return Ok(());
    };
    let map = settings
        .as_object()
        .ok_or_else(|| failure(settings, "$.settings", "settings must be an object"))?;
    if map.len() > MAX_CONTRIBUTIONS_PER_PACK {
        return Err(failure(
            settings,
            "$.settings",
            "settings count exceeds pack budget",
        ));
    }
    for (key, value) in map {
        if key.is_empty() || key.len() > 128 {
            return Err(failure(
                value,
                &format!("$.settings.{key}"),
                "invalid setting key",
            ));
        }
        pack.settings.push(located(
            format!("$.settings.{key}"),
            value,
            (key.clone(), value.clone()),
        ));
    }
    Ok(())
}

/// Parses the bounded theme list independently so one source path is retained per theme.
fn parse_themes(pack: &mut WorkbenchPack, root: &JsonValue) -> Result<(), SchemaError> {
    let Some(themes) = root.get("themes") else {
        return Ok(());
    };
    for (index, value) in bounded_array(themes, "$.themes", 64)?.iter().enumerate() {
        let path = format!("$.themes[{index}]");
        pack.themes
            .push(located(path.clone(), value, parse_theme(value, &path)?));
    }
    Ok(())
}

/// Parses normalized chord bindings while leaving command availability to reference resolution.
fn parse_keymaps(pack: &mut WorkbenchPack, root: &JsonValue) -> Result<(), SchemaError> {
    let Some(keymaps) = root.get("keymaps") else {
        return Ok(());
    };
    for (index, value) in bounded_array(keymaps, "$.keymaps", 128)?.iter().enumerate() {
        let path = format!("$.keymaps[{index}]");
        pack.keymaps
            .push(located(path.clone(), value, parse_keymap(value, &path)?));
    }
    Ok(())
}

/// Constructs existing frozen task descriptors without granting process execution.
fn parse_tasks(pack: &mut WorkbenchPack, root: &JsonValue) -> Result<(), SchemaError> {
    let Some(tasks) = root.get("tasks") else {
        return Ok(());
    };
    for (index, value) in bounded_array(tasks, "$.tasks", 64)?.iter().enumerate() {
        let path = format!("$.tasks[{index}]");
        pack.tasks
            .push(located(path.clone(), value, parse_task(value, &path)?));
    }
    Ok(())
}

/// Parses LSP and formatter process specs as inert declarations under one count cap.
fn parse_executables(pack: &mut WorkbenchPack, root: &JsonValue) -> Result<(), SchemaError> {
    for (field, kind) in [
        ("lspServers", ExecutableKind::LanguageServer),
        ("formatters", ExecutableKind::Formatter),
    ] {
        let Some(values) = root.get(field) else {
            continue;
        };
        let root_path = format!("$.{field}");
        for (index, value) in bounded_array(values, &root_path, 64)?.iter().enumerate() {
            let path = format!("{root_path}[{index}]");
            pack.executables.push(located(
                path.clone(),
                value,
                parse_executable(value, &path, kind)?,
            ));
        }
    }
    Ok(())
}

/// Validates every dock panel before a preset can enter the generation candidate.
fn parse_dock_presets(pack: &mut WorkbenchPack, root: &JsonValue) -> Result<(), SchemaError> {
    let Some(presets) = root.get("dockPresets") else {
        return Ok(());
    };
    for (index, value) in bounded_array(presets, "$.dockPresets", 64)?
        .iter()
        .enumerate()
    {
        let path = format!("$.dockPresets[{index}]");
        pack.dock_presets.push(located(
            path.clone(),
            value,
            parse_dock_preset(value, &path)?,
        ));
    }
    Ok(())
}

/// Preserves the source coordinate used later for exact reload diagnostics.
fn located<T>(field_path: String, source: &JsonValue, value: T) -> ConfigItem<T> {
    ConfigItem {
        field_path,
        line: source.line(),
        column: source.column(),
        value,
    }
}

/// Accepts only the intentionally supported VS Code color-theme fields.
fn parse_theme(value: &JsonValue, path: &str) -> Result<Theme, SchemaError> {
    let object = strict_object(
        value,
        path,
        &["id", "colors", "tokenColors", "semanticTokenColors"],
    )?;
    let id = string_field(object, value, "id", path)?;
    let colors = object
        .get("colors")
        .map(|value| parse_string_map(value, &format!("{path}.colors")))
        .transpose()?
        .unwrap_or_default();
    let semantic = object
        .get("semanticTokenColors")
        .map(|value| parse_string_map(value, &format!("{path}.semanticTokenColors")))
        .transpose()?
        .unwrap_or_default();
    let token_colors = object
        .get("tokenColors")
        .map(|value| parse_token_colors(value, &format!("{path}.tokenColors")))
        .transpose()?
        .unwrap_or_default();
    Theme::new(id, colors, token_colors, semantic)
        .map_err(|error| theme_failure(value, path, error))
}

/// Converts the VS Code scope forms into bounded, validated token rules.
fn parse_token_colors(value: &JsonValue, path: &str) -> Result<Vec<TokenColorRule>, SchemaError> {
    let values = bounded_array(value, path, 256)?;
    let mut result = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        let item_path = format!("{path}[{index}]");
        let object = strict_object(value, &item_path, &["scope", "settings"])?;
        let scope_value = object
            .get("scope")
            .ok_or_else(|| failure(value, &format!("{item_path}.scope"), "scope is required"))?;
        let scopes = match scope_value.kind() {
            JsonValueKind::String(scope) => vec![scope.clone()],
            JsonValueKind::Array(values) => values
                .iter()
                .enumerate()
                .map(|(scope_index, scope)| {
                    required_string(scope, &format!("{item_path}.scope[{scope_index}]"))
                })
                .collect::<Result<Vec<_>, _>>()?,
            _ => {
                return Err(failure(
                    scope_value,
                    &format!("{item_path}.scope"),
                    "scope must be text or an array",
                ));
            }
        };
        let settings = object.get("settings").ok_or_else(|| {
            failure(
                value,
                &format!("{item_path}.settings"),
                "token settings are required",
            )
        })?;
        let settings = strict_object(
            settings,
            &format!("{item_path}.settings"),
            &["foreground", "fontStyle"],
        )?;
        let foreground = settings
            .get("foreground")
            .map(|item| required_string(item, &format!("{item_path}.settings.foreground")))
            .transpose()?;
        let font_style = settings
            .get("fontStyle")
            .map(|item| required_string(item, &format!("{item_path}.settings.fontStyle")))
            .transpose()?;
        let rule = TokenColorRule::new(scopes, foreground, font_style)
            .map_err(|error| theme_failure(value, &item_path, error))?;
        result.push(rule);
    }
    Ok(result)
}

/// Parses a chord and existing command id without invoking either service.
fn parse_keymap(value: &JsonValue, path: &str) -> Result<KeymapBinding, SchemaError> {
    let object = strict_object(value, path, &["key", "command", "when"])?;
    let sequence_text = string_field(object, value, "key", path)?;
    let sequence = KeySequence::parse(&sequence_text)
        .map_err(|error| failure(value, &format!("{path}.key"), &error.to_string()))?;
    let command = string_field(object, value, "command", path)?;
    let when = object
        .get("when")
        .map(|predicate| parse_predicate(predicate, &format!("{path}.when"), 0))
        .transpose()?
        .unwrap_or_else(|| ContextPredicate::All(Vec::new()));
    Ok(KeymapBinding::new(sequence, CommandId::new(command), when))
}

/// Restricts recursive context expressions independently of the JSON parser depth cap.
fn parse_predicate(
    value: &JsonValue,
    path: &str,
    depth: usize,
) -> Result<ContextPredicate, SchemaError> {
    if depth > 16 {
        return Err(failure(value, path, "context predicate depth exceeds 16"));
    }
    if let Some(name) = value.as_str() {
        return Ok(ContextPredicate::Present(name.to_owned()));
    }
    let object = value
        .as_object()
        .ok_or_else(|| failure(value, path, "context predicate must be a string or object"))?;
    if object.len() == 1 && object.contains_key("present") {
        let key = required_string(&object["present"], &format!("{path}.present"))?;
        return Ok(ContextPredicate::Present(key));
    }
    if object.contains_key("key") && object.contains_key("equals") && object.len() == 2 {
        let key = string_field(object, value, "key", path)?;
        let expected = match object.get("equals").map(JsonValue::kind) {
            Some(JsonValueKind::Bool(boolean)) => ContextValue::Bool(*boolean),
            Some(JsonValueKind::Number(number)) => number
                .parse::<i64>()
                .map(ContextValue::Integer)
                .map_err(|_| {
                    failure(
                        &object["equals"],
                        &format!("{path}.equals"),
                        "predicate integers must fit i64",
                    )
                })?,
            Some(JsonValueKind::String(text)) => ContextValue::Text(Arc::from(text.as_str())),
            _ => {
                return Err(failure(
                    &object["equals"],
                    &format!("{path}.equals"),
                    "unsupported predicate value",
                ));
            }
        };
        return Ok(ContextPredicate::Equals(key, expected));
    }
    for (field, all) in [("all", true), ("any", false)] {
        if object.len() == 1 && object.contains_key(field) {
            let children = bounded_array(&object[field], &format!("{path}.{field}"), 32)?;
            if children.is_empty() {
                return Err(failure(
                    &object[field],
                    &format!("{path}.{field}"),
                    "predicate list cannot be empty",
                ));
            }
            let predicates = children
                .iter()
                .enumerate()
                .map(|(index, child)| {
                    parse_predicate(child, &format!("{path}.{field}[{index}]"), depth + 1)
                })
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(if all {
                ContextPredicate::All(predicates)
            } else {
                ContextPredicate::Any(predicates)
            });
        }
    }
    if object.len() == 1 && object.contains_key("not") {
        return parse_predicate(&object["not"], &format!("{path}.not"), depth + 1)
            .map(|predicate| ContextPredicate::Not(Box::new(predicate)));
    }
    Err(failure(value, path, "unsupported context predicate shape"))
}

/// Builds a shell-free task descriptor while keeping trust authorization separate.
fn parse_task(value: &JsonValue, path: &str) -> Result<TaskDescriptor, SchemaError> {
    let object = strict_object(value, path, &["id", "executable", "args"])?;
    let id = string_field(object, value, "id", path)?;
    let executable = string_field(object, value, "executable", path)?;
    let arguments = object
        .get("args")
        .map(|args| parse_string_array(args, &format!("{path}.args"), 128))
        .transpose()?
        .unwrap_or_default();
    if id.is_empty() || id.len() > 128 || executable.is_empty() || executable.len() > 1024 {
        return Err(failure(
            value,
            path,
            "task id or executable exceeds its valid range",
        ));
    }
    Ok(TaskDescriptor {
        id,
        executable,
        arguments,
    })
}

/// Parses language-server and formatter data without creating a process handle.
fn parse_executable(
    value: &JsonValue,
    path: &str,
    kind: ExecutableKind,
) -> Result<ExecutableDescriptor, SchemaError> {
    let object = strict_object(value, path, &["id", "executable", "args", "languages"])?;
    let id = string_field(object, value, "id", path)?;
    let executable = string_field(object, value, "executable", path)?;
    let arguments = object
        .get("args")
        .map(|args| parse_string_array(args, &format!("{path}.args"), 128))
        .transpose()?
        .unwrap_or_default();
    let languages = object
        .get("languages")
        .map(|items| parse_string_array(items, &format!("{path}.languages"), 64))
        .transpose()?
        .unwrap_or_default();
    ExecutableDescriptor::new(
        id,
        kind,
        ProcessSpec {
            executable,
            arguments,
        },
        languages,
    )
    .map_err(|message| failure(value, path, message))
}

/// Validates known panels, positive ratios, and the fixed dock item limit.
fn parse_dock_preset(value: &JsonValue, path: &str) -> Result<DockPreset, SchemaError> {
    let object = strict_object(value, path, &["id", "panels"])?;
    let id = string_field(object, value, "id", path)?;
    let panels = object
        .get("panels")
        .ok_or_else(|| failure(value, &format!("{path}.panels"), "panels are required"))?;
    let panels = bounded_array(panels, &format!("{path}.panels"), 16)?;
    let mut panes = Vec::with_capacity(panels.len());
    for (index, panel) in panels.iter().enumerate() {
        let panel_path = format!("{path}.panels[{index}]");
        let panel_object = strict_object(panel, &panel_path, &["panel", "ratio"])?;
        let panel_id = string_field(panel_object, panel, "panel", &panel_path)?;
        let ratio = panel_object
            .get("ratio")
            .and_then(JsonValue::as_f64)
            .ok_or_else(|| {
                failure(
                    panel,
                    &format!("{panel_path}.ratio"),
                    "ratio must be a finite number",
                )
            })?;
        panes.push(
            DockPane::new(panel_id, ratio)
                .map_err(|error| failure(panel, &panel_path, &error.to_string()))?,
        );
    }
    DockPreset::new(id, panes).map_err(|error| failure(value, path, &error.to_string()))
}
