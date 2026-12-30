// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for ref chip visual grammar: filled vs hollow remote pills, amber tags, purple
//! stashes, `+N` overflow truncation with full `a11y` ref list, and parent-anchored stash markers.

use super::*;
use crate::workbench_app::emit::bottom::git_log::graph_palette::GraphLogPalette;
use crate::workbench_app::theme::UiTheme;

fn dark_palette() -> GraphLogPalette {
    GraphLogPalette::from_theme(UiTheme::Dark.colors(), true)
}

#[test]
fn filled_vs_hollow_pill_styling_distinguishes_local_tag_stash_and_remote() {
    let pal = dark_palette();
    let head = chip_style(RefChipVisual::Head, true, &pal);
    let local = chip_style(RefChipVisual::Local, true, &pal);
    let pair = chip_style(RefChipVisual::LocalRemotePair, true, &pal);
    let tag = chip_style(RefChipVisual::Tag, true, &pal);
    let stash = chip_style(RefChipVisual::Stash, true, &pal);
    let remote = chip_style(RefChipVisual::Remote, true, &pal);

    for filled in [head, local, pair, tag, stash] {
        assert_eq!(filled.shape, RefChipShape::Filled);
        assert!(filled.fill.is_some(), "filled chips must have a tint fill");
    }
    assert_eq!(remote.shape, RefChipShape::Hollow);
    assert!(
        remote.fill.is_none(),
        "remote-tracking chips must be truly hollow (no fill)"
    );
    // Tags use amber while stashes use a distinct purple hue.
    assert_eq!(tag.mark_ink, AMBER_TAG_COLOR);
    assert_eq!(stash.mark_ink, STASH_COLOR_DARK);
    assert_ne!(tag.mark_ink, stash.mark_ink);
    assert_ne!(local.mark_ink, stash.mark_ink);
}

#[test]
fn overflow_badge_truncates_to_two_inline_and_exposes_full_a11y_list() {
    let raw = vec![
        "HEAD -> main".to_owned(),
        "origin/main".to_owned(),
        "release/v1".to_owned(),
        "origin/develop".to_owned(),
        "tag: v1.0.0".to_owned(),
    ];
    let chips = build_commit_ref_chips(&raw, &[], Some("main"));
    assert_eq!(chips.overflow_count, 2);
    assert_eq!(chips.visible.len(), 3);
    assert_eq!(chips.visible[0].label, "HEAD · main");
    assert_eq!(chips.visible[0].shape, RefChipShape::Filled);
    assert_eq!(chips.visible[1].label, "release/v1");
    assert_eq!(chips.visible[2].label, "+2");
    assert_eq!(chips.visible[2].visual, RefChipVisual::Overflow);

    let a11y = &chips.visible[2].a11y_label;
    assert!(a11y.contains("HEAD -> main"), "missing HEAD in a11y: {a11y}");
    assert!(a11y.contains("release/v1"), "missing release/v1 in a11y: {a11y}");
    assert!(a11y.contains("origin/develop"), "missing origin/develop in a11y: {a11y}");
    assert!(a11y.contains("tag: v1.0.0"), "missing tag in a11y: {a11y}");
}

#[test]
fn standalone_remote_chip_uses_hollow_shape() {
    let raw = vec!["origin/feature-x".to_owned()];
    let chips = build_commit_ref_chips(&raw, &[], Some("main"));
    assert_eq!(chips.overflow_count, 0);
    assert_eq!(chips.visible.len(), 1);
    assert_eq!(chips.visible[0].label, "origin/feature-x");
    assert_eq!(chips.visible[0].visual, RefChipVisual::Remote);
    assert_eq!(chips.visible[0].shape, RefChipShape::Hollow);
}

#[test]
fn stash_markers_attach_inline_and_deduplicate_with_raw_refs() {
    let raw = vec![
        "HEAD -> main".to_owned(),
        "refs/stash".to_owned(),
        "tag: v0.9.0".to_owned(),
    ];
    let chips = build_commit_ref_chips(&raw, &["stash@{0}", "stash@{1}"], Some("main"));
    assert_eq!(chips.visible[0].label, "HEAD · main");
    assert_eq!(chips.visible[1].label, "stash@{0}");
    assert_eq!(chips.visible[1].visual, RefChipVisual::Stash);
    assert_eq!(chips.visible[1].shape, RefChipShape::Filled);
    assert_eq!(chips.visible[2].label, "+2");
    assert!(chips.all_refs.contains(&"stash@{1}".to_owned()));
    assert!(chips.all_refs.contains(&"tag: v0.9.0".to_owned()));
    assert_eq!(
        chips
            .all_refs
            .iter()
            .filter(|r| r.as_str() == "stash@{0}")
            .count(),
        1,
        "stash@{{0}} must not be duplicated"
    );
    assert!(is_stash_full_ref("refs/stash"));
    assert!(is_stash_full_ref("refs/stash@{0}"));
    assert!(!is_stash_full_ref("refs/heads/main"));
    assert!(!is_stash_full_ref("refs/tags/v1.0.0"));
}

#[test]
fn hollow_remote_pill_adds_horizontal_padding_inside_outline() {
    let filled_w = measure_chip_width_for_shape("origin/main", true, RefChipShape::Filled);
    let hollow_w = measure_chip_width_for_shape("origin/main", true, RefChipShape::Hollow);
    assert!((hollow_w - (filled_w + HOLLOW_PILL_EXTRA_PAD_PX)).abs() < f32::EPSILON);

    let remote = build_commit_ref_chips(&["origin/main".to_owned()], &[], Some("main"));
    let local = build_commit_ref_chips(&["origin/main".to_owned()], &[], None);
    let remote_est = estimate_chips_width(&remote.visible);
    assert!(
        remote_est >= hollow_w,
        "reserved width {remote_est} must cover padded hollow pill width {hollow_w}"
    );
    let mut as_filled = remote.visible;
    as_filled[0].shape = RefChipShape::Filled;
    let filled_est = estimate_chips_width(&as_filled);
    assert!(
        (remote_est - (filled_est + HOLLOW_PILL_EXTRA_PAD_PX)).abs() < f32::EPSILON,
        "expected hollow estimate ({remote_est}) to exceed filled estimate ({filled_est}) by {HOLLOW_PILL_EXTRA_PAD_PX}px"
    );
    assert_eq!(local.visible[0].shape, RefChipShape::Hollow);
}
