// @author kongweiguang
#![deny(unsafe_code)]

//! Pure 1:1 Side-by-Side Diff viewer with a compact `28px` toolbar and aligned `24px` sub-header.

mod center_gutter;
pub(crate) use self::center_gutter::hit_test_diff_hunk_tooltip;
pub(crate) mod combined;
#[cfg(test)]
mod gutter_revert_tests;
#[cfg(test)]
mod gutter_stage_tests;
pub(crate) mod gutter_widgets;
pub(crate) mod header;
mod highlight;
pub(crate) mod image_view;
pub(crate) mod inline_conflict;
pub(crate) mod merge_3pane;
mod options_popover;
#[cfg(test)]
mod options_popover_tests;
mod overview_marks;
mod panes;
pub(crate) mod ribbons;
mod rows;
mod toolbar;
pub(crate) mod unified;
mod viewport;
#[cfg(test)]
mod diff_merge_tests;
#[cfg(test)]
mod diff_view_tests;

use kpui::prelude::{NodeKey, SlotWriter};

use super::common::{RenderContext, g3_action, key};
use crate::workbench_app::controller::DiffViewData;
use crate::workbench_app::messages::G3Command;

/// Unused WP-G3 raw command ID reserved for toggling Diff soft word wrap (`140..=179`).
pub(crate) const DIFF_CMD_TOGGLE_WORD_WRAP: u64 = 170;
/// Unused WP-G3 raw command ID reserved for `F4` Jump-to-Source from the Diff viewer (`140..=179`).
pub(crate) const DIFF_CMD_JUMP_TO_SOURCE: u64 = 179;
/// WP-G3 raw command ID toggling the Diff `⚙` Options popover.
pub(crate) const DIFF_CMD_TOGGLE_OPTIONS: u64 = 263;
/// WP-G3 raw command ID collapsing or expanding all unchanged diff fold regions.
pub(crate) const DIFF_CMD_TOGGLE_ALL_FOLDS: u64 = 264;

/// Emits the 1:1 Side-by-Side Diff viewer (`28px` toolbar + `24px` sub-header + diff surface).
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>, diff: &DiffViewData) {
    let styles = &context.styles.shell.git_diff;
    let root = key("kode/diff/root");
    writer.container(root, styles.diff_scroll, |writer| {
        toolbar::emit_toolbar(writer, context, diff);
        writer.begin_container(root.child(2), styles.diff_divider_h);
        writer.end();
        emit_surface_body(writer, context, diff, root);
        options_popover::emit_if_open(writer, context, diff, root.child(20));
    });
}

fn emit_surface_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    root: NodeKey,
) {
    if kode_git::is_image_path(&diff.path) {
        let snapshot = kode_git::ImageDiffSnapshot::from_bytes(
            &diff.path,
            diff.left_image_bytes.as_deref(),
            diff.right_image_bytes.as_deref(),
        );
        image_view::emit_image_diff_view(
            writer,
            context,
            root.child(11),
            &snapshot,
            image_view::ImageDiffViewState::default(),
            image_view::ImageDiffActions::default(),
        );
    } else if diff.path == "Uncommitted Changes" {
        let entry = combined::CombinedDiffFileEntry {
            path: diff.path.clone(),
            body_row_count: diff.total_rows,
            collapsed: false,
            checked: true,
        };
        combined::emit_combined_sticky_header(
            writer,
            context,
            root.child(12),
            &entry,
            g3_action(context, G3Command::DiffNextFile),
        );
        rows::emit_rows(writer, context, diff, root.child(4));
    } else if diff.left_badge == "CONFLICT" || diff.right_badge == "CONFLICT" {
        if let Some(session) = &diff.merge_session {
            merge_3pane::emit_interactive_merge_session(
                writer,
                context,
                root.child(13),
                &session.merge,
                session.active_conflict_id().unwrap_or(0),
                Some(g3_action(context, G3Command::DiffClose)),
            );
        } else {
            let fallback = kode_git::ThreeWayMergeState::from_texts(
                std::path::PathBuf::from(&diff.path),
                diff.conflict_base_text.as_deref().unwrap_or(""),
                diff.conflict_current_text.as_deref().unwrap_or(""),
                diff.conflict_incoming_text.as_deref().unwrap_or(""),
                diff.conflict_base_text.is_none(),
            );
            merge_3pane::emit_interactive_merge_session(
                writer,
                context,
                root.child(13),
                &fallback,
                0,
                Some(g3_action(context, G3Command::DiffClose)),
            );
        }
    } else if let Some(notice) = &diff.summary_notice {
        writer.container(root.child(3), context.styles.shell.git_diff.diff_fold_bar, |writer| {
            writer.text_styled(root.child(3).child(1), context.styles.text.warn, notice);
        });
    } else {
        rows::emit_rows(writer, context, diff, root.child(4));
    }
}
