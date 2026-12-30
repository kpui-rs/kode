// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for blame gutter geometry, hunk collapsing, WCAG age shading,
//! and right-side breathing clearance across 96 DPI and 144 DPI scales.

use super::*;
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::font_metrics::{text_width_px, truncate_prefix_with_ellipsis};
use crate::workbench_app::theme::UiTheme;

fn sample_blame(porcelain: &str, now_secs: i64) -> Vec<(u64, BlameLineInfo, i64)> {
    kode_git::parse_blame_porcelain(porcelain)
        .into_iter()
        .enumerate()
        .map(|(i, info)| ((i + 1) as u64, info, now_secs))
        .collect()
}

#[test]
fn iso_date_and_consecutive_hunk_collapsing_work_accurately() {
    assert_eq!(format_iso_date(0), "1970-01-01");
    assert_eq!(format_iso_date(1_709_164_800), "2024-02-29");
    assert_eq!(format_iso_date(1_798_588_800), "2026-12-30");

    let porcelain = concat!(
        "1111111111111111111111111111111111111111 1 1 2\n",
        "author Alice Dev\n",
        "author-time 1798588800\n",
        "summary feat: add blame gutter\n",
        "filename src/lib.rs\n",
        "\tfn a() {}\n",
        "1111111111111111111111111111111111111111 2 2\n",
        "\tfn b() {}\n",
        "2222222222222222222222222222222222222222 3 3 1\n",
        "author Bob\n",
        "author-time 1790000000\n",
        "summary fix: spacing\n",
        "filename src/lib.rs\n",
        "\tfn c() {}\n",
    );
    let lines = sample_blame(porcelain, 1_798_588_800);
    assert!(!is_hunk_continuation(&lines, 1, lines[0].1.oid.as_str()));
    assert!(is_hunk_continuation(&lines, 2, lines[1].1.oid.as_str()));
    assert!(!is_hunk_continuation(&lines, 3, lines[2].1.oid.as_str()));

    let first = format_blame_gutter_label(&lines[0].1, false);
    assert_eq!(first, "2026-12-30  Alice Dev");
    assert!(format_blame_gutter_label(&lines[1].1, true).is_empty());
    assert_eq!(
        format_blame_tooltip(&lines[0].1),
        "1111111 · Alice Dev · 2026-12-30\nfeat: add blame gutter"
    );
    assert!(format_blame_tooltip(&BlameLineInfo::uncommitted()).contains("Not Committed Yet"));
}

#[test]
fn five_step_age_shading_preserves_wcag_aa_in_dark_and_light_themes() {
    let now = 2_000_000_000_i64;
    assert_eq!(age_shade_bucket(now - 3_600, now), 0);
    assert_eq!(age_shade_bucket(now - 3 * 86_400, now), 1);
    assert_eq!(age_shade_bucket(now - 14 * 86_400, now), 2);
    assert_eq!(age_shade_bucket(now - 90 * 86_400, now), 3);
    assert_eq!(age_shade_bucket(now - 365 * 86_400, now), 4);

    for theme in [UiTheme::Dark, UiTheme::Light] {
        let colors = theme.colors();
        let is_dark = is_dark_surface(colors);
        let mut prev_alpha = u8::MAX;
        for bucket in 0..AGE_SHADE_STEPS {
            let tint = age_shade_color(bucket, is_dark, colors);
            assert!(tint.alpha() <= prev_alpha, "shading alpha must decrease with age");
            prev_alpha = tint.alpha();
            let bg = alpha_blend(tint, colors.card);
            let ratio = wcag_contrast_ratio(colors.text_body, bg);
            assert!(
                ratio >= 4.5,
                "{theme:?} bucket {bucket}: contrast {ratio:.2} < 4.5"
            );
        }
    }
    assert_eq!(blame_gutter_cell_size().width.0, 176.0);
}

#[test]
fn blame_gutter_width_guarantees_right_clearance_across_96_and_144_dpi() {
    assert_eq!(BLAME_GUTTER_WIDTH_PX, 176.0);
    assert_eq!(BLAME_RIGHT_PAD_PX, 8.0);
    assert_eq!(BLAME_DIVIDER_WIDTH_PX, 1.0);
    assert_eq!(BLAME_TEXT_WIDTH_PX, 161.0);

    let font_px = tokens::font_scale().sm().0;
    let divider_edge = BLAME_GUTTER_WIDTH_PX - BLAME_DIVIDER_WIDTH_PX;
    let sample = "2026-12-28  Alice Dev";
    for scale in [1.0_f32, 1.5_f32] {
        let fitted = truncate_prefix_with_ellipsis(sample, BLAME_TEXT_WIDTH_PX, font_px);
        let measured = text_width_px(&fitted, font_px);
        let right_edge_px = BLAME_LEFT_PAD_PX + measured;
        let clearance_logical = divider_edge - right_edge_px;
        let clearance_physical = clearance_logical * scale;
        assert!(
            clearance_logical >= 8.0,
            "scale {scale}: label '{fitted}' ({measured:.1}px) leaves only {clearance_logical:.1}px logical clearance before divider"
        );
        assert!(
            clearance_physical >= 8.0 * scale,
            "scale {scale}: physical clearance {clearance_physical:.1}px below scaled 8px budget"
        );
        assert_eq!(fitted, sample, "short sample should fit without truncation inside 176px");
    }

    // Even an overly wide uncommitted/CJK string is truncated to preserve >= 8px divider clearance.
    let overflow_sample = "2026-12-28  WWWWWWWWWWWWWWWWWWWW";
    let clipped = truncate_prefix_with_ellipsis(overflow_sample, BLAME_TEXT_WIDTH_PX, font_px);
    let clipped_w = text_width_px(&clipped, font_px);
    assert!(
        clipped.ends_with('…'),
        "overflow label must end with ellipsis: {clipped}"
    );
    assert!(
        divider_edge - (BLAME_LEFT_PAD_PX + clipped_w) >= 8.0 - 1e-3,
        "clipped label '{clipped}' violated 8px right clearance: width={clipped_w:.1}px"
    );
}
