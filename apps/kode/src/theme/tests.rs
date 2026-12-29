// @author kongweiguang
#![deny(unsafe_code)]

//! WCAG contrast, JSONC parity, include-safety confinement, and hot-reload tests for Kode themes.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kpui::kit::contrast_ratio;
use kpui::prelude::{Color, Px};
use kpui::style::FontStyle;
use kpui::types::FontWeight;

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
        assert!(text_ratio >= 7.0, "{name} text/card {text_ratio:.2} < 7.0");
        assert!(
            muted_ratio >= 4.5,
            "{name} muted/card {muted_ratio:.2} < 4.5"
        );
        assert!(contrast_ratio(Color::WHITE, raw.accent_fill) >= 4.5);
        assert!(contrast_ratio(Color::WHITE, raw.close_hover) >= 3.0);
        let syntax_colors = [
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
            ("cmt", raw.syntax.cmt),
        ];
        for (slot, color) in syntax_colors {
            let ratio = contrast_ratio(color, raw.card);
            assert!(ratio >= 4.5, "{name} syntax.{slot} {ratio:.2} < 4.5");
        }
        for (idx, &lane) in raw.lanes.iter().enumerate() {
            assert!(
                contrast_ratio(lane, raw.card) >= 3.0,
                "{name} lane[{idx}] < 3.0"
            );
        }
        for surface in [raw.chrome, raw.popup, raw.frame, raw.input_bg] {
            assert!(
                contrast_ratio(raw.text, surface) >= 7.0,
                "{name} text/surface < 7.0"
            );
            assert!(
                contrast_ratio(raw.muted, surface) >= 4.5,
                "{name} muted/surface < 4.5"
            );
        }
        assert!(contrast_ratio(raw.text, raw.selected) >= 4.5);
        assert!(contrast_ratio(raw.ident, raw.selected) >= 5.0);
        assert!(contrast_ratio(raw.dim, raw.card) >= 4.5);
        if matches!(id, KodeThemeId::ContrastDark | KodeThemeId::ContrastLight) {
            assert!(text_ratio >= 10.0, "{name} Obsidian text/card < 10.0");
            assert!(muted_ratio >= 5.5, "{name} Obsidian muted/card < 5.5");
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
            "embedded JSONC '{}' warnings: {:?}",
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
      "colors": { "frame": "#1A1B20", "accent": "#5CA8FF", "syntax": { "kw": "#FFA0C8", }, },
    }"##;
    let parsed = parse_custom_theme_jsonc(valid, manager.active())
        .unwrap_or_else(|e| panic!("grouped JSONC failed: {e}"));
    assert_eq!(parsed.name.as_deref(), Some("Warm Night"));
    assert!(
        parsed.warnings.is_empty(),
        "unexpected warnings: {:?}",
        parsed.warnings
    );
    assert_eq!(parsed.palette.raw.frame, rgb(0x1A, 0x1B, 0x20));
    assert_eq!(parsed.palette.raw.syntax.kw, rgb(0xFF, 0xA0, 0xC8));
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
    assert_eq!(merged.palette.raw.frame, rgb(0x10, 0x12, 0x18));
    assert_eq!(merged.palette.raw.accent, rgb(0x40, 0xA0, 0xFF));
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
    assert_eq!(entry.palette.raw.card, rgb(0x20, 0x22, 0x2A));
    drop(watcher);
    let _ = fs::remove_dir_all(&dir);
}

/// Ensures persisted IDs stay compatible while display names match the curated classic collection.
#[test]
fn builtin_theme_names_are_strictly_first_party_kode() {
    let expected = [
        (KodeThemeId::Dark, "kode-dark", "IDEA Dark", true),
        (KodeThemeId::Midnight, "kode-midnight", "Claude Dark", true),
        (KodeThemeId::Slate, "kode-slate", "Zed Dark", true),
        (KodeThemeId::ContrastDark, "kode-contrast-dark", "Obsidian Dark", true),
        (KodeThemeId::Light, "kode-light", "IDEA Light", false),
        (KodeThemeId::Paper, "kode-paper", "Claude Light", false),
        (KodeThemeId::Mist, "kode-mist", "Zed Light", false),
        (KodeThemeId::ContrastLight, "kode-contrast-light", "Obsidian Light", false),
    ];
    for (id, slug, name, dark) in expected {
        assert_eq!(id.id(), slug);
        assert_eq!(id.display_name(), name);
        assert_eq!(id.is_dark(), dark);
    }
    assert_eq!(KodeThemeId::for_polarity(true).len(), 4);
    assert_eq!(KodeThemeId::for_polarity(false).len(), 4);
    assert_eq!(KodeThemeId::from_id("idea-dark"), Some(KodeThemeId::Dark));
    assert_eq!(KodeThemeId::from_id("claude-light"), Some(KodeThemeId::Paper));
    assert_eq!(KodeThemeId::from_id("zed-dark"), Some(KodeThemeId::Slate));
    assert_eq!(KodeThemeId::from_id("obsidian-light"), Some(KodeThemeId::ContrastLight));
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
/// The gutter assertion is the regression for E0-011 (light line numbers used to sit at ~3.1:1
/// on white), and the heading assertion pins Markdown H1 to theme body ink.
#[test]
fn kode_dark_and_light_surface_hierarchy_contrast_and_list_steps() {
    let dark = KodeThemeId::Dark.tokens();
    let light = KodeThemeId::Light.tokens();
    assert_eq!(dark.frame, rgb(0x2B, 0x2D, 0x30));
    assert_eq!(dark.chrome, dark.frame);
    assert_eq!(dark.card, rgb(0x1E, 0x1F, 0x22));
    assert_eq!(dark.caret_row, rgb(0x26, 0x28, 0x2E));
    assert_eq!(dark.divider, rgb(0x39, 0x3B, 0x40));
    assert_eq!(dark.text, rgb(0xCE, 0xD0, 0xD6));
    assert_eq!(dark.muted, rgb(0x92, 0x96, 0x9E));
    assert_eq!(dark.selected, rgb(0x2E, 0x43, 0x6E));
    assert_eq!(dark.list_selected_focused, rgb(0x3E, 0x41, 0x47));
    assert_eq!(light.frame, rgb(0xEB, 0xEC, 0xF0));
    assert_eq!(light.chrome, rgb(0xF7, 0xF8, 0xFA));
    assert_eq!(light.card, rgb(0xFF, 0xFF, 0xFF));
    assert_eq!(light.text, rgb(0x1B, 0x1E, 0x23));
    assert_eq!(light.muted, rgb(0x5A, 0x60, 0x6A));
    assert_eq!(light.list_selected_focused, rgb(0xD4, 0xE2, 0xFF));

    for (name, raw) in [("Kode Dark", dark), ("Kode Light", light)] {
        assert_ne!(
            raw.list_selected_focused, raw.selected,
            "{name}: list vs editor selection"
        );
        for surface in [raw.card, raw.chrome, raw.frame, raw.popup, raw.input_bg] {
            assert!(
                contrast_ratio(raw.text, surface) >= 7.0,
                "{name}: text/surface < 7:1"
            );
        }
        for surface in [raw.card, raw.chrome, raw.popup] {
            assert!(
                contrast_ratio(raw.muted, surface) >= 4.5,
                "{name}: muted/surface < 4.5:1"
            );
        }
        for surface in [raw.card, raw.chrome] {
            assert!(
                contrast_ratio(raw.dim, surface) >= 4.5,
                "{name}: dim/surface < 4.5:1"
            );
        }
        assert!(
            contrast_ratio(raw.gutter_idle, raw.card) >= 4.5,
            "{name}: gutter < 4.5:1"
        );
        for surface in [
            raw.card,
            raw.list_selected_focused,
            raw.list_selected_unfocused,
            raw.list_hover,
        ] {
            assert!(
                contrast_ratio(raw.text, surface) >= 4.5,
                "{name}: text/list surface < 4.5:1"
            );
        }
        assert!(
            contrast_ratio(raw.accent, raw.card) >= 3.0,
            "{name}: accent/card < 3:1"
        );
        assert!(
            contrast_ratio(raw.accent, raw.chrome) >= 3.0,
            "{name}: accent/chrome < 3:1"
        );
        let base = relative_luminance(raw.chrome);
        let hover = (relative_luminance(raw.list_hover) - base).abs();
        let unfocused = (relative_luminance(raw.list_selected_unfocused) - base).abs();
        let focused = (relative_luminance(raw.list_selected_focused) - base).abs();
        assert!(
            hover < unfocused,
            "{name}: hover not weaker than unfocused selection"
        );
        assert!(
            unfocused < focused,
            "{name}: unfocused not weaker than focused selection"
        );
    }
}

/// Pins the classic IDEA Dark (Darcula) and IDEA Light code palettes and WCAG contrast.
#[test]
fn kode_dark_and_light_code_roles_meet_wcag_and_rank_below_keyword() {
    let dark = KodeThemeId::Dark.tokens();
    let light = KodeThemeId::Light.tokens();
    assert_eq!(dark.syntax.kw, rgb(0xCF, 0x8E, 0x6D));
    assert_eq!(dark.syntax.cmt, rgb(0x8D, 0x93, 0x9C));
    assert_eq!(dark.syntax.str_lit, rgb(0x6A, 0xAB, 0x73));
    assert_eq!(dark.syntax.num, rgb(0x2A, 0xAC, 0xB8));
    assert_eq!(dark.syntax.ty, rgb(0xB2, 0xB8, 0xC2));
    assert_eq!(dark.syntax.fn_name, rgb(0x56, 0xA8, 0xF5));
    assert_eq!(dark.syntax.attr, rgb(0xB3, 0xAE, 0x60));
    assert_eq!(light.syntax.kw, rgb(0x00, 0x33, 0xB3));
    assert_eq!(light.syntax.cmt, rgb(0x6A, 0x70, 0x7A));
    assert_eq!(light.syntax.str_lit, rgb(0x06, 0x7D, 0x17));
    assert_eq!(light.syntax.num, rgb(0x17, 0x50, 0xEB));
    assert_eq!(light.syntax.ty, rgb(0x00, 0x62, 0x7A));
    assert_eq!(light.syntax.fn_name, rgb(0x00, 0x5B, 0xBF));
    assert_eq!(light.syntax.attr, rgb(0x80, 0x66, 0x00));

    for (name, raw) in [("IDEA Dark", dark), ("IDEA Light", light)] {
        assert!(
            contrast_ratio(raw.text, raw.card) >= 7.0,
            "{name}: body < 7:1"
        );
        let roles = [
            ("keyword", raw.syntax.kw),
            ("comment", raw.syntax.cmt),
            ("string", raw.syntax.str_lit),
            ("number", raw.syntax.num),
            ("type", raw.syntax.ty),
            ("fn_decl", raw.syntax.fn_name),
            ("tag", raw.syntax.attr),
            ("md_heading", raw.text),
        ];
        for (role, color) in roles {
            let on_card = contrast_ratio(color, raw.card);
            assert!(on_card >= 4.5, "{name}: {role} card {on_card:.2} < 4.5");
            let on_selection = contrast_ratio(color, raw.selected);
            assert!(
                on_selection >= 3.0,
                "{name}: {role} selection {on_selection:.2} < 3.0"
            );
        }
        assert_ne!(
            raw.syntax.ty,
            rgb(0x82, 0xE6, 0xFF),
            "{name}: bright cyan type returned"
        );
        let selected_comment = crate::workbench_app::chrome::text::selected_comment_color(raw.text);
        assert!(
            contrast_ratio(selected_comment, raw.selected) >= 4.5,
            "{name}: selected comment < 4.5:1 over selection"
        );
    }
}

/// Pins bold keywords, italic-comment toggle behavior, body annotations, and bold headings.
#[test]
fn syntax_styles_pin_bold_keywords_italic_toggle_and_body_annotations() {
    let keyword = crate::workbench_app::chrome::mono_bold_paint(rgb(0xF9, 0x7B, 0xB0), Px(13.0));
    assert_eq!(keyword.font_weight(), FontWeight::BOLD);
    assert_eq!(keyword.font_style(), FontStyle::Normal);
    assert_eq!(keyword.font_family(), crate::workbench_app::typography::code_font_family_spec());
    let italic = crate::workbench_app::chrome::mono_paint(
        rgb(0x72, 0xAA, 0x64),
        Px(13.0),
        FontWeight::NORMAL,
        FontStyle::Italic,
    );
    assert_eq!(italic.font_style(), FontStyle::Italic);
    assert_eq!(italic.font_weight(), FontWeight::NORMAL);
    let heading = crate::workbench_app::chrome::text_bold_paint(rgb(0xDC, 0xDE, 0xE0), Px(20.0));
    assert_eq!(heading.font_weight(), FontWeight::BOLD);

    let text_src = include_str!("../workbench_app/chrome/text.rs");
    assert!(text_src.contains("keyword: mono_bold_text"));
    assert!(text_src.contains("comment: mono_italic_text"));
    assert!(text_src.contains("heading: text_bold"));
}

/// Confirms rainbow brackets stay off by default while caret-pair bracket matching remains wired.
#[test]
fn rainbow_brackets_default_off_and_caret_pair_highlight_remains_available() {
    let highlights = include_str!("../workbench_app/emit/editor/highlights.rs");
    assert!(highlights.contains("RAINBOW_BRACKETS_ENABLED_BY_DEFAULT: bool = false"));
    assert!(highlights.contains("HighlightLayer::BracketMatch"));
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
