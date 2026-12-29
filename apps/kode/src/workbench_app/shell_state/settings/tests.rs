// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for comment-preserving JSONC updates and cross-window lock serialization.

use std::sync::{Arc, Barrier};
use std::thread;

use super::*;

#[test]
fn legacy_minimap_setting_in_jsonc_parses_without_error() {
    let parsed = JsoncParser.parse("{\n  \"editor.minimap\": true,\n  \"editor.tabSize\": 2\n}\n");
    let Ok(root) = parsed else {
        panic!("expected legacy editor.minimap JSONC to parse");
    };
    let mut settings = SettingsState::default();
    hydrate_from_json(&mut settings, &root);
    assert_eq!(settings.tab_size, 2);
}

#[test]
fn ui_scale_parses_both_integer_percent_and_float_factor() {
    for (json, expected) in [
        ("{\"workbench.uiScale\": 125}", 125),
        ("{\"workbench.uiScale\": 1.25}", 125),
        ("{\"workbench.uiScale\": 0.75}", 75),
        ("{\"workbench.uiScale\": 2.0}", 200),
        ("{\"workbench.uiScale\": 0.5}", 75),
        ("{\"workbench.uiScale\": 3.0}", 200),
        ("{\"workbench.uiScale\": 250}", 200),
    ] {
        let root = JsoncParser
            .parse(json)
            .unwrap_or_else(|e| panic!("parse failed for {json}: {e}"));
        let mut settings = SettingsState::default();
        hydrate_from_json(&mut settings, &root);
        assert_eq!(settings.v5.ui_scale_pct, expected, "input={json}");
    }
}

#[test]
fn jsonc_update_preserves_comments_and_persists_workspace_tools() {
    let mut settings = SettingsState::default();

    // Edits preserve comments while allowing workspace tool settings immediately.
    settings
        .apply_jsonc_update("editor.fontSize", "16")
        .unwrap_or_else(|e| panic!("fontSize update failed: {e}"));
    assert!(settings.jsonc_source.contains("// Kode user preferences"));
    assert!(settings.jsonc_source.contains("\"editor.fontSize\": 16"));

    settings
        .apply_jsonc_update("terminal.shell", "\"pwsh\"")
        .unwrap_or_else(|e| panic!("shell update failed: {e}"));
    assert!(
        settings
            .jsonc_source
            .contains("\"terminal.shell\": \"pwsh\"")
    );
    let path = std::env::temp_dir().join(format!(
        "kode-settings-persist-{}.jsonc",
        std::process::id()
    ));
    settings
        .persist_to_file(&path)
        .unwrap_or_else(|e| panic!("settings persist failed: {e}"));
    let saved = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(saved.contains("// Kode user preferences"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn category_search_filters_live() {
    use crate::workbench_app::emit::overlays::settings::schema::SettingsPageId as Page;
    assert!(Page::AppearanceGeneral.matches(""));
    assert!(Page::AppearanceGeneral.matches("theme"));
    assert!(!Page::AppearanceGeneral.matches("lsp"));
    assert!(Page::LanguagesLsp.matches("lsp"));
    assert!(Page::Plugins.matches("插件"));
    assert!(Page::ToolsPluginsAbout.matches("版本"));
}

#[test]
fn concurrent_window_updates_serialize_and_preserve_both_keys() {
    let dir = std::env::temp_dir().join(format!(
        "kode-settings-concurrent-{}-{}",
        std::process::id(),
        NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let path = dir.join("settings.jsonc");
    std::fs::write(&path, DEFAULT_JSONC).unwrap_or_else(|e| panic!("seed write failed: {e}"));

    let mut win_a = SettingsState::load_from_file(&path)
        .unwrap_or_else(|e| panic!("load window A failed: {e}"));
    let mut win_b = SettingsState::load_from_file(&path)
        .unwrap_or_else(|e| panic!("load window B failed: {e}"));
    let barrier = Arc::new(Barrier::new(2));
    let barrier_a = Arc::clone(&barrier);
    let barrier_b = Arc::clone(&barrier);

    let handle_a = thread::Builder::new()
        .name("settings-win-a".to_string())
        .spawn(move || {
            barrier_a.wait();
            win_a.apply_jsonc_update("workbench.theme", "\"light\"")
        })
        .unwrap_or_else(|e| panic!("spawn A failed: {e}"));
    let handle_b = thread::Builder::new()
        .name("settings-win-b".to_string())
        .spawn(move || {
            barrier_b.wait();
            win_b.apply_jsonc_update("editor.tabSize", "2")
        })
        .unwrap_or_else(|e| panic!("spawn B failed: {e}"));

    let res_a = handle_a
        .join()
        .unwrap_or_else(|_| panic!("thread A panicked"));
    let res_b = handle_b
        .join()
        .unwrap_or_else(|_| panic!("thread B panicked"));
    res_a.unwrap_or_else(|e| panic!("window A update failed: {e}"));
    res_b.unwrap_or_else(|e| panic!("window B update failed: {e}"));

    let persisted = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read failed: {e}"));
    assert!(persisted.contains("// Kode user preferences"));
    let parsed = JsoncParser
        .parse(&persisted)
        .unwrap_or_else(|e| panic!("parse persisted failed: {e}"));
    assert_eq!(
        parsed.get("workbench.theme").and_then(|v| v.as_str()),
        Some("light")
    );
    assert_eq!(
        parsed.get("editor.tabSize").and_then(|v| v.as_u64()),
        Some(2)
    );
    let lock_path = path.with_file_name("settings.jsonc.lock");
    let probe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock_path)
        .unwrap_or_else(|e| panic!("open lockfile failed: {e}"));
    assert!(
        probe.try_lock().is_ok(),
        "OS lock must be released once writers drop"
    );
    drop(probe);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn render_backend_setting_hydrates_and_defaults_to_auto() {
    let mut settings = SettingsState::default();
    assert_eq!(
        settings.v5.render_backend_preference(),
        kpui::host::RenderBackendPreference::Auto
    );
    for (raw, expected) in [
        ("gpu", kpui::host::RenderBackendPreference::Gpu),
        ("cpu", kpui::host::RenderBackendPreference::Cpu),
        ("auto", kpui::host::RenderBackendPreference::Auto),
    ] {
        let doc = format!("{{\"render.backend\": \"{raw}\"}}");
        let parsed = JsoncParser.parse(&doc).unwrap_or_else(|e| panic!("{e}"));
        hydrate_from_json(&mut settings, &parsed);
        assert_eq!(settings.v5.render_backend_preference(), expected);
    }
}

#[test]
fn stale_lockfile_on_disk_does_not_block_settings_save() {
    let dir = std::env::temp_dir().join(format!(
        "kode-settings-stale-{}-{}",
        std::process::id(),
        NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let path = dir.join("settings.jsonc");
    std::fs::write(&path, DEFAULT_JSONC).unwrap_or_else(|e| panic!("seed write failed: {e}"));
    let lock_path = path.with_file_name("settings.jsonc.lock");
    std::fs::write(&lock_path, "crashed-pid\n").unwrap_or_else(|e| panic!("lock write: {e}"));

    let mut settings =
        SettingsState::load_from_file(&path).unwrap_or_else(|e| panic!("load failed: {e}"));
    settings
        .apply_jsonc_update("editor.fontSize", "18")
        .unwrap_or_else(|e| panic!("stale lockfile must not block save: {e}"));
    let persisted = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(persisted.contains("\"editor.fontSize\": 18"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn contended_lockfile_returns_conflict_without_clobbering() {
    let dir = std::env::temp_dir().join(format!(
        "kode-settings-conflict-{}-{}",
        std::process::id(),
        NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let path = dir.join("settings.jsonc");
    std::fs::write(&path, DEFAULT_JSONC).unwrap_or_else(|e| panic!("seed write failed: {e}"));
    let lock_path = path.with_file_name("settings.jsonc.lock");
    let holder = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .unwrap_or_else(|e| panic!("open holder lockfile failed: {e}"));
    holder
        .try_lock()
        .unwrap_or_else(|e| panic!("acquire holder lock failed: {e}"));

    let mut settings =
        SettingsState::load_from_file(&path).unwrap_or_else(|e| panic!("load failed: {e}"));
    let err = settings
        .apply_jsonc_update("editor.fontSize", "18")
        .err()
        .unwrap_or_else(|| panic!("expected conflict error when OS lock is held"));
    assert!(err.contains("conflict"), "unexpected error: {err}");
    assert!(lock_path.exists(), "foreign lockfile must not be removed");
    let persisted = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(persisted, DEFAULT_JSONC);
    drop(holder);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hydrates_light_theme_from_both_theme_id_and_color_theme_keys() {
    for key in ["workbench.themeId", "workbench.colorTheme"] {
        let dir = std::env::temp_dir().join(format!(
            "kode-settings-theme-{}-{}-{}",
            key.replace('.', "-"),
            std::process::id(),
            NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let path = dir.join("settings.jsonc");
        std::fs::write(&path, format!("{{\n  \"{key}\": \"kode-light\"\n}}\n"))
            .unwrap_or_else(|e| panic!("write failed: {e}"));
        let loaded =
            SettingsState::load_from_file(&path).unwrap_or_else(|e| panic!("load failed: {e}"));
        assert_eq!(loaded.v5.selected_theme_id, "kode-light");
        assert_eq!(loaded.theme, UiTheme::Light);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
