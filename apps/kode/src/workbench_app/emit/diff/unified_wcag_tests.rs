// @author kongweiguang
#![cfg(test)]
#![deny(unsafe_code)]

//! WCAG AA (>= 4.5:1) contrast audit for Unified Inline Diff across all 12 built-in themes.

use kpui::prelude::Color;

use crate::theme::KodeThemeId;
use crate::workbench_app::theme::theme_colors_for_preset;

fn relative_luminance(color: Color) -> f32 {
    let [r, g, b, _] = color.to_rgba8_premul();
    let linear = |c: u8| {
        let s = f32::from(c) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

fn contrast_ratio(fg: Color, bg: Color) -> f32 {
    let a = relative_luminance(fg);
    let b = relative_luminance(bg);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn blend(fg: Color, alpha_u8: u8, bg: Color) -> Color {
    let a = f32::from(alpha_u8) / 255.0;
    let inv = 1.0 - a;
    let [fr, fg_c, fb, _] = fg.to_rgba8_premul();
    let [br, bg_c, bb, _] = bg.to_rgba8_premul();
    let mix = |f: u8, b: u8| (f32::from(f) * a + f32::from(b) * inv).round().clamp(0.0, 255.0) as u8;
    Color::from_rgba8_unpremultiplied(mix(fr, br), mix(fg_c, bg_c), mix(fb, bb), 255)
}

#[test]
fn unified_diff_meets_wcag_aa_across_all_12_themes() {
    let mut failures = Vec::new();
    for preset in KodeThemeId::ALL {
        let c = theme_colors_for_preset(preset);
        let add_bg = blend(c.git_a, 34, c.card);
        let del_bg = blend(c.git_d, 34, c.card);
        let intraline_add_bg = blend(c.git_a, 82, add_bg);
        let intraline_del_bg = blend(c.git_d, 82, del_bg);

        let pairs = [
            ("add_text_vs_add_bg", c.text_body, add_bg),
            ("del_text_vs_del_bg", c.text_body, del_bg),
            ("add_marker_vs_add_bg", c.text_body, add_bg),
            ("del_marker_vs_del_bg", c.text_body, del_bg),
            ("hunk_header_vs_elev", c.text_muted, c.card_elevated),
            ("line_num_vs_card", c.gutter_dim, c.card),
            ("line_num_vs_add_bg", c.text_body, add_bg),
            ("line_num_vs_del_bg", c.text_body, del_bg),
            ("intraline_add_text", c.text_body, intraline_add_bg),
            ("intraline_del_text", c.text_body, intraline_del_bg),
        ];
        for (name, fg, bg) in pairs {
            let ratio = contrast_ratio(fg, bg);
            if ratio < 4.5 {
                failures.push(format!("{preset:?} {name}: {ratio:.2}:1"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Unified Diff WCAG AA (< 4.5:1) failures:\n{}",
        failures.join("\n")
    );
}
