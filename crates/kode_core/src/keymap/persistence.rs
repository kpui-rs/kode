// @author kongweiguang
#![deny(unsafe_code)]

//! User `keymap.json` incremental delta persistence and `JetBrains` / VS Code config importers.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{BindingSource, KeyBinding, KeymapPresetId, format_chord, parse_chord};
use crate::commands::{ActionRegistry, WhenExpr};

static KEYMAP_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Incremental delta persisted inside `%APPDATA%\kode\keymap.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserBindingDelta {
    pub chord: String,
    pub action: String,
    pub when: Option<String>,
    pub negated: bool,
}

/// Complete serialized user keymap override document (uses `DEFAULT_KEYMAP_PRESET` by default).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserKeymapConfig {
    pub preset: KeymapPresetId,
    pub bindings: Vec<UserBindingDelta>,
}

impl Default for UserKeymapConfig {
    fn default() -> Self {
        Self {
            preset: KeymapPresetId::IntelliJIdea,
            bindings: Vec::new(),
        }
    }
}

impl UserKeymapConfig {
    /// Serializes incremental user keymap overrides into pure JSON without external crates.
    #[must_use]
    pub fn to_json_string(&self) -> String {
        let mut out = String::from("{\"preset\":");
        push_json_str(&mut out, self.preset.as_str());
        out.push_str(",\"bindings\":[");
        for (idx, delta) in self.bindings.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            out.push_str("{\"chord\":");
            push_json_str(&mut out, &delta.chord);
            out.push_str(",\"action\":");
            push_json_str(&mut out, &delta.action);
            if let Some(when) = &delta.when {
                out.push_str(",\"when\":");
                push_json_str(&mut out, when);
            }
            if delta.negated {
                out.push_str(",\"negated\":true");
            }
            out.push('}');
        }
        out.push_str("]}");
        out
    }

    /// Parses user `keymap.json` safely, defaulting unknown presets to `IntelliJIdea`.
    #[must_use]
    pub fn from_json_str(raw: &str) -> Self {
        let raw = crate::decode_text_input(raw);
        let preset = extract_json_string_field(raw, "preset")
            .and_then(|s| KeymapPresetId::from_str_id(&s))
            .unwrap_or_default();
        let mut bindings = Vec::new();
        for obj in extract_json_objects(raw, "bindings") {
            let (Some(chord), Some(action)) = (
                extract_json_string_field(obj, "chord"),
                extract_json_string_field(obj, "action"),
            ) else {
                continue;
            };
            let when = extract_json_string_field(obj, "when");
            let negated = obj.contains("\"negated\":true") || obj.contains("\"negated\": true");
            bindings.push(UserBindingDelta {
                chord,
                action,
                when,
                negated,
            });
        }
        Self { preset, bindings }
    }

    /// Atomically persists `self` to `path` via sibling temp file + `sync_all` + rename.
    pub fn save_atomic(&self, path: &Path) -> std::io::Result<()> {
        let parent = path.parent().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing parent dir")
        })?;
        fs::create_dir_all(parent)?;
        let bytes = self.to_json_string();
        for _ in 0..32 {
            let seq = KEYMAP_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let tmp = parent.join(format!(".kode-keymap-{}-{seq}.tmp", std::process::id()));
            match OpenOptions::new().write(true).create_new(true).open(&tmp) {
                Ok(mut file) => {
                    let res = file.write_all(bytes.as_bytes()).and_then(|()| file.sync_all());
                    drop(file);
                    if let Err(err) = res {
                        let _ = fs::remove_file(&tmp);
                        return Err(err);
                    }
                    if let Err(err) = fs::rename(&tmp, path) {
                        let _ = fs::remove_file(&tmp);
                        return Err(err);
                    }
                    return Ok(());
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not allocate unique temp file",
        ))
    }

    /// Loads `keymap.json` from disk, returning `Default` when missing.
    pub fn load(path: &Path) -> std::io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(raw) => Ok(Self::from_json_str(&raw)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err),
        }
    }

    /// Converts parsed deltas into typed [`KeyBinding`] overrides.
    #[must_use]
    pub fn to_bindings(&self) -> Vec<KeyBinding> {
        self.bindings
            .iter()
            .filter_map(|delta| {
                let chord = parse_chord(&delta.chord)?;
                let when = delta
                    .when
                    .as_deref()
                    .and_then(|expr| WhenExpr::parse(expr).ok());
                Some(KeyBinding {
                    chord,
                    action: delta.action.clone(),
                    when,
                    source: BindingSource::User,
                    negated: delta.negated,
                })
            })
            .collect()
    }
}

/// Non-fatal per-entry warning produced while importing external keymap files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportWarning {
    pub raw_action: String,
    pub reason: String,
}

/// Result of importing `JetBrains` XML/JSON or VS Code `keybindings.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub imported: Vec<KeyBinding>,
    pub warnings: Vec<ImportWarning>,
}

/// Imports `JetBrains` XML keymap shortcuts (`<action id=...><keyboard-shortcut .../></action>`).
///
/// Unknown action IDs emit [`ImportWarning`] entries rather than aborting the whole import.
#[must_use]
pub fn import_jetbrains_xml(xml: &str, registry: &ActionRegistry) -> ImportReport {
    let mut report = ImportReport::default();
    let mut cursor = crate::decode_text_input(xml);
    while let Some(action_start) = cursor.find("<action ") {
        let rest = &cursor[action_start..];
        let Some(action_end) = rest.find("</action>").or_else(|| rest.find("/>")) else {
            break;
        };
        let block = &rest[..action_end];
        cursor = &rest[action_end + 1..];
        let Some(jb_id) = extract_xml_attr(block, "id") else {
            continue;
        };
        let mapped = map_jetbrains_action(jb_id);
        if !registry.contains(mapped) {
            report.warnings.push(ImportWarning {
                raw_action: jb_id.to_owned(),
                reason: "unknown action ID".to_owned(),
            });
            continue;
        }
        let mut sc_cursor = block;
        while let Some(sc_pos) = sc_cursor.find("<keyboard-shortcut ") {
            let sc_rest = &sc_cursor[sc_pos..];
            let Some(sc_end) = sc_rest.find('>') else {
                break;
            };
            let tag = &sc_rest[..sc_end];
            sc_cursor = &sc_rest[sc_end + 1..];
            let Some(first) = extract_xml_attr(tag, "first-keystroke") else {
                continue;
            };
            let chord_spec = match extract_xml_attr(tag, "second-keystroke") {
                Some(second) => format!("{first} {second}"),
                None => first.to_owned(),
            };
            if let Some(chord) = parse_chord(&chord_spec) {
                report.imported.push(KeyBinding {
                    chord,
                    action: mapped.to_owned(),
                    when: None,
                    source: BindingSource::User,
                    negated: false,
                });
            }
        }
    }
    report
}

/// Imports `JetBrains` JSON keymap deltas reusing the `UserKeymapConfig` JSON parser.
#[must_use]
pub fn import_jetbrains_json(raw: &str, registry: &ActionRegistry) -> ImportReport {
    let mut report = ImportReport::default();
    let cfg = UserKeymapConfig::from_json_str(raw);
    for delta in cfg.bindings {
        let mapped = map_jetbrains_action(&delta.action);
        if !registry.contains(mapped) {
            report.warnings.push(ImportWarning {
                raw_action: delta.action,
                reason: "unknown action ID".to_owned(),
            });
            continue;
        }
        if let Some(chord) = parse_chord(&delta.chord) {
            report.imported.push(KeyBinding {
                chord,
                action: mapped.to_owned(),
                when: delta
                    .when
                    .as_deref()
                    .and_then(|w| WhenExpr::parse(w).ok()),
                source: BindingSource::User,
                negated: delta.negated,
            });
        }
    }
    report
}

/// Imports VS Code `keybindings.json` array entries with per-entry unknown-command warnings.
#[must_use]
pub fn import_vscode_keybindings_json(raw: &str, registry: &ActionRegistry) -> ImportReport {
    let mut report = ImportReport::default();
    let trimmed = crate::decode_text_input(raw).trim();
    let body = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);
    for obj in split_top_level_objects(body) {
        let (Some(key), Some(command)) = (
            extract_json_string_field(obj, "key"),
            extract_json_string_field(obj, "command"),
        ) else {
            continue;
        };
        let (negated, bare_cmd) = match command.strip_prefix('-') {
            Some(stripped) => (true, stripped),
            None => (false, command.as_str()),
        };
        let mapped = map_vscode_command(bare_cmd);
        if !registry.contains(mapped) {
            report.warnings.push(ImportWarning {
                raw_action: command,
                reason: "unknown VS Code command".to_owned(),
            });
            continue;
        }
        let Some(chord) = parse_chord(&key) else {
            report.warnings.push(ImportWarning {
                raw_action: command,
                reason: format!("invalid key stroke '{key}'"),
            });
            continue;
        };
        let when = extract_json_string_field(obj, "when")
            .and_then(|w| WhenExpr::parse(&w).ok());
        report.imported.push(KeyBinding {
            chord,
            action: mapped.to_owned(),
            when,
            source: BindingSource::User,
            negated,
        });
    }
    report
}

/// Converts a slice of [`KeyBinding`] values into delta records for persistence.
#[must_use]
pub fn bindings_to_deltas(bindings: &[KeyBinding]) -> Vec<UserBindingDelta> {
    bindings
        .iter()
        .map(|b| UserBindingDelta {
            chord: format_chord(&b.chord),
            action: b.action.clone(),
            when: b.when.as_ref().map(WhenExpr::format_canonical),
            negated: b.negated,
        })
        .collect()
}

fn map_jetbrains_action(id: &str) -> &str {
    match id {
        "GotoFile" => "workbench.quickOpen",
        "GotoAction" => "workbench.commandPalette",
        "GotoLine" => "editor.gotoLine",
        "FindInPath" => "search.findInFiles",
        "GotoDeclaration" => "lsp.gotoDefinition",
        "FindUsages" => "lsp.findReferences",
        "RenameElement" => "lsp.rename",
        "ReformatCode" => "editor.formatDocument",
        "EditorDeleteLine" => "editor.deleteLine",
        "EditorDuplicate" => "editor.duplicateLine",
        "CloseContent" => "view.closeTab",
        other => other,
    }
}

fn map_vscode_command(id: &str) -> &str {
    match id {
        "workbench.action.quickOpen" => "workbench.quickOpen",
        "workbench.action.showCommands" => "workbench.commandPalette",
        "workbench.action.openSettings" => "settings.open",
        "workbench.action.gotoLine" => "editor.gotoLine",
        "workbench.action.findInFiles" => "search.findInFiles",
        "editor.action.revealDefinition" => "lsp.gotoDefinition",
        "editor.action.goToReferences" => "lsp.findReferences",
        "editor.action.rename" => "lsp.rename",
        "editor.action.formatDocument" => "editor.formatDocument",
        "editor.action.deleteLines" => "editor.deleteLine",
        "workbench.action.closeActiveEditor" => "view.closeTab",
        other => other,
    }
}

fn extract_xml_attr<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let needle = format!("{attr}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')?;
    Some(&tag[start..start + end])
}

fn extract_json_string_field(obj: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let after_key = obj.find(&needle)? + needle.len();
    let after_colon = obj[after_key..].split_once(':')?.1.trim_start();
    let body = after_colon.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = body.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => return None,
            },
            other => out.push(other),
        }
    }
    None
}

fn extract_json_objects<'a>(raw: &'a str, key: &str) -> Vec<&'a str> {
    let needle = format!("\"{key}\"");
    let Some(pos) = raw.find(&needle) else {
        return Vec::new();
    };
    let Some(after_colon) = raw[pos + needle.len()..].split_once(':').map(|(_, r)| r) else {
        return Vec::new();
    };
    let trimmed = after_colon.trim_start();
    let Some(inner) = trimmed.strip_prefix('[') else {
        return Vec::new();
    };
    split_top_level_objects(inner)
}

fn split_top_level_objects(raw: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0_usize;
    let mut obj_start = None;
    let mut in_str = false;
    let mut escaped = false;
    for (idx, ch) in raw.char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => {
                if depth == 0 {
                    obj_start = Some(idx);
                }
                depth += 1;
            }
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0
                    && let Some(start) = obj_start.take()
                {
                    out.push(&raw[start..=idx]);
                }
            }
            ']' if depth == 0 => break,
            _ => {}
        }
    }
    out
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
}
