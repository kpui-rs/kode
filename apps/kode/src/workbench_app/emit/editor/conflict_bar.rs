// @author kongweiguang
#![deny(unsafe_code)]

//! Inline editor Git merge conflict action strip and line-tint helpers.
//!
//! Renders `Accept Current | Accept Incoming | Accept Both` directly above each visible
//! `<<<<<<<` marker with explicit `SemanticRole::Button` accessibility names and `CursorIcon::Pointer`
//! while returning immediately with zero allocations for clean files.

use kode_core::i18n::ArgValue;
use kpui::prelude::{
    BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter, StyleId,
};

use super::super::common::{RenderContext, spacer};
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::controller::git_commit::conflict::{
    CONFLICT_BASE_MARKER, CONFLICT_END_MARKER, CONFLICT_SEP_MARKER, CONFLICT_START_MARKER,
    ConflictChoice, MergeConflictTarget, match_conflict_marker, pack_resolve_target,
};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::model::EditorLineView;

/// Left padding configured by `chrome::layout::git_diff::fold_bar_layout`.
const FOLD_BAR_PAD_LEFT_PX: f32 = 10.0;
/// Inter-item gap configured by `chrome::layout::git_diff::fold_bar_layout`.
const FOLD_BAR_GAP_PX: f32 = 6.0;

/// Computes the left spacer width so the conflict badge aligns with the code column start X.
#[must_use]
pub(crate) fn conflict_left_indent_px(total_lines: u64, cell_w: f32, blame_open: bool) -> f32 {
    let base_gutter_w = super::guides::gutter_width_px(total_lines, cell_w);
    let total_gutter_w = if blame_open {
        base_gutter_w + super::blame_gutter::BLAME_GUTTER_WIDTH_PX
    } else {
        base_gutter_w
    };
    let code_start_x = total_gutter_w + tokens::spacing().s6().0;
    (code_start_x - FOLD_BAR_PAD_LEFT_PX - FOLD_BAR_GAP_PX).max(0.0)
}

/// Primary inline resolution choices rendered left-to-right above each conflict block.
pub(crate) const INLINE_CONFLICT_CHOICES: [ConflictChoice; 3] = [
    ConflictChoice::Current,
    ConflictChoice::Incoming,
    ConflictChoice::Both,
];

/// Visual role assigned to each visible editor line participating in a conflict block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConflictLineRole {
    /// Marker line (`<<<<<<<`, `|||||||`, `=======`, or `>>>>>>>`).
    Marker,
    /// Line belonging to the current (`HEAD`) section.
    Current,
    /// Line belonging to the diff3 common-ancestor (`|||||||`) section.
    Base,
    /// Line belonging to the incoming section.
    Incoming,
}

/// Per-row conflict metadata derived strictly from the visible editor line slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VisibleConflictRow {
    /// Visual role controlling subtle line background tinting.
    pub(crate) role: ConflictLineRole,
    /// Present only on `<<<<<<<` lines: 0-based index among visible conflict headers.
    pub(crate) header_block_index: Option<usize>,
    /// Present only on `<<<<<<<` lines: exact 0-based document line of the opening marker.
    pub(crate) header_start_line: Option<usize>,
}

/// Classifies visible editor rows inside 2-way and diff3 conflict blocks.
///
/// Fast-paths clean files by returning an empty `Vec` without allocating when no strict conflict
/// marker prefix appears in `lines`.
#[must_use]
pub(crate) fn classify_visible_conflict_lines(
    lines: &[EditorLineView],
) -> Vec<Option<VisibleConflictRow>> {
    let has_marker = lines.iter().any(|l| {
        match_conflict_marker(&l.text, CONFLICT_START_MARKER).is_some()
            || match_conflict_marker(&l.text, CONFLICT_BASE_MARKER).is_some()
            || match_conflict_marker(&l.text, CONFLICT_SEP_MARKER).is_some()
            || match_conflict_marker(&l.text, CONFLICT_END_MARKER).is_some()
    });
    if !has_marker {
        return Vec::new();
    }
    let mut out = vec![None; lines.len()];
    let mut section: Option<ConflictLineRole> = None;
    let mut header_index = 0_usize;

    for (idx, line) in lines.iter().enumerate() {
        if match_conflict_marker(&line.text, CONFLICT_START_MARKER).is_some() {
            out[idx] = Some(VisibleConflictRow {
                role: ConflictLineRole::Marker,
                header_block_index: Some(header_index),
                header_start_line: Some(line.number.saturating_sub(1) as usize),
            });
            header_index += 1;
            section = Some(ConflictLineRole::Current);
        } else if section == Some(ConflictLineRole::Current)
            && match_conflict_marker(&line.text, CONFLICT_BASE_MARKER).is_some()
        {
            out[idx] = Some(VisibleConflictRow {
                role: ConflictLineRole::Marker,
                header_block_index: None,
                header_start_line: None,
            });
            section = Some(ConflictLineRole::Base);
        } else if matches!(
            section,
            Some(ConflictLineRole::Current | ConflictLineRole::Base)
        ) && match_conflict_marker(&line.text, CONFLICT_SEP_MARKER).is_some()
        {
            out[idx] = Some(VisibleConflictRow {
                role: ConflictLineRole::Marker,
                header_block_index: None,
                header_start_line: None,
            });
            section = Some(ConflictLineRole::Incoming);
        } else if section.is_some()
            && match_conflict_marker(&line.text, CONFLICT_END_MARKER).is_some()
        {
            out[idx] = Some(VisibleConflictRow {
                role: ConflictLineRole::Marker,
                header_block_index: None,
                header_start_line: None,
            });
            section = None;
        } else if let Some(role) = section {
            out[idx] = Some(VisibleConflictRow {
                role,
                header_block_index: None,
                header_start_line: None,
            });
        }
    }
    out
}

/// Counts visible conflict header markers so the badge shows remaining visible conflicts.
#[must_use]
pub(crate) fn count_visible_conflict_headers(roles: &[Option<VisibleConflictRow>]) -> usize {
    roles
        .iter()
        .filter(|row| row.is_some_and(|info| info.header_block_index.is_some()))
        .count()
}

/// Resolves the subtle background tint style for a line inside a conflict block.
///
/// Reuses existing diff pane tint styles so non-conflict files introduce zero extra canvas barriers.
#[must_use]
pub(crate) fn conflict_tint_style(
    context: &RenderContext<'_>,
    info: Option<VisibleConflictRow>,
) -> Option<StyleId> {
    let styles = &context.styles.shell.git_diff;
    info.and_then(|row| match row.role {
        ConflictLineRole::Current => Some(styles.diff_half_pane_del),
        ConflictLineRole::Base => Some(styles.diff_half_pane_mod),
        ConflictLineRole::Incoming => Some(styles.diff_half_pane_add),
        ConflictLineRole::Marker => None,
    })
}

/// Formats the localized accessible button name, e.g. `Accept Current (Conflict #1)`.
#[must_use]
pub(crate) fn conflict_action_a11y_label(choice: ConflictChoice, conflict_number: usize) -> String {
    let action = tr(choice.label_key());
    tr_args(
        "git-merge-inline-action-a11y",
        &[
            ("action", ArgValue::Str(&action)),
            ("index", ArgValue::Int(conflict_number as i64)),
        ],
    )
}

/// Emits the inline conflict action bar (`Conflict #N` + 3 resolution buttons) above `<<<<<<<`.
pub(crate) fn emit_conflict_action_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    block_idx: usize,
    start_line: usize,
    visible_total: usize,
) {
    let conflict_number = block_idx + 1;
    let route = context.routes.resolve_merge_conflict;
    let actions = [
        route.bind(pack_resolve_target(
            MergeConflictTarget::StartLine(start_line),
            ConflictChoice::Current,
        )),
        route.bind(pack_resolve_target(
            MergeConflictTarget::StartLine(start_line),
            ConflictChoice::Incoming,
        )),
        route.bind(pack_resolve_target(
            MergeConflictTarget::StartLine(start_line),
            ConflictChoice::Both,
        )),
    ];
    emit_conflict_action_strip_with_actions(
        writer,
        context,
        node,
        conflict_number,
        visible_total,
        actions,
    );
}

/// Renders the compact horizontal action strip with explicit `SemanticRole::Button` nodes.
pub(crate) fn emit_conflict_action_strip_with_actions(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    conflict_number: usize,
    visible_total: usize,
    actions: [BoundAction; 3],
) {
    let styles = &context.styles.shell.git_diff;
    let badge = if visible_total > 1 {
        tr_args(
            "git-merge-inline-badge-of",
            &[
                ("index", ArgValue::Int(conflict_number as i64)),
                ("total", ArgValue::Int(visible_total as i64)),
            ],
        )
    } else {
        tr_args(
            "git-merge-inline-badge",
            &[("index", ArgValue::Int(conflict_number as i64))],
        )
    };
    let cell_w = crate::workbench_app::font_metrics::TextMetrics::for_font_size(f32::from(
        context.shell.settings.font_size.max(8),
    ))
    .cell_width_px();
    let blame_open = super::blame_gutter::is_blame_gutter_active(context);
    let left_indent = conflict_left_indent_px(context.view.editor_total_lines, cell_w, blame_open);
    writer.container(node, styles.diff_fold_bar, |writer| {
        // Spacer aligns the conflict label directly above the opening `<<<<<<<` code column,
        // and the trailing grow spacer prevents `diff_fold_bar`'s centering from shifting it.
        writer.begin_container(node.child(10), context.styles.shell.frame.fit_row);
        if let Ok(ov) =
            LayoutOverride::new_checked(left_indent, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W)
        {
            writer.set_layout_override(ov);
        }
        writer.end();
        writer.text_styled(node.child(1), context.styles.text.body, &badge);
        for (idx, choice) in INLINE_CONFLICT_CHOICES.iter().copied().enumerate() {
            let button = node.child(idx as u64 + 2);
            let label = tr(choice.label_key());
            let a11y_name = conflict_action_a11y_label(choice, conflict_number);
            writer.begin_container(button, styles.log_chip);
            writer.a11y(SemanticRole::Button, &a11y_name);
            writer.on_click(actions[idx]);
            writer.text_styled(button.child(1), context.styles.text.inherit_sm, &label);
            writer.end();
        }
        spacer(writer, context, node.child(9));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::KodeThemeId;
    use crate::workbench_app::theme::{ThemeColors, theme_colors_for_preset};
    use kpui::prelude::Color;

    fn linear_channel(value: u8) -> f32 {
        let s = f32::from(value) / 255.0;
        if s <= 0.040_45 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance(color: Color) -> f32 {
        let [r, g, b, _] = color.to_rgba8_premul();
        0.2126 * linear_channel(r) + 0.7152 * linear_channel(g) + 0.0722 * linear_channel(b)
    }

    fn contrast_ratio(fg: Color, bg: Color) -> f32 {
        let l1 = luminance(fg);
        let l2 = luminance(bg);
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    fn make_lines(text: &str) -> Vec<EditorLineView> {
        text.lines()
            .enumerate()
            .map(|(i, line)| EditorLineView {
                number: i as u64 + 1,
                text: line.to_owned(),
                spans: Vec::new(),
                slice_applied: false,
                slice_start_byte: 0,
                slice_start_col: 0,
                cursor_in_slice: None,
            })
            .collect()
    }

    #[test]
    fn clean_file_returns_empty_without_conflict_metadata() {
        let lines = make_lines("fn main() {\n    let x = 1;\n}\n");
        let roles = classify_visible_conflict_lines(&lines);
        assert!(roles.is_empty());
        assert_eq!(count_visible_conflict_headers(&roles), 0);
    }

    #[test]
    fn classifies_diff3_current_base_and_incoming_rows() {
        let doc = "<<<<<<< HEAD\nours\n||||||| base\nancestor\n=======\ntheirs\n>>>>>>> topic\n";
        let lines = make_lines(doc);
        let roles = classify_visible_conflict_lines(&lines);
        assert_eq!(roles.len(), 7);
        assert_eq!(roles[0].and_then(|r| r.header_start_line), Some(0));
        assert_eq!(roles[1].map(|r| r.role), Some(ConflictLineRole::Current));
        assert_eq!(roles[2].map(|r| r.role), Some(ConflictLineRole::Marker));
        assert_eq!(roles[3].map(|r| r.role), Some(ConflictLineRole::Base));
        assert_eq!(roles[4].map(|r| r.role), Some(ConflictLineRole::Marker));
        assert_eq!(roles[5].map(|r| r.role), Some(ConflictLineRole::Incoming));
        assert_eq!(roles[6].map(|r| r.role), Some(ConflictLineRole::Marker));
    }

    #[test]
    fn conflict_bar_colors_meet_wcag_aa_in_dark_and_light_themes() {
        for preset in [KodeThemeId::KodeDark, KodeThemeId::KodeLight] {
            let colors: ThemeColors = theme_colors_for_preset(preset);
            let badge_ratio = contrast_ratio(colors.text_body, colors.card_elevated);
            let chip_ratio = contrast_ratio(colors.text_muted, colors.card_elevated);
            let hover_ratio = contrast_ratio(colors.text_body, colors.hover_row);
            let strip_hover_ratio = contrast_ratio(colors.text_body, colors.active_row);
            assert!(
                badge_ratio >= 4.5,
                "{preset:?} badge contrast {badge_ratio:.2} < 4.5"
            );
            assert!(
                chip_ratio >= 4.5,
                "{preset:?} chip contrast {chip_ratio:.2} < 4.5"
            );
            assert!(
                hover_ratio >= 4.5,
                "{preset:?} chip hover contrast {hover_ratio:.2} < 4.5"
            );
            assert!(
                strip_hover_ratio >= 4.5,
                "{preset:?} strip hover contrast {strip_hover_ratio:.2} < 4.5"
            );
        }
    }

    #[test]
    fn conflict_left_indent_aligns_badge_with_code_column() {
        let cell_w = 8.0_f32;
        for (total_lines, blame_open) in [(40_u64, false), (1200, false), (40, true)] {
            let indent = conflict_left_indent_px(total_lines, cell_w, blame_open);
            let expected_gutter = super::super::guides::gutter_width_px(total_lines, cell_w)
                + if blame_open {
                    super::super::blame_gutter::BLAME_GUTTER_WIDTH_PX
                } else {
                    0.0
                };
            let code_start_x = expected_gutter + tokens::spacing().s6().0;
            let badge_start_x = FOLD_BAR_PAD_LEFT_PX + indent + FOLD_BAR_GAP_PX;
            assert!(
                (badge_start_x - code_start_x).abs() < 0.01,
                "lines={total_lines} blame={blame_open}: badge_x={badge_start_x} != code_x={code_start_x}"
            );
        }
    }

    #[test]
    fn action_a11y_label_contains_action_and_conflict_number() {
        let label = conflict_action_a11y_label(ConflictChoice::Current, 1);
        assert!(label.contains("1"), "expected conflict number in {label}");
        assert!(!label.is_empty());
    }
}
