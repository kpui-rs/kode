// @author kongweiguang
#![deny(unsafe_code)]

//! WCAG contrast, JSONC parity, orthogonal 6-family resolution, and hot-reload tests for Kode themes.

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
    KodeThemeFamily, KodeThemeId, ThemeCatalogSnapshot, ThemeManager, ThemeWatcher,
    builtin_theme_jsonc, load_builtin_theme_from_jsonc, load_theme_file_with_includes,
    parse_custom_theme_json, parse_custom_theme_jsonc,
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

/// Verifies all 12 built-in variants (6 families × 2 polarities) meet WCAG AA contrast gates.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Full WCAG matrix across all twelve built-in variants"
)]
fn all_twelve_kode_themes_meet_wcag_contrast_gates() {
    assert_eq!(KodeThemeFamily::ALL.len(), 6);
    assert_eq!(KodeThemeId::ALL.len(), 12);
    for id in KodeThemeId::ALL {
        let palette = id.build_palette();
        let raw = palette.raw;
        let name = id.variant_name();

        let text_ratio = contrast_ratio(raw.text, raw.card);
        let muted_ratio = contrast_ratio(raw.muted, raw.card);
        assert!(text_ratio >= 7.0, "{name} text/card {text_ratio:.2} < 7.0");
        assert!(muted_ratio >= 4.5, "{name} muted/card {muted_ratio:.2} < 4.5");
        assert!(contrast_ratio(Color::WHITE, raw.accent_fill) >= 4.5, "{name} white/accent_fill");
        assert!(contrast_ratio(Color::WHITE, raw.close_hover) >= 3.0, "{name} white/close_hover");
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
            assert!(contrast_ratio(lane, raw.card) >= 3.0, "{name} lane[{idx}] < 3.0");
        }
        for surface in [raw.chrome, raw.popup, raw.frame, raw.input_bg] {
            assert!(contrast_ratio(raw.text, surface) >= 7.0, "{name} text/surface < 7.0");
            assert!(contrast_ratio(raw.muted, surface) >= 4.5, "{name} muted/surface < 4.5");
        }
        assert!(contrast_ratio(raw.text, raw.selected) >= 4.5, "{name} text/selected");
        assert!(contrast_ratio(raw.ident, raw.selected) >= 5.0, "{name} ident/selected");
        assert!(contrast_ratio(raw.dim, raw.card) >= 4.5, "{name} dim/card");
        assert!(contrast_ratio(raw.error, raw.card) >= 4.5, "{name} error/card");
        assert!(contrast_ratio(raw.git_del, raw.card) >= 4.5, "{name} git_del/card");
        if matches!(id, KodeThemeId::ObsidianDark | KodeThemeId::ObsidianLight) {
            assert!(text_ratio >= 10.0, "{name} Obsidian text/card < 10.0");
            assert!(muted_ratio >= 5.5, "{name} Obsidian muted/card < 5.5");
        }
        assert_eq!(raw.ansi.len(), 16);
        assert_eq!(KodeThemeId::from_id(id.id()), Some(id));
    }
    let _ = default_ansi(true);
}

/// Ensures all 12 external `assets/themes/*.jsonc` files match `KodeThemeId::tokens()` bit-for-bit.
#[test]
fn external_jsonc_themes_match_builtin_presets_exactly() {
    let snapshot = ThemeCatalogSnapshot::load(None);
    assert!(snapshot.problems.is_empty(), "catalog problems: {:?}", snapshot.problems);
    for id in KodeThemeId::ALL {
        let loaded = load_builtin_theme_from_jsonc(id)
            .unwrap_or_else(|e| panic!("external theme '{}' failed: {e}", id.id()));
        assert_eq!(loaded.raw, id.tokens(), "external JSONC drifted for '{}'", id.id());
        let fallback = KodeThemeId::KodeDark.build_palette();
        let parsed = parse_custom_theme_jsonc(builtin_theme_jsonc(id), &fallback)
            .unwrap_or_else(|e| panic!("embedded JSONC '{}' failed: {e}", id.id()));
        assert!(parsed.warnings.is_empty(), "embedded JSONC '{}' warnings: {:?}", id.id(), parsed.warnings);
        assert!(snapshot.entries.contains_key(id.id()));
    }
}

/// Ensures grouped JSONC overrides, comments, trailing commas, and error fallback work cleanly.
#[test]
fn custom_theme_json_applies_valid_overrides_and_falls_back_on_error() {
    let mut manager = ThemeManager::new(KodeThemeId::KodeDark);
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
    assert!(parsed.warnings.is_empty(), "unexpected warnings: {:?}", parsed.warnings);
    assert_eq!(parsed.palette.raw.frame, rgb(0x1A, 0x1B, 0x20));
    assert_eq!(parsed.palette.raw.syntax.kw, rgb(0xFF, 0xA0, 0xC8));
    assert!(manager.apply_custom_json(valid));
    assert_eq!(manager.revision(), initial_rev + 1);
    assert!(manager.last_warning().is_none());

    let flat = parse_custom_theme_json(r##"{ "dark": false, "card": "#FAFAFA" }"##, manager.active())
        .unwrap_or_else(|e| panic!("flat override failed: {e}"));
    assert!(!flat.raw.dark);
}

/// Ensures `include` resolution blocks traversal escapes, cycles, and excessive nesting depth.
#[test]
fn include_loader_enforces_confinement_cycle_and_depth_guards() {
    let root = temp_dir("include");
    let outside = temp_dir("outside");
    let fallback = KodeThemeId::KodeDark.build_palette();
    fs::write(outside.join("secret.jsonc"), r##"{ "colors": { "frame": "#000000" } }"##)
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(root.join("escape.jsonc"), r##"{ "include": "../outside/secret.jsonc" }"##)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(load_theme_file_with_includes(&root.join("escape.jsonc"), &root, &fallback).is_err());
    fs::write(root.join("a.jsonc"), r##"{ "include": "b.jsonc" }"##)
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(root.join("b.jsonc"), r##"{ "include": "a.jsonc" }"##)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(load_theme_file_with_includes(&root.join("a.jsonc"), &root, &fallback).is_err());

    fs::write(root.join("base.jsonc"), r##"{ "colors": { "frame": "#101218" } }"##)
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
    fs::write(
        dir.join("my-custom.jsonc"),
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

/// Pins the 6 clean family names (zero Dark/Light suffixes) and backward-compatible slug parsing.
#[test]
fn orthogonal_six_families_and_legacy_slugs_resolve_cleanly() {
    let families = [
        (KodeThemeFamily::Kode, "kode", "Kode", KodeThemeId::KodeDark, KodeThemeId::KodeLight),
        (KodeThemeFamily::IntellijIdea, "intellij-idea", "IntelliJ IDEA", KodeThemeId::IdeaDark, KodeThemeId::IdeaLight),
        (KodeThemeFamily::Fleet, "fleet", "Fleet", KodeThemeId::FleetDark, KodeThemeId::FleetLight),
        (KodeThemeFamily::Claude, "claude", "Claude", KodeThemeId::ClaudeDark, KodeThemeId::ClaudeLight),
        (KodeThemeFamily::Zed, "zed", "Zed", KodeThemeId::ZedDark, KodeThemeId::ZedLight),
        (KodeThemeFamily::Obsidian, "obsidian", "Obsidian", KodeThemeId::ObsidianDark, KodeThemeId::ObsidianLight),
    ];
    for (family, slug, label, dark, light) in families {
        assert_eq!(family.id(), slug);
        assert_eq!(family.display_name(), label);
        assert!(!label.contains("Dark") && !label.contains("Light"), "suffix leaked: {label}");
        assert_eq!(family.resolve(true), dark);
        assert_eq!(family.resolve(false), light);
        assert_eq!(dark.family(), family);
        assert_eq!(light.family(), family);
        assert_eq!(dark.display_name(), label);
        assert_eq!(light.display_name(), label);
        assert_eq!(KodeThemeFamily::from_id(slug), Some(family));
        assert_eq!(KodeThemeId::from_id(slug), Some(dark));
    }
    assert_eq!(KodeThemeId::for_polarity(true).len(), 6);
    assert_eq!(KodeThemeId::for_polarity(false).len(), 6);
    for (legacy, expected) in [
        ("kode-midnight", KodeThemeId::ClaudeDark),
        ("kode-paper", KodeThemeId::ClaudeLight),
        ("kode-slate", KodeThemeId::ZedDark),
        ("kode-mist", KodeThemeId::ZedLight),
        ("kode-contrast-dark", KodeThemeId::ObsidianDark),
        ("kode-contrast-light", KodeThemeId::ObsidianLight),
        ("idea", KodeThemeId::IdeaDark),
        ("intellij", KodeThemeId::IdeaDark),
        ("dark", KodeThemeId::KodeDark),
        ("light", KodeThemeId::KodeLight),
    ] {
        assert_eq!(KodeThemeId::from_id(legacy), Some(expected), "legacy slug {legacy}");
    }
}

/// Ensures missing or malformed external asset theme directories degrade gracefully to embedded JSONC.
#[test]
fn missing_or_corrupt_asset_dir_falls_back_gracefully() {
    let missing = temp_dir("missing-assets").join("does-not-exist");
    let snap_missing = ThemeCatalogSnapshot::load_with_assets(Some(&missing), None);
    assert_eq!(snap_missing.entries.len(), 12);
    assert!(snap_missing.problems.is_empty());
    let corrupt_dir = temp_dir("corrupt-assets");
    fs::write(corrupt_dir.join("kode-dark.jsonc"), "{ invalid jsonc")
        .unwrap_or_else(|e| panic!("{e}"));
    let snap_corrupt = ThemeCatalogSnapshot::load_with_assets(Some(&corrupt_dir), None);
    assert_eq!(snap_corrupt.entries.len(), 12);
    assert!(
        snap_corrupt.problems.iter().any(|p| p.contains("kode-dark") && p.contains("fallback")),
        "expected fallback diagnostic: {:?}",
        snap_corrupt.problems
    );
    assert_eq!(snap_corrupt.entries["kode-dark"].palette.raw, KodeThemeId::KodeDark.tokens());
    let _ = fs::remove_dir_all(&corrupt_dir);
    let _ = fs::remove_dir_all(missing.parent().unwrap_or(&missing));
}

/// Verifies Kode Dark (flagship desktop IDE palette) & Kode Light surface hierarchy and list steps.
#[test]
fn kode_dark_and_light_surface_hierarchy_contrast_and_list_steps() {
    let dark = KodeThemeId::KodeDark.tokens();
    let light = KodeThemeId::KodeLight.tokens();
    assert_eq!(dark.frame, rgb(0x31, 0x32, 0x33));
    assert_eq!(dark.chrome, rgb(0x32, 0x33, 0x33));
    assert_eq!(dark.card, rgb(0x29, 0x2A, 0x30));
    assert_eq!(dark.caret_row, rgb(0x2F, 0x32, 0x39));
    assert_eq!(dark.syntax.kw, rgb(0xF9, 0x7B, 0xB0));
    assert_eq!(light.frame, rgb(0xEA, 0xEB, 0xEF));
    assert_eq!(light.chrome, rgb(0xF4, 0xF5, 0xF7));
    assert_eq!(light.card, rgb(0xFF, 0xFF, 0xFF));

    let idea_dark = KodeThemeId::IdeaDark.tokens();
    let idea_light = KodeThemeId::IdeaLight.tokens();
    assert_eq!(idea_dark.chrome, rgb(0x2B, 0x2D, 0x30));
    assert_eq!(idea_dark.card, rgb(0x1E, 0x1F, 0x22));
    assert_eq!(idea_dark.syntax.kw, rgb(0xCF, 0x8E, 0x6D));
    assert_eq!(idea_dark.syntax.fn_name, rgb(0x56, 0xA8, 0xF5));
    assert_eq!(idea_dark.syntax.str_lit, rgb(0x6A, 0xAB, 0x73));
    assert_eq!(idea_light.syntax.kw, rgb(0x00, 0x33, 0xB3));
    assert_eq!(idea_light.syntax.str_lit, rgb(0x05, 0x71, 0x15));

    for (name, raw) in [("Kode Dark", dark), ("Kode Light", light), ("IDEA Dark", idea_dark), ("IDEA Light", idea_light)] {
        assert_ne!(raw.list_selected_focused, raw.selected, "{name}: list vs editor selection");
        for surface in [raw.card, raw.chrome, raw.frame, raw.popup, raw.input_bg] {
            assert!(contrast_ratio(raw.text, surface) >= 7.0, "{name}: text/surface < 7:1");
        }
        assert!(contrast_ratio(raw.gutter_idle, raw.card) >= 4.5, "{name}: gutter < 4.5:1");
        let base = relative_luminance(raw.chrome);
        let hover = (relative_luminance(raw.list_hover) - base).abs();
        let unfocused = (relative_luminance(raw.list_selected_unfocused) - base).abs();
        let focused = (relative_luminance(raw.list_selected_focused) - base).abs();
        assert!(hover < unfocused && unfocused < focused, "{name}: invalid list luminance order");
        let selected_comment = crate::workbench_app::chrome::text::selected_comment_color(raw.text);
        assert!(contrast_ratio(selected_comment, raw.selected) >= 4.5, "{name}: selected comment");
    }
}

/// Pins code role contrast over both editor canvas and selection for flagship Kode Dark/Light.
#[test]
fn kode_dark_and_light_code_roles_meet_wcag_over_card_and_selection() {
    for (name, raw) in [
        ("Kode Dark", KodeThemeId::KodeDark.tokens()),
        ("Kode Light", KodeThemeId::KodeLight.tokens()),
    ] {
        for (role, color) in [
            ("keyword", raw.syntax.kw),
            ("comment", raw.syntax.cmt),
            ("string", raw.syntax.str_lit),
            ("number", raw.syntax.num),
            ("type", raw.syntax.ty),
            ("fn_decl", raw.syntax.fn_name),
            ("tag", raw.syntax.attr),
        ] {
            assert!(contrast_ratio(color, raw.card) >= 4.5, "{name}: {role} card < 4.5");
            assert!(contrast_ratio(color, raw.selected) >= 3.0, "{name}: {role} selection < 3.0");
        }
    }
}

/// Pins bold keywords, italic-comment toggle behavior, and bold headings.
#[test]
fn syntax_styles_pin_bold_keywords_italic_toggle_and_body_annotations() {
    let keyword = crate::workbench_app::chrome::mono_bold_paint(rgb(0xF9, 0x7B, 0xB0), Px(13.0));
    assert_eq!(keyword.font_weight(), FontWeight::BOLD);
    assert_eq!(keyword.font_style(), FontStyle::Normal);
    assert_eq!(keyword.font_family(), crate::workbench_app::typography::code_font_family_spec());
    let italic = crate::workbench_app::chrome::mono_paint(
        rgb(0x7E, 0xB6, 0x76),
        Px(13.0),
        FontWeight::NORMAL,
        FontStyle::Italic,
    );
    assert_eq!(italic.font_style(), FontStyle::Italic);
    assert_eq!(italic.font_weight(), FontWeight::NORMAL);
    let heading = crate::workbench_app::chrome::text_bold_paint(rgb(0xE2, 0xE4, 0xEA), Px(20.0));
    assert_eq!(heading.font_weight(), FontWeight::BOLD);
    let text_src = include_str!("../workbench_app/chrome/text.rs");
    assert!(text_src.contains("keyword: mono_bold_text"));
    assert!(text_src.contains("comment: mono_italic_text"));
    assert!(text_src.contains("heading: text_bold"));
}

/// Enforces WCAG AA (`>= 4.5:1`) contrast for selected-row primary, secondary, and git-status
/// foregrounds across all 12 built-in themes (6 Light + 6 Dark) and primary accent buttons.
#[test]
fn all_builtin_themes_meet_wcag_aa_on_selected_rows_and_primary_buttons() {
    let dark_git_log_sel = rgb(0x2E, 0x43, 0x6E);
    for id in KodeThemeId::ALL {
        let name = id.variant_name();
        let raw = id.tokens();
        let focused = raw.list_selected_focused;
        let unfocused = raw.list_selected_unfocused;

        // Primary accent buttons render white ink over `accent_fill` in both polarities.
        let btn_ratio = contrast_ratio(Color::WHITE, raw.accent_fill);
        assert!(
            btn_ratio >= 4.5,
            "{name}: white on accent_fill {btn_ratio:.2}:1 < 4.5:1"
        );

        if raw.dark {
            // Dark selected rows render `text` on `list_selected_focused` and `white`/`text` on navy.
            for (label, fg, bg) in [
                ("text on list_selected_focused", raw.text, focused),
                ("text on list_selected_unfocused", raw.text, unfocused),
                ("white on git_log_selected", Color::WHITE, dark_git_log_sel),
                ("text on git_log_selected", raw.text, dark_git_log_sel),
            ] {
                let ratio = contrast_ratio(fg, bg);
                assert!(ratio >= 4.5, "{name}: {label} {ratio:.2}:1 < 4.5:1");
            }
        } else {
            // Light selected rows keep dark text, secondary ink, and git-status hues >= 4.5:1.
            for (bg_name, bg) in [
                ("list_selected_focused", focused),
                ("list_selected_unfocused", unfocused),
            ] {
                for (fg_name, fg) in [
                    ("text", raw.text),
                    ("muted", raw.muted),
                    ("dim", raw.dim),
                    ("git_add", raw.git_add),
                    ("git_mod", raw.git_mod),
                    ("git_del", raw.git_del),
                    ("git_conflict", raw.git_conflict),
                    ("git_untracked", raw.git_untracked),
                ] {
                    let ratio = contrast_ratio(fg, bg);
                    assert!(
                        ratio >= 4.5,
                        "{name}: {fg_name} on {bg_name} {ratio:.2}:1 < 4.5:1"
                    );
                }
            }
        }
    }
}

/// Confirms rainbow brackets stay off by default while caret-pair bracket matching remains wired.
#[test]
fn rainbow_brackets_default_off_and_caret_pair_highlight_remains_available() {
    let highlights = include_str!("../workbench_app/emit/editor/highlights.rs");
    assert!(highlights.contains("RAINBOW_BRACKETS_ENABLED_BY_DEFAULT: bool = false"));
    assert!(highlights.contains("HighlightLayer::BracketMatch"));
}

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
