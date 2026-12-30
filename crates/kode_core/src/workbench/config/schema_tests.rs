// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for declarative `SettingSpec` layering, diagnostics, and atomic saves.

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{
    BUILTIN_SETTING_SPECS, ConfigProblemSeverity, ConfigTier5, ConfigWriteError, SettingKind,
    load_layered_config, search_setting_specs, setting_spec, specs_for_category,
    write_setting_atomic_checked,
};
use crate::workbench::config::schema_16::SettingsCategory16;
use crate::workbench::config::tiers::fnv1a_64_bytes;

#[test]
fn layered_config_resolves_precedence_and_reports_exact_line_col_problems() {
    let user = "{\n  // comment preserved\n  \"editor\": {\n    \"fontSize\": 18\n  },\n  \"workbench.colorTheme\": \"kode-light\"\n}\n";
    let workspace = "{\n  \"editor.fontSize\": 99,\n  \"terminal.shell\": \"cmd\",\n  \"workbench.locale\": \"zh-CN\",\n  \"ai.apiKey\": \"sk-secret\",\n  \"unknown.futureKey\": true\n}\n";

    let res = load_layered_config(
        &[
            (ConfigTier5::Global, "user/settings.jsonc", user),
            (ConfigTier5::Workspace, "ws/settings.jsonc", workspace),
        ],
    );
    // Out-of-range fontSize was skipped, so user value 18 wins.
    assert_eq!(res.effective.get_u64("editor.fontSize"), Some(18));
    assert_eq!(
        res.effective.get("editor.fontSize").map(|v| v.origin),
        Some(ConfigTier5::Global)
    );
    // Workspace unknown key is preserved for forward compatibility.
    assert_eq!(res.effective.get_bool("unknown.futureKey"), Some(true));
    // User-only locale stays restricted; the workspace shell value is applied.
    assert_eq!(res.effective.get_str("workbench.locale"), Some("en-US"));
    assert_eq!(res.effective.get_str("terminal.shell"), Some("cmd"));
    assert!(res.effective.get("ai.apiKey").is_none());

    assert!(res.problems.iter().any(|p| {
        p.field.as_deref() == Some("editor.fontSize")
            && p.line == 2
            && p.severity == ConfigProblemSeverity::Error
    }));
    assert!(res.problems.iter().any(|p| {
        p.field.as_deref() == Some("workbench.locale")
            && p.line == 4
            && p.severity == ConfigProblemSeverity::Warning
    }));
    assert!(res.problems.iter().any(|p| {
        p.field.as_deref() == Some("ai.apiKey")
            && p.line == 5
            && p.severity == ConfigProblemSeverity::Error
    }));
}

#[test]
fn syntax_errors_record_location_without_dropping_other_tiers() {
    let user = "{ \"editor.wordWrap\": true }";
    let broken_ws = "{\n  \"editor.tabSize\": ,\n}";
    let res = load_layered_config(
        &[
            (ConfigTier5::Global, "user.jsonc", user),
            (ConfigTier5::Workspace, "ws.jsonc", broken_ws),
        ],
    );
    assert_eq!(res.effective.get_bool("editor.wordWrap"), Some(true));
    assert!(res.problems.iter().any(|p| {
        p.path == "ws.jsonc" && p.line == 2 && p.severity == ConfigProblemSeverity::Error
    }));
}

#[test]
fn schema_queries_and_secret_invariants_hold() {
    assert!(BUILTIN_SETTING_SPECS.len() >= 20);
    assert!(setting_spec("ai.apiKey").is_some_and(|s| s.kind == SettingKind::Secret));
    assert!(!specs_for_category(SettingsCategory16::Editor).is_empty());
    assert!(
        search_setting_specs("theme")
            .iter()
            .any(|s| s.key == "workbench.colorTheme")
    );
}

#[test]
fn layered_config_accepts_plugin_arrays_and_object_and_rejects_bad_types() {
    let valid = r#"{
        "plugins.enabled": ["ext-demo"],
        "plugins.disabled": [],
        "pluginSettings": { "ext-demo": { "auto_format": true } }
    }"#;
    let res = load_layered_config(&[(ConfigTier5::Global, "user/settings.jsonc", valid)]);
    assert!(res.problems.is_empty(), "unexpected problems: {:?}", res.problems);
    assert!(res.effective.get("plugins.enabled").is_some());
    assert!(res.effective.get("pluginSettings").is_some());

    let bad = r#"{
        "plugins.enabled": 123,
        "plugins.disabled": ["ok", 9],
        "pluginSettings": "bad"
    }"#;
    let bad_res = load_layered_config(&[(ConfigTier5::Global, "user/settings.jsonc", bad)]);
    assert_eq!(bad_res.problems.len(), 3, "got {:?}", bad_res.problems);
}

#[test]
fn atomic_write_refuses_corrupt_external_modified_and_secrets() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-base3b-cfg-{nanos}"));
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("settings.jsonc");

    // Refuse secrets unconditionally.
    assert_eq!(
        write_setting_atomic_checked(&path, None, "ai.apiKey", "\"bad\""),
        Err(ConfigWriteError::SecretKeyRejected)
    );

    // First write creates a valid file preserving formatted JSONC.
    let h1 = write_setting_atomic_checked(&path, None, "editor.fontSize", "18")
        .unwrap_or_else(|e| panic!("first write failed: {e:?}"));
    let disk1 = fs::read(&path).unwrap_or_else(|e| panic!("read failed: {e}"));
    assert_eq!(fnv1a_64_bytes(&disk1), h1);

    // External modification triggers conflict refusal.
    let stale_hash = h1.wrapping_add(1);
    assert_eq!(
        write_setting_atomic_checked(&path, Some(stale_hash), "editor.fontSize", "20"),
        Err(ConfigWriteError::ExternalModified)
    );

    // Corrupt file on disk refuses overwrite.
    let _ = fs::write(&path, "{ broken");
    assert_eq!(
        write_setting_atomic_checked(&path, None, "editor.fontSize", "20"),
        Err(ConfigWriteError::CorruptJsonc)
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap_or_default(),
        "{ broken"
    );
    let _ = fs::remove_dir_all(&dir);
}
