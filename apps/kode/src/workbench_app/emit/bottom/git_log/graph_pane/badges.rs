// @author kongweiguang
#![deny(unsafe_code)]

//! Crisp ref chip visual grammar: filled subtle pills for HEAD, local branches, amber tags, and
//! purple stashes; hollow 1px-outlined pills for remote-tracking branches; `+N` overflow with full
//! `a11y` ref list.

#[path = "badges_render.rs"]
mod render;

use kode_core::i18n::ArgValue;
use kode_git::{MAX_INLINE_REF_BADGES, RefBadgeKind, merge_commit_refs};
use kpui::kit::with_alpha;
use kpui::types::Color;

pub(super) use self::render::{emit_overflow_ref_popover, emit_ref_chips};
use super::super::graph_lanes_ui::{display_width, truncate_width};
use super::super::graph_palette::{AMBER_TAG_COLOR, TEAL_REF_COLOR, GraphLogPalette};
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::font_metrics::text_width_px;
use crate::workbench_app::i18n::tr_args;

pub(super) const PILL_HEIGHT_PX: f32 = 18.0;
pub(super) const PILL_RADIUS_PX: f32 = 4.0;
pub(super) const PILL_GAP_PX: f32 = 4.0;
/// Extra horizontal breathing room inside hollow 1px-outlined remote pills so trailing glyphs
/// never graze the right border stroke (matching the visual padding of filled pills).
pub(super) const HOLLOW_PILL_EXTRA_PAD_PX: f32 = 6.0;
pub(super) const STASH_COLOR_DARK: Color = Color::from_rgba8_unpremultiplied(0xA4, 0x85, 0xE0, 0xFF);
pub(super) const STASH_COLOR_LIGHT: Color = Color::from_rgba8_unpremultiplied(0x6E, 0x4A, 0xB8, 0xFF);
const REMOTE_BORDER_DARK: Color = Color::from_rgba8_unpremultiplied(0x63, 0x8A, 0x99, 0xFF);
const REMOTE_BORDER_LIGHT: Color = Color::from_rgba8_unpremultiplied(0x4B, 0x70, 0x80, 0xFF);

/// Chip body shape separating repository-local refs (filled) from remote-tracking refs (hollow).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RefChipShape {
    /// Subtle tinted pill fill with a crisp 1px border.
    Filled,
    /// Transparent interior with a crisp 1px outlined border for remote-tracking branches.
    Hollow,
}

/// Visual role driving pill fill, border, icon mark, and text contrast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RefChipVisual {
    Head,
    Local,
    LocalRemotePair,
    Remote,
    Tag,
    Stash,
    Overflow,
}

/// Resolved paint palette for one rendered ref chip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RefChipStyle {
    pub(super) shape: RefChipShape,
    /// `None` guarantees a truly transparent interior for hollow remote-tracking pills.
    pub(super) fill: Option<Color>,
    pub(super) border: Color,
    pub(super) mark_ink: Color,
}

/// One inline ref chip ready for emission with accessibility metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RefChipSpec {
    pub(super) label: String,
    pub(super) visual: RefChipVisual,
    pub(super) shape: RefChipShape,
    pub(super) is_head: bool,
    pub(super) a11y_label: String,
}

/// Complete inline chip strip plus full/overflow ref lists for one commit row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct CommitRefChips {
    pub(super) visible: Vec<RefChipSpec>,
    pub(super) overflow_count: usize,
    pub(super) all_refs: Vec<String>,
    pub(super) overflow_refs: Vec<String>,
}

/// Returns `true` when `full_ref` marks a parent-anchored stash ref returned by `load_refs`.
pub(super) fn is_stash_full_ref(full_ref: &str) -> bool {
    full_ref == "refs/stash"
        || full_ref.starts_with("refs/stash@{")
        || full_ref.starts_with("refs/stash/")
}

/// Returns `true` when a raw commit decoration string represents a stash ref.
pub(super) fn is_stash_decoration(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed == "refs/stash" || trimmed == "stash" || trimmed.starts_with("stash@{")
}

/// Maps a ref chip visual role to its filled or hollow paint specification.
#[must_use]
pub(super) fn chip_style(visual: RefChipVisual, is_dark: bool, palette: &GraphLogPalette) -> RefChipStyle {
    match visual {
        RefChipVisual::Head => RefChipStyle {
            shape: RefChipShape::Filled,
            fill: Some(with_alpha(AMBER_TAG_COLOR, if is_dark { 0.18 } else { 0.14 })),
            border: with_alpha(AMBER_TAG_COLOR, if is_dark { 0.62 } else { 0.55 }),
            mark_ink: AMBER_TAG_COLOR,
        },
        RefChipVisual::Local | RefChipVisual::LocalRemotePair => RefChipStyle {
            shape: RefChipShape::Filled,
            fill: Some(with_alpha(TEAL_REF_COLOR, if is_dark { 0.18 } else { 0.12 })),
            border: with_alpha(TEAL_REF_COLOR, if is_dark { 0.52 } else { 0.45 }),
            mark_ink: TEAL_REF_COLOR,
        },
        RefChipVisual::Remote => RefChipStyle {
            shape: RefChipShape::Hollow,
            fill: None,
            border: if is_dark { REMOTE_BORDER_DARK } else { REMOTE_BORDER_LIGHT },
            mark_ink: if is_dark { REMOTE_BORDER_DARK } else { REMOTE_BORDER_LIGHT },
        },
        RefChipVisual::Tag => RefChipStyle {
            shape: RefChipShape::Filled,
            fill: Some(with_alpha(AMBER_TAG_COLOR, if is_dark { 0.15 } else { 0.12 })),
            border: with_alpha(AMBER_TAG_COLOR, if is_dark { 0.48 } else { 0.42 }),
            mark_ink: AMBER_TAG_COLOR,
        },
        RefChipVisual::Stash => {
            let color = if is_dark { STASH_COLOR_DARK } else { STASH_COLOR_LIGHT };
            RefChipStyle {
                shape: RefChipShape::Filled,
                fill: Some(with_alpha(color, if is_dark { 0.20 } else { 0.12 })),
                border: with_alpha(color, if is_dark { 0.62 } else { 0.52 }),
                mark_ink: color,
            }
        }
        RefChipVisual::Overflow => RefChipStyle {
            shape: RefChipShape::Filled,
            fill: Some(with_alpha(palette.text_muted, if is_dark { 0.16 } else { 0.10 })),
            border: with_alpha(palette.text_muted, if is_dark { 0.42 } else { 0.35 }),
            mark_ink: palette.text_muted,
        },
    }
}

/// Splits raw commit decorations into non-stash refs and deduplicated normalized stash labels.
fn partition_stash_refs(raw_refs: &[String], stash_labels: &[&str]) -> (Vec<String>, Vec<String>) {
    let mut non_stash_refs = Vec::with_capacity(raw_refs.len());
    let mut stashes: Vec<String> = Vec::new();
    for raw in raw_refs {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if is_stash_decoration(trimmed) {
            let normalized = if trimmed == "refs/stash" || trimmed == "stash" {
                "stash@{0}".to_owned()
            } else {
                trimmed.to_owned()
            };
            if !stashes.contains(&normalized) {
                stashes.push(normalized);
            }
        } else {
            non_stash_refs.push(trimmed.to_owned());
        }
    }
    for label in stash_labels {
        let trimmed = label.trim();
        if !trimmed.is_empty() && !stashes.iter().any(|existing| existing == trimmed) {
            stashes.push(trimmed.to_owned());
        }
    }
    (non_stash_refs, stashes)
}

/// Converts a merged ref summary plus stash labels into an ordered list of chip tuples.
fn collect_ordered_chips(
    summary: kode_git::MergedRefSummary,
    stashes: Vec<String>,
) -> Vec<(String, RefChipVisual, bool, Vec<String>)> {
    let mut ordered = Vec::new();
    for badge in summary.visible {
        if badge.kind == RefBadgeKind::Overflow {
            continue;
        }
        let visual = match badge.kind {
            RefBadgeKind::HeadBranch => RefChipVisual::Head,
            RefBadgeKind::LocalRemotePair => RefChipVisual::LocalRemotePair,
            RefBadgeKind::Local => RefChipVisual::Local,
            RefBadgeKind::Remote => RefChipVisual::Remote,
            RefBadgeKind::Tag => RefChipVisual::Tag,
            RefBadgeKind::Overflow => RefChipVisual::Overflow,
        };
        ordered.push((badge.label, visual, badge.is_head, badge.raw_refs));
    }
    for raw in summary.overflow_refs {
        let visual = if raw.starts_with("tag:") {
            RefChipVisual::Tag
        } else if raw.contains('/') {
            RefChipVisual::Remote
        } else {
            RefChipVisual::Local
        };
        ordered.push((raw.clone(), visual, false, vec![raw]));
    }
    // Insert anchored stash markers right after HEAD/local refs so stashes stay visible inline.
    let insert_at = ordered
        .iter()
        .position(|(_, visual, _, _)| matches!(visual, RefChipVisual::Remote | RefChipVisual::Tag))
        .unwrap_or(ordered.len());
    for (offset, stash) in stashes.into_iter().enumerate() {
        ordered.insert(
            insert_at + offset,
            (stash.clone(), RefChipVisual::Stash, false, vec![stash]),
        );
    }
    ordered
}

/// Folds raw commit decorations and parent-anchored stash labels into up to 2 chips plus `+N`.
#[must_use]
pub(super) fn build_commit_ref_chips(
    raw_refs: &[String],
    stash_labels: &[&str],
    head_branch: Option<&str>,
) -> CommitRefChips {
    let (non_stash_refs, stashes) = partition_stash_refs(raw_refs, stash_labels);
    let ordered = collect_ordered_chips(merge_commit_refs(&non_stash_refs, head_branch), stashes);
    let all_refs: Vec<String> = ordered
        .iter()
        .flat_map(|(label, _, _, raw_list)| {
            if raw_list.is_empty() {
                vec![label.clone()]
            } else {
                raw_list.clone()
            }
        })
        .collect();
    let overflow_count = ordered.len().saturating_sub(MAX_INLINE_REF_BADGES);
    let mut visible = Vec::with_capacity(
        ordered.len().min(MAX_INLINE_REF_BADGES) + usize::from(overflow_count > 0),
    );
    for (label, visual, is_head, _) in ordered.iter().take(MAX_INLINE_REF_BADGES) {
        visible.push(RefChipSpec {
            label: label.clone(),
            visual: *visual,
            shape: if *visual == RefChipVisual::Remote {
                RefChipShape::Hollow
            } else {
                RefChipShape::Filled
            },
            is_head: *is_head,
            a11y_label: ref_chip_a11y_label(*visual, label),
        });
    }
    let overflow_refs: Vec<String> = ordered
        .into_iter()
        .skip(MAX_INLINE_REF_BADGES)
        .flat_map(|(_, _, _, raw_list)| raw_list)
        .collect();
    if overflow_count > 0 {
        let joined = all_refs.join(", ");
        let count_i64 = all_refs.len() as i64;
        visible.push(RefChipSpec {
            label: format!("+{overflow_count}"),
            visual: RefChipVisual::Overflow,
            shape: RefChipShape::Filled,
            is_head: false,
            a11y_label: tr_args(
                "git-w23-ref-overflow-a11y",
                &[
                    ("count", ArgValue::Int(count_i64)),
                    ("refs", ArgValue::Str(&joined)),
                ],
            ),
        });
    }
    CommitRefChips {
        visible,
        overflow_count,
        all_refs,
        overflow_refs,
    }
}

fn ref_chip_a11y_label(visual: RefChipVisual, label: &str) -> String {
    let key = match visual {
        RefChipVisual::Head => "git-w23-ref-head-a11y",
        RefChipVisual::Local | RefChipVisual::LocalRemotePair => "git-w23-ref-local-a11y",
        RefChipVisual::Remote => "git-w23-ref-remote-a11y",
        RefChipVisual::Tag => "git-w23-ref-tag-a11y",
        RefChipVisual::Stash => "git-w23-ref-stash-a11y",
        RefChipVisual::Overflow => return label.to_owned(),
    };
    tr_args(key, &[("name", ArgValue::Str(label))])
}

pub(super) fn measure_chip_width(label: &str, has_mark: bool) -> f32 {
    let font_px = tokens::font_scale().sm().0;
    let text_w = text_width_px(label, font_px).ceil();
    let pad_l = if has_mark { 5.0 } else { 6.0 };
    let mark_w = if has_mark { 12.0 } else { 0.0 };
    pad_l + mark_w + text_w + 7.0
}

/// Computes the rendered pill width, adding extra breathing room inside hollow remote outlines.
pub(super) fn measure_chip_width_for_shape(label: &str, has_mark: bool, shape: RefChipShape) -> f32 {
    let base = measure_chip_width(label, has_mark);
    if shape == RefChipShape::Hollow {
        base + HOLLOW_PILL_EXTRA_PAD_PX
    } else {
        base
    }
}

/// Estimates total horizontal space reserved for inline right-aligned ref chips.
pub(super) fn estimate_chips_width(chips: &[RefChipSpec]) -> f32 {
    if chips.is_empty() {
        return 0.0;
    }
    let items: f32 = chips
        .iter()
        .map(|chip| {
            let shown = truncate_width(&chip.label, 20);
            let extra = if chip.shape == RefChipShape::Hollow {
                HOLLOW_PILL_EXTRA_PAD_PX
            } else {
                0.0
            };
            measure_chip_width_for_shape(&shown, chip.visual != RefChipVisual::Overflow, chip.shape)
                .max(display_width(&shown) as f32 * 6.5 + 14.0 + extra)
        })
        .sum();
    items + PILL_GAP_PX * chips.len().saturating_sub(1) as f32
}

#[cfg(test)]
#[path = "badges_tests.rs"]
mod tests;
