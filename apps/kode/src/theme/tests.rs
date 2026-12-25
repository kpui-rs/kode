// @author kongweiguang
#![deny(unsafe_code)]

//! WCAG contrast, derivation, custom JSON fallback, and naming checks for all 8 Kode themes.

use kpui::kit::contrast_ratio;
use kpui::prelude::Color;

use super::kode_themes::default_ansi;
use super::{KodeThemeId, ThemeManager, parse_custom_theme_json};

/// Verifies every built-in Kode theme meets WCAG contrast thresholds across UI, syntax, and lanes.
#[test]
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
        assert!(muted_ratio >= 4.5, "{name} muted/card {muted_ratio:.2} < 4.5");
        assert!(btn_ratio >= 4.5, "{name} white/accent_fill {btn_ratio:.2} < 4.5");
        assert!(close_ratio >= 3.0, "{name} white/close_hover {close_ratio:.2} < 3.0");
        let min_cmt = if raw.dark { 4.0 } else { 4.5 };
        assert!(cmt_ratio >= min_cmt, "{name} syntax.cmt {cmt_ratio:.2} < {min_cmt}");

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
        assert_eq!(raw.ansi.len(), 16);
        assert_eq!(KodeThemeId::from_id(id.id()), Some(id));
    }
    let _ = default_ansi(true);
}

/// Ensures invalid custom JSON preserves the previous active palette and reports a warning.
#[test]
fn custom_theme_json_applies_valid_overrides_and_falls_back_on_error() {
    let mut manager = ThemeManager::new(KodeThemeId::Dark);
    let initial = manager.active().raw;
    let initial_rev = manager.revision();

    assert!(!manager.apply_custom_json("{ \"frame\": \"#ZZZZZZ\" }"));
    assert_eq!(manager.active().raw, initial);
    assert_eq!(manager.revision(), initial_rev);
    assert!(manager.last_warning().is_some());

    let valid = r##"{ "name": "Warm Night", "frame": "#1A1B20", "accent": "#5CA8FF" }"##;
    assert!(manager.apply_custom_json(valid));
    assert_eq!(
        manager.active().raw.frame,
        Color::from_rgba8_unpremultiplied(0x1A, 0x1B, 0x20, 255)
    );
    assert_eq!(manager.revision(), initial_rev + 1);
    assert!(manager.last_warning().is_none());

    let parsed = parse_custom_theme_json(r##"{ "dark": false, "card": "#FAFAFA" }"##, manager.active())
        .unwrap();
    assert!(!parsed.raw.dark);
}

/// Ensures every built-in theme slug/name stays strictly first-party (`Kode*`).
#[test]
fn builtin_theme_names_are_strictly_first_party_kode() {
    for id in KodeThemeId::ALL {
        assert!(id.id().starts_with("kode-"));
        assert!(id.display_name().starts_with("Kode "));
    }
}
