// @author kongweiguang

//! Winc soft-tinted ref badge pills (`r=4`, `h<=18`, `9x9` leading `RefMark`) and overflow popover.

use kode_core::i18n::ArgValue;
use kode_git::{MergedRefBadge, RefBadgeKind};
use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::super::common::RenderContext;
use super::super::graph_lanes_ui::{display_width, truncate_width};
use super::super::winc_icons::{WincRefMark, emit_ref_mark};
use super::super::winc_palette::{AMBER_TAG_COLOR, TEAL_REF_COLOR, WincLogPalette};
use crate::workbench_app::i18n::tr_args;

/// Estimates total horizontal space reserved for inline right-aligned ref badges.
pub(super) fn estimate_badges_width(badges: &[MergedRefBadge]) -> f32 {
    badges
        .iter()
        .map(|b| display_width(&b.label).min(20) as f32 * 5.8 + 26.0)
        .sum::<f32>()
}

/// Emits Winc soft-tinted filled ref pills with leading `9x9` `RefMark` glyphs.
pub(in crate::workbench_app::emit::bottom::git_log) fn emit_winc_ref_badges(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    badges: &[MergedRefBadge],
    palette: &WincLogPalette,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        for (index, badge) in badges.iter().enumerate() {
            let label = truncate_width(&badge.label, 20);
            let (style, fg_style, mark, mark_ink) = match badge.kind {
                RefBadgeKind::HeadBranch => (
                    styles.log_ref_pill_head,
                    context.styles.text.body,
                    Some(if badge.label == "HEAD" {
                        WincRefMark::Commit
                    } else {
                        WincRefMark::Branch
                    }),
                    AMBER_TAG_COLOR,
                ),
                RefBadgeKind::LocalRemotePair | RefBadgeKind::Local => (
                    styles.log_ref_pill_local,
                    context.styles.text.body,
                    Some(WincRefMark::Branch),
                    TEAL_REF_COLOR,
                ),
                RefBadgeKind::Remote => (
                    styles.log_ref_pill_remote,
                    context.styles.text.muted,
                    Some(WincRefMark::Remote),
                    TEAL_REF_COLOR,
                ),
                RefBadgeKind::Tag => (
                    styles.log_ref_pill_tag,
                    context.styles.text.body,
                    Some(WincRefMark::Tag),
                    AMBER_TAG_COLOR,
                ),
                RefBadgeKind::Overflow => (
                    styles.log_ref_pill_overflow,
                    context.styles.text.muted,
                    None,
                    palette.text_muted,
                ),
            };
            let pill = node.child(index as u64 + 1);
            writer.container(pill, style, |writer| {
                if let Some(m) = mark {
                    emit_ref_mark(
                        writer,
                        pill.child(1),
                        context.styles.shell.frame.fit_row,
                        m,
                        mark_ink,
                    );
                }
                writer.text_styled(pill.child(2), fg_style, &label);
            });
        }
    });
}

/// Emits the overflow `+N` refs popover list with typed `RefMark` icons.
pub(super) fn emit_overflow_ref_popover(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    refs: &[String],
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let is_dark = matches!(
        context.shell.theme,
        crate::workbench_app::theme::UiTheme::Dark
    );
    let palette = WincLogPalette::from_theme(context.shell.theme.colors(), is_dark);
    writer.container(node, styles.log_options_bar, |writer| {
        let heading = tr_args(
            "git-log-all-refs",
            &[("count", ArgValue::Int(refs.len() as i64))],
        );
        writer.text_styled(node.child(1), context.styles.text.dim, &heading);
        for (idx, r) in refs.iter().enumerate() {
            let row = node.child(10 + idx as u64);
            let mark = if r.starts_with("tag:") {
                WincRefMark::Tag
            } else if r.contains('/') {
                WincRefMark::Remote
            } else {
                WincRefMark::Branch
            };
            writer.container(row, context.styles.shell.frame.fit_row, |writer| {
                emit_ref_mark(
                    writer,
                    row.child(1),
                    context.styles.shell.frame.fit_row,
                    mark,
                    palette.text_muted,
                );
                writer.text_styled(row.child(2), context.styles.text.body, r);
            });
        }
    });
}
