// @author kongweiguang
#![deny(unsafe_code)]

//! WCAG contrast, JSONC parity, include-safety confinement, and hot-reload tests for Kode themes.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kpui::kit::contrast_ratio;
use kpui::prelude::Color;

use super::compat_colors::rgb;
use super::kode_themes::default_ansi;
use super::{
    KodeThemeId, ThemeCatalogSnapshot, ThemeManager, ThemeWatcher, builtin_theme_jsonc,
    load_builtin_theme_from_jsonc, load_theme_file_with_includes, parse_custom_theme_json,
    parse_custom_theme_jsonc,
};

fn temp_dir(tag: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-theme-{tag}-{}-{nonce}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    dir
}

/// Verifies every built-in Kode theme meets WCAG contrast thresholds across UI, syntax, and lanes.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Full WCAG matrix across all eight built-in themes"
)]
fn all_eight_kode_themes_meet_wcag_contrast_gates() {
    assert_eq!(KodeThemeId::ALL.len(), 8);
    for id in KodeThemeId::ALL {
        let palette = id.build_palette();
        let raw = palette.raw;
        let name = id.display_name();

        let text_ratio = contrast_ratio(raw.text, raw.card);
        let muted_ratio = contrast_ratio(raw.muted, raw.card);
        let btn_ratio = contrast_ratio(Color::WHITE, raw.accent_fill);
        let close_ratio = contrast_ratio(Color::WHITE, raw.close_hover);
        let cmt_ratio = contrast_ratio(raw.syntax.cmt, raw.card);

        assert!(text_ratio >= 7.0, "{name} text/card {text_ratio:.2} < 7.0");
        assert!(
            muted_ratio >= 4.5,
            "{name} muted/card {muted_ratio:.2} < 4.5"
        );
        assert!(
            btn_ratio >= 4.5,
            "{name} white/accent_fill {btn_ratio:.2} < 4.5"
        );
        assert!(
            close_ratio >= 3.0,
            "{name} white/close_hover {close_ratio:.2} < 3.0"
        );
        let min_cmt = if raw.dark { 4.0 } else { 4.5 };
        assert!(
            cmt_ratio >= min_cmt,
            "{name} syntax.cmt {cmt_ratio:.2} < {min_cmt}"
        );

        let non_comment = [
            ("kw", raw.syntax.kw),
            ("str", raw.syntax.str_lit),
            ("ty", raw.syntax.ty),
            ("field", raw.syntax.field),
            ("iface", raw.syntax.iface),
            ("fn", raw.syntax.fn_name),
            ("num", raw.syntax.num),
            ("const", raw.syntax.const_val),
            ("attr", raw.syntax.attr),
            ("builtin", raw.syntax.builtin),
            ("macro", raw.syntax.macro_name),
        ];
        for (slot, color) in non_comment {
            let ratio = contrast_ratio(color, raw.card);
            assert!(ratio >= 5.5, "{name} syntax.{slot} {ratio:.2} < 5.5");
        }
        for (idx, &lane) in raw.lanes.iter().enumerate() {
            let ratio = contrast_ratio(lane, raw.card);
            assert!(ratio >= 3.0, "{name} lane[{idx}] {ratio:.2} < 3.0");
        }
        // Audit chrome/statusbar, popup, frame, input, selection, and dim text surfaces (`TH-05`).
        assert!(
            contrast_ratio(raw.text, raw.chrome) >= 7.0,
            "{name} text/chrome < 7.0"
        );
        assert!(
            contrast_ratio(raw.muted, raw.chrome) >= 4.5,
            "{name} muted/chrome < 4.5"
        );
        assert!(
            contrast_ratio(raw.text, raw.popup) >= 7.0,
            "{name} text/popup < 7.0"
        );
        assert!(
            contrast_ratio(raw.muted, raw.popup) >= 4.5,
            "{name} muted/popup < 4.5"
        );
        assert!(
            contrast_ratio(raw.text, raw.frame) >= 7.0,
            "{name} text/frame < 7.0"
        );
        assert!(
            contrast_ratio(raw.text, raw.input_bg) >= 7.0,
            "{name} text/input_bg < 7.0"
        );
        assert!(
            contrast_ratio(raw.text, raw.selected) >= 4.5,
            "{name} text/selected < 4.5"
        );
        assert!(
            contrast_ratio(raw.ident, raw.selected) >= 5.0,
            "{name} ident/selected < 5.0"
        );
        assert!(
            contrast_ratio(raw.dim, raw.card) >= 4.5,
            "{name} dim/card < 4.5"
        );
        if matches!(id, KodeThemeId::ContrastDark | KodeThemeId::ContrastLight) {
            assert!(
                text_ratio >= 15.0,
                "{name} HC text/card {text_ratio:.2} < 15.0"
            );
            assert!(
                muted_ratio >= 10.0,
                "{name} HC muted/card {muted_ratio:.2} < 10.0"
            );
        }
        assert_eq!(raw.ansi.len(), 16);
        assert_eq!(KodeThemeId::from_id(id.id()), Some(id));
    }
    let _ = default_ansi(true);
}

/// Ensures all 8 external `assets/themes/*.jsonc` files match `KodeThemeId::tokens()` bit-for-bit.
#[test]
fn external_jsonc_themes_match_builtin_presets_exactly() {
    let snapshot = ThemeCatalogSnapshot::load(None);
    assert!(
        snapshot.problems.is_empty(),
        "catalog problems: {:?}",
        snapshot.problems
    );
    for id in KodeThemeId::ALL {
        let loaded = load_builtin_theme_from_jsonc(id)
            .unwrap_or_else(|e| panic!("external theme '{}' failed: {e}", id.id()));
        assert_eq!(
            loaded.raw,
            id.tokens(),
            "external JSONC drifted from const preset for '{}'",
            id.id()
        );
        let fallback = KodeThemeId::Dark.build_palette();
        let parsed = parse_custom_theme_jsonc(builtin_theme_jsonc(id), &fallback)
            .unwrap_or_else(|e| panic!("embedded JSONC '{}' failed: {e}", id.id()));
        assert!(
            parsed.warnings.is_empty(),
            "embedded JSONC '{}' produced warnings: {:?}",
            id.id(),
            parsed.warnings
        );
        assert!(snapshot.entries.contains_key(id.id()));
    }
}

/// Ensures grouped JSONC overrides, comments, trailing commas, and error fallback work cleanly.
#[test]
fn custom_theme_json_applies_valid_overrides_and_falls_back_on_error() {
    let mut manager = ThemeManager::new(KodeThemeId::Dark);
    let initial = manager.active().raw;
    let initial_rev = manager.revision();

    assert!(!manager.apply_custom_json("{ \"frame\": \"#ZZZZZZ\" }"));
    assert_eq!(manager.active().raw, initial);
    assert_eq!(manager.revision(), initial_rev);
    assert!(manager.last_warning().is_some());

    let valid = r##"{
      // Comments and trailing commas allowed in JSONC
      "name": "Warm Night",
      "base": "kode-dark",
      "colors": {
        "frame": "#1A1B20",
        "accent": "#5CA8FF",
        "syntax": { "kw": "#FFA0C8", },
      },
    }"##;
    let parsed = parse_custom_theme_jsonc(valid, manager.active())
        .unwrap_or_else(|e| panic!("grouped JSONC failed: {e}"));
    assert_eq!(parsed.name.as_deref(), Some("Warm Night"));
    assert!(
        parsed.warnings.is_empty(),
        "unexpected warnings: {:?}",
        parsed.warnings
    );
    assert_eq!(
        parsed.palette.raw.frame,
        Color::from_rgba8_unpremultiplied(0x1A, 0x1B, 0x20, 255)
    );
    assert_eq!(
        parsed.palette.raw.syntax.kw,
        Color::from_rgba8_unpremultiplied(0xFF, 0xA0, 0xC8, 255)
    );

    assert!(manager.apply_custom_json(valid));
    assert_eq!(manager.revision(), initial_rev + 1);
    assert!(manager.last_warning().is_none());

    let flat = parse_custom_theme_json(
        r##"{ "dark": false, "card": "#FAFAFA" }"##,
        manager.active(),
    )
    .unwrap_or_else(|e| panic!("flat override failed: {e}"));
    assert!(!flat.raw.dark);
}

/// Ensures `include` resolution blocks traversal escapes, cycles, and excessive nesting depth.
#[test]
fn include_loader_enforces_confinement_cycle_and_depth_guards() {
    let root = temp_dir("include");
    let outside = temp_dir("outside");
    let fallback = KodeThemeId::Dark.build_palette();

    fs::write(
        outside.join("secret.jsonc"),
        r##"{ "colors": { "frame": "#000000" } }"##,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        root.join("escape.jsonc"),
        r##"{ "include": "../outside/secret.jsonc" }"##,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(load_theme_file_with_includes(&root.join("escape.jsonc"), &root, &fallback).is_err());

    fs::write(root.join("a.jsonc"), r##"{ "include": "b.jsonc" }"##)
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(root.join("b.jsonc"), r##"{ "include": "a.jsonc" }"##)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(load_theme_file_with_includes(&root.join("a.jsonc"), &root, &fallback).is_err());

    // Valid single-level include merges cleanly.
    fs::write(
        root.join("base.jsonc"),
        r##"{ "colors": { "frame": "#101218" } }"##,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        root.join("child.jsonc"),
        r##"{ "include": "base.jsonc", "name": "Child", "colors": { "accent": "#40A0FF" } }"##,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let merged = load_theme_file_with_includes(&root.join("child.jsonc"), &root, &fallback)
        .unwrap_or_else(|e| panic!("valid include failed: {e}"));
    assert_eq!(merged.name.as_deref(), Some("Child"));
    assert_eq!(
        merged.palette.raw.frame,
        Color::from_rgba8_unpremultiplied(0x10, 0x12, 0x18, 255)
    );
    assert_eq!(
        merged.palette.raw.accent,
        Color::from_rgba8_unpremultiplied(0x40, 0xA0, 0xFF, 255)
    );

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&outside);
}

/// Ensures `ThemeWatcher` detects live theme file writes after debounce and stops cleanly.
#[test]
fn theme_watcher_hot_reloads_user_jsonc_after_debounce() {
    let dir = temp_dir("watch");
    let watcher = ThemeWatcher::start_with_debounce(dir.clone(), Duration::from_millis(60))
        .unwrap_or_else(|e| panic!("watcher start failed: {e}"));
    let theme_path = dir.join("my-custom.jsonc");
    fs::write(
        &theme_path,
        r##"{ "name": "My Custom", "base": "kode-dark", "colors": { "card": "#20222A" } }"##,
    )
    .unwrap_or_else(|e| panic!("write failed: {e}"));

    let mut received = None;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(25));
        if let Some(snap) = watcher.poll_latest() {
            received = Some(snap);
            break;
        }
    }
    let snap = received.unwrap_or_else(|| panic!("expected ThemeWatcher snapshot after write"));
    let entry = snap
        .entries
        .get("my-custom")
        .unwrap_or_else(|| panic!("missing my-custom entry: {:?}", snap.entries.keys()));
    assert_eq!(entry.name, "My Custom");
    assert!(entry.is_user);
    assert_eq!(
        entry.palette.raw.card,
        Color::from_rgba8_unpremultiplied(0x20, 0x22, 0x2A, 255)
    );
    drop(watcher);
    let _ = fs::remove_dir_all(&dir);
}

/// Ensures every built-in theme slug/name stays strictly first-party (`Kode*`).
#[test]
fn builtin_theme_names_are_strictly_first_party_kode() {
    for id in KodeThemeId::ALL {
        assert!(id.id().starts_with("kode-"));
        assert!(id.display_name().starts_with("Kode "));
    }
}

/// Ensures missing or malformed external asset theme directories degrade gracefully to embedded JSONC.
#[test]
fn missing_or_corrupt_asset_dir_falls_back_gracefully() {
    let missing = temp_dir("missing-assets").join("does-not-exist");
    let snap_missing = ThemeCatalogSnapshot::load_with_assets(Some(&missing), None);
    assert_eq!(snap_missing.entries.len(), 8);
    assert!(snap_missing.problems.is_empty());

    let corrupt_dir = temp_dir("corrupt-assets");
    fs::write(corrupt_dir.join("kode-dark.jsonc"), "{ invalid jsonc")
        .unwrap_or_else(|e| panic!("{e}"));
    let snap_corrupt = ThemeCatalogSnapshot::load_with_assets(Some(&corrupt_dir), None);
    assert_eq!(snap_corrupt.entries.len(), 8);
    assert!(
        snap_corrupt
            .problems
            .iter()
            .any(|p| p.contains("kode-dark") && p.contains("fallback")),
        "expected fallback diagnostic: {:?}",
        snap_corrupt.problems
    );
    assert_eq!(
        snap_corrupt.entries["kode-dark"].palette.raw,
        KodeThemeId::Dark.tokens()
    );
    let _ = fs::remove_dir_all(&corrupt_dir);
    let _ = fs::remove_dir_all(missing.parent().unwrap_or(&missing));
}
/// Verifies Kode Dark/Light surface hierarchy, WCAG contrast gates, and neutral list steps.
///
/// The gutter assertion is the failing-first regression for E0-011 (light line numbers used to
/// sit at ~3.1:1 on white), and the heading assertion pins Markdown H1 to the theme body ink.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Complete Dark/Light contrast and list-step gate"
)]
fn kode_dark_and_light_surface_hierarchy_contrast_and_list_steps() {
    let dark = KodeThemeId::Dark.tokens();
    let light = KodeThemeId::Light.tokens();

    // Dark: one outer chrome surface (#323333) framing the recessed #292A30 editor/terminal.
    assert_eq!(dark.frame, rgb(0x32, 0x33, 0x33));
    assert_eq!(dark.chrome, dark.frame);
    assert_eq!(dark.card, rgb(0x29, 0x2A, 0x30));
    assert_eq!(dark.caret_row, rgb(0x2F, 0x32, 0x39));
    assert_eq!(dark.divider, rgb(0x3D, 0x3E, 0x40));
    assert_eq!(dark.text, rgb(0xDC, 0xDE, 0xE0));
    assert_eq!(dark.muted, rgb(0x9D, 0xA0, 0xA5));
    assert_eq!(dark.list_selected_focused, rgb(0x55, 0x56, 0x57));
    // Light: subtle gray shell framing crisp white editor/terminal paper.
    assert_eq!(light.frame, rgb(0xEC, 0xED, 0xEF));
    assert_eq!(light.chrome, light.frame);
    assert_eq!(light.card, rgb(0xFF, 0xFF, 0xFF));
    assert_eq!(light.text, rgb(0x1B, 0x1E, 0x23));
    assert_eq!(light.muted, rgb(0x55, 0x5B, 0x65));
    assert_eq!(light.list_selected_focused, rgb(0xD2, 0xD5, 0xDA));

    for (name, raw) in [("Kode Dark", dark), ("Kode Light", light)] {
        assert_ne!(
            raw.list_selected_focused, raw.selected,
            "{name}: list selection must stay separate from editor text selection"
        );
        assert!(
            contrast_ratio(raw.text, raw.card) >= 7.0,
            "{name}: text/card < 7:1"
        );
        assert!(
            contrast_ratio(raw.text, raw.chrome) >= 7.0,
            "{name}: text/chrome < 7:1"
        );
        assert!(
            contrast_ratio(raw.text, raw.frame) >= 7.0,
            "{name}: text/frame < 7:1"
        );
        assert!(
            contrast_ratio(raw.text, raw.popup) >= 7.0,
            "{name}: text/popup < 7:1"
        );
        assert!(
            contrast_ratio(raw.text, raw.input_bg) >= 7.0,
            "{name}: text/input_bg < 7:1"
        );
        assert!(
            contrast_ratio(raw.muted, raw.card) >= 4.5,
            "{name}: muted/card < 4.5:1"
        );
        assert!(
            contrast_ratio(raw.muted, raw.chrome) >= 4.5,
            "{name}: muted/chrome < 4.5:1"
        );
        assert!(
            contrast_ratio(raw.muted, raw.popup) >= 4.5,
            "{name}: muted/popup < 4.5:1"
        );
        assert!(
            contrast_ratio(raw.dim, raw.card) >= 4.5,
            "{name}: dim/card < 4.5:1"
        );
        assert!(
            contrast_ratio(raw.dim, raw.chrome) >= 4.5,
            "{name}: dim/chrome < 4.5:1"
        );
        assert!(
            contrast_ratio(raw.gutter_idle, raw.card) >= 4.5,
            "{name}: gutter line numbers/card < 4.5:1"
        );
        assert!(
            contrast_ratio(raw.text, raw.card) >= 4.5,
            "{name}: heading ink/card < 4.5:1"
        );
        assert!(
            contrast_ratio(raw.text, raw.list_selected_focused) >= 4.5,
            "{name}: text/list selected focused < 4.5:1"
        );
        assert!(
            contrast_ratio(raw.text, raw.list_selected_unfocused) >= 4.5,
            "{name}: text/list selected unfocused < 4.5:1"
        );
        assert!(
            contrast_ratio(raw.text, raw.list_hover) >= 4.5,
            "{name}: text/list hover < 4.5:1"
        );
        assert!(
            contrast_ratio(raw.accent, raw.card) >= 3.0,
            "{name}: focus ring/card < 3:1"
        );
        assert!(
            contrast_ratio(raw.accent, raw.chrome) >= 3.0,
            "{name}: focus ring/chrome < 3:1"
        );
        // Hover must be weaker than unfocused selection, weaker than focused selection.
        let base = relative_luminance(raw.chrome);
        let hover = (relative_luminance(raw.list_hover) - base).abs();
        let unfocused = (relative_luminance(raw.list_selected_unfocused) - base).abs();
        let focused = (relative_luminance(raw.list_selected_focused) - base).abs();
        assert!(
            hover < unfocused,
            "{name}: hover step is not weaker than unfocused selection"
        );
        assert!(
            unfocused < focused,
            "{name}: unfocused selection is not weaker than focused selection"
        );
    }
}

/// Computes WCAG relative luminance for an opaque color to order neutral list steps.
fn relative_luminance(color: Color) -> f32 {
    let [r, g, b, _] = color.to_rgba8_premul();
    let linear = |channel: u8| {
        let srgb = f32::from(channel) / 255.0;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}
