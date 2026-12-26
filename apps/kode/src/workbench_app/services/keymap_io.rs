// @author kongweiguang
#![deny(unsafe_code)]
#![cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "Used by keymap settings export/import actions and round-trip tests."
    )
)]

//! Atomic `keybindings.jsonc` export/import round-trip preserving overrides and conflict checks.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::commands::WhenExpr;
use kode_core::keymap::{
    BindingSource, KeyBinding, KeymapConflict, KeymapPresetId, UserBindingDelta, UserKeymapConfig,
    detect_keymap_conflicts, parse_chord,
};
use kode_core::workbench::jsonc::{JsonValue, JsoncParser};

/// Canonical user-facing exported keybindings filename.
pub(crate) const KEYBINDINGS_FILE_NAME: &str = "keybindings.jsonc";

static EXPORT_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Summary produced when importing `keybindings.jsonc` into a user data directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeymapImportOutcome {
    pub(crate) config: UserKeymapConfig,
    pub(crate) conflicts: Vec<KeymapConflict>,
    pub(crate) warnings: Vec<String>,
}

/// Formats `config` as commented JSONC ready for export or manual editing.
#[must_use]
pub(crate) fn format_keybindings_jsonc(config: &UserKeymapConfig) -> String {
    let mut out = String::from("// Kode user keybindings (JSONC)\n{\n  \"preset\": ");
    push_json_string(&mut out, config.preset.as_str());
    out.push_str(",\n  \"bindings\": [");
    if !config.bindings.is_empty() {
        out.push('\n');
    }
    for (idx, delta) in config.bindings.iter().enumerate() {
        if idx > 0 {
            out.push_str(",\n");
        }
        out.push_str("    { \"chord\": ");
        push_json_string(&mut out, &delta.chord);
        out.push_str(", \"action\": ");
        push_json_string(&mut out, &delta.action);
        if let Some(when) = &delta.when {
            out.push_str(", \"when\": ");
            push_json_string(&mut out, when);
        }
        if delta.negated {
            out.push_str(", \"negated\": true");
        }
        out.push_str(" }");
    }
    if !config.bindings.is_empty() {
        out.push('\n');
        out.push_str("  ");
    }
    out.push_str("]\n}\n");
    out
}

/// Atomically writes `config` as `keybindings.jsonc` via temp file + `sync_all` + rename.
pub(crate) fn export_keybindings_jsonc(
    config: &UserKeymapConfig,
    target_path: &Path,
) -> std::io::Result<()> {
    let parent = target_path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing parent directory")
    })?;
    fs::create_dir_all(parent)?;
    let payload = format_keybindings_jsonc(config);
    for _ in 0..32 {
        let seq = EXPORT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".kode-keybindings-{}-{seq}.tmp", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(mut file) => {
                let write_res = file
                    .write_all(payload.as_bytes())
                    .and_then(|()| file.sync_all());
                drop(file);
                if let Err(err) = write_res {
                    let _ = fs::remove_file(&tmp);
                    return Err(err);
                }
                if let Err(err) = fs::rename(&tmp, target_path) {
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
        "could not allocate unique keybindings export temp file",
    ))
}

/// Imports a BOM/comment-tolerant `keybindings.jsonc` file into a target `user_data_dir`.
pub(crate) fn import_keybindings_jsonc(
    source_path: &Path,
    user_data_dir: &Path,
    base_bindings: &[KeyBinding],
) -> Result<KeymapImportOutcome, String> {
    let raw = fs::read_to_string(source_path)
        .map_err(|err| format!("failed to read {}: {err}", source_path.display()))?;
    let root = JsoncParser
        .parse(kode_core::decode_text_input(&raw))
        .map_err(|err| format!("invalid keybindings.jsonc syntax: {err:?}"))?;
    let Some(obj) = root.as_object() else {
        return Err("keybindings.jsonc root must be an object".to_owned());
    };
    let mut warnings = Vec::new();
    let preset = match obj.get("preset").and_then(JsonValue::as_str) {
        Some(raw_preset) => match KeymapPresetId::from_str_id(raw_preset) {
            Some(known) => known,
            None => {
                warnings.push(format!("unknown preset '{raw_preset}', defaulted to intellij-idea"));
                KeymapPresetId::default()
            }
        },
        None => KeymapPresetId::default(),
    };
    let bindings = parse_binding_deltas(obj.get("bindings"), &mut warnings);
    let config = UserKeymapConfig { preset, bindings };
    fs::create_dir_all(user_data_dir)
        .map_err(|err| format!("failed to create user data dir: {err}"))?;
    config
        .save_atomic(&user_data_dir.join("keymap.json"))
        .map_err(|err| format!("failed to persist keymap.json: {err}"))?;
    export_keybindings_jsonc(&config, &user_data_dir.join(KEYBINDINGS_FILE_NAME))
        .map_err(|err| format!("failed to persist keybindings.jsonc: {err}"))?;
    let effective = merge_effective_bindings(base_bindings, &config);
    let conflicts = detect_keymap_conflicts(&effective);
    Ok(KeymapImportOutcome {
        config,
        conflicts,
        warnings,
    })
}

fn parse_binding_deltas(
    value: Option<&JsonValue>,
    warnings: &mut Vec<String>,
) -> Vec<UserBindingDelta> {
    let Some(items) = value.and_then(JsonValue::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            warnings.push(format!("entry {idx}: expected object"));
            continue;
        };
        let Some(chord) = obj.get("chord").and_then(JsonValue::as_str) else {
            warnings.push(format!("entry {idx}: missing chord"));
            continue;
        };
        let Some(action) = obj.get("action").and_then(JsonValue::as_str) else {
            warnings.push(format!("entry {idx}: missing action"));
            continue;
        };
        if !is_valid_imported_chord(chord) {
            warnings.push(format!("entry {idx}: invalid chord '{chord}'"));
            continue;
        }
        let when = match obj.get("when").and_then(JsonValue::as_str) {
            Some(expr) if WhenExpr::parse(expr).is_ok() => Some(expr.to_owned()),
            Some(expr) => {
                warnings.push(format!("entry {idx}: ignored invalid when '{expr}'"));
                None
            }
            None => None,
        };
        let negated = obj
            .get("negated")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);
        out.push(UserBindingDelta {
            chord: chord.to_owned(),
            action: action.to_owned(),
            when,
            negated,
        });
    }
    out
}

fn is_valid_imported_chord(chord: &str) -> bool {
    let Some(parsed) = parse_chord(chord) else {
        return false;
    };
    if chord.trim().eq_ignore_ascii_case("double shift") {
        return true;
    }
    parsed.iter().all(|stroke| {
        !stroke.key.is_empty()
            && (stroke.key.chars().count() == 1
                || stroke.key.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_'))
    }) && chord.split_whitespace().all(|token| {
        let mut non_mod_count = 0_usize;
        for part in token.split('+') {
            let tok = part.trim();
            if tok.is_empty() {
                continue;
            }
            let is_mod = tok.eq_ignore_ascii_case("ctrl")
                || tok.eq_ignore_ascii_case("control")
                || tok.eq_ignore_ascii_case("shift")
                || tok.eq_ignore_ascii_case("alt")
                || tok.eq_ignore_ascii_case("option")
                || tok.eq_ignore_ascii_case("meta")
                || tok.eq_ignore_ascii_case("cmd")
                || tok.eq_ignore_ascii_case("win");
            if !is_mod {
                non_mod_count += 1;
            }
        }
        non_mod_count <= 1
    })
}

fn merge_effective_bindings(
    base_bindings: &[KeyBinding],
    config: &UserKeymapConfig,
) -> Vec<KeyBinding> {
    let mut effective = base_bindings.to_vec();
    for override_binding in config.to_bindings() {
        if override_binding.negated {
            effective.retain(|b| {
                !(b.action == override_binding.action && b.chord == override_binding.chord)
            });
        } else {
            effective.push(KeyBinding {
                source: BindingSource::User,
                ..override_binding
            });
        }
    }
    effective
}

fn push_json_string(out: &mut String, s: &str) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn keymap_jsonc_export_import_round_trip_preserves_overrides_and_conflicts() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!("kode-keymap-io-{}-{nanos}", std::process::id()));
        let export_path = root.join("exported").join(KEYBINDINGS_FILE_NAME);
        let fresh_data_dir = root.join("fresh-user-data");
        let original = UserKeymapConfig {
            preset: KeymapPresetId::VsCode,
            bindings: vec![
                UserBindingDelta {
                    chord: "Ctrl+Shift+K".to_owned(),
                    action: "editor.deleteLine".to_owned(),
                    when: Some("editorFocus".to_owned()),
                    negated: false,
                },
                UserBindingDelta {
                    chord: "Ctrl+P".to_owned(),
                    action: "workbench.quickOpen".to_owned(),
                    when: None,
                    negated: false,
                },
                UserBindingDelta {
                    chord: "Ctrl+Alt+S".to_owned(),
                    action: "settings.open".to_owned(),
                    when: None,
                    negated: true,
                },
            ],
        };
        export_keybindings_jsonc(&original, &export_path)
            .unwrap_or_else(|e| panic!("export failed: {e}"));
        let raw_exported = fs::read_to_string(&export_path).unwrap_or_else(|e| panic!("{e}"));
        assert!(raw_exported.starts_with("// Kode user keybindings"));
        // Inject BOM, trailing comma, and one invalid chord to prove resilient JSONC parsing.
        let augmented = raw_exported.replace(
            "    { \"chord\": \"Ctrl+Alt+S\"",
            "    { \"chord\": \"NotAKey+???\", \"action\": \"bad.action\" },\n    { \"chord\": \"Ctrl+Alt+S\"",
        );
        let augmented = format!("\u{feff}{}", augmented.replace("  ]\n}", "  ],\n}"));
        fs::write(&export_path, augmented).unwrap_or_else(|e| panic!("{e}"));

        let base_bindings = vec![
            KeyBinding {
                chord: parse_chord("Ctrl+P").unwrap_or_else(|| panic!("chord")),
                action: "editor.print".to_owned(),
                when: None,
                source: BindingSource::Preset,
                negated: false,
            },
            KeyBinding {
                chord: parse_chord("Ctrl+Alt+S").unwrap_or_else(|| panic!("chord")),
                action: "settings.open".to_owned(),
                when: None,
                source: BindingSource::Preset,
                negated: false,
            },
        ];
        let outcome = import_keybindings_jsonc(&export_path, &fresh_data_dir, &base_bindings)
            .unwrap_or_else(|e| panic!("import failed: {e}"));
        assert_eq!(outcome.config, original);
        assert_eq!(outcome.warnings.len(), 1);
        assert!(outcome.warnings[0].contains("invalid chord"));
        assert!(
            outcome
                .conflicts
                .iter()
                .any(|c| c.action_a == "editor.print" && c.action_b == "workbench.quickOpen"),
            "expected Ctrl+P conflict detection, got {:?}",
            outcome.conflicts
        );
        let reloaded = UserKeymapConfig::load(&fresh_data_dir.join("keymap.json"))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(reloaded, original);
        assert!(fresh_data_dir.join(KEYBINDINGS_FILE_NAME).is_file());
        let _ = fs::remove_dir_all(&root);
    }
}
