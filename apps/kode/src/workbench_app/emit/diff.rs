// @author kongweiguang
#![deny(unsafe_code)]

//! Pure 1:1 IDEA Diff viewer with a single-row 34px non-overlapping toolbar and NO left file list.

pub(crate) mod combined;
pub(crate) mod header;
mod highlight;
pub(crate) mod image_view;
pub(crate) mod inline_conflict;
pub(crate) mod merge_3pane;
mod panes;
pub(crate) mod ribbons;
mod rows;
pub(crate) mod unified;
mod viewport;
#[cfg(test)]
mod wp_e3_tests;

use kode_core::i18n::ArgValue;
use kode_git::DiffViewLayout;
use kpui::prelude::{NodeKey, SlotWriter};

use crate::icons::KodeIcon;
use crate::workbench_app::i18n::tr_args;
use self::viewport::{ToolbarBudgetInput, toolbar_path_max_chars, truncate_path_tail};
use super::common::{RenderContext, g3_action, icon_button, icon_source_button, key};
use crate::workbench_app::controller::DiffViewData;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::G3Command;

/// Unused WP-G3 raw command ID reserved for toggling Diff soft word wrap (`140..=179`).
pub(crate) const DIFF_CMD_TOGGLE_WORD_WRAP: u64 = 170;
/// Unused WP-G3 raw command ID reserved for `F4` Jump-to-Source from the Diff viewer (`140..=179`).
pub(crate) const DIFF_CMD_JUMP_TO_SOURCE: u64 = 179;

/// Emits the pure 1:1 Diff viewer (34px toolbar + v5 Row-2 header + specialized/synchronized surface).
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>, diff: &DiffViewData) {
    let styles = &context.styles.shell.git_diff;
    let root = key("kode/diff/root");
    writer.container(root, styles.diff_scroll, |writer| {
        emit_toolbar(writer, context, diff);
        if diff.is_commit_diff {
            let props = header::TwoRowHeaderProps {
                source_label: &diff.path,
                show_back_to_log: true,
                left_rev: &diff.left_badge,
                right_rev: &diff.right_badge,
                hunk_index: diff.active_hunk,
                hunk_count: diff.hunk_count,
                added_lines: diff.added_lines,
                removed_lines: diff.removed_lines,
                selected_line_count: diff.selected_line_count,
                back_to_log: Some(g3_action(context, G3Command::DiffClose)),
                prev_file: Some(g3_action(context, G3Command::DiffPrevFile)),
                next_file: Some(g3_action(context, G3Command::DiffNextFile)),
                prev_hunk: Some(g3_action(context, G3Command::DiffPrevHunk)),
                next_hunk: Some(g3_action(context, G3Command::DiffNextHunk)),
                stage_selected: (diff.selected_line_count > 0 && diff.can_stage_lines).then(|| {
                    context
                        .routes
                        .commit_e2
                        .bind(crate::workbench_app::emit::project::commit::actions::CommitE2Msg::DiffStageSelectedLines.encode())
                }),
            };
            header::emit_row2_header(writer, context, root.child(10), &props);
        }
        writer.begin_container(root.child(2), styles.diff_divider_h);
        writer.end();
        emit_surface_body(writer, context, diff, root);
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

/// Emits the single-row 34px toolbar with a flexible `grow_min_zero()` path region preventing overlap.
fn emit_toolbar(writer: &mut SlotWriter, context: &RenderContext<'_>, diff: &DiffViewData) {
    let styles = &context.styles.shell.git_diff;
    let bar = key("kode/diff/toolbar");
    writer.container(bar, styles.diff_toolbar, |writer| {
        emit_nav_group(writer, context, diff, bar.child(1));
        emit_toolbar_divider(writer, context, bar.child(2));
        emit_badges_group(writer, context, diff, bar.child(3));
        emit_path_slot(writer, context, diff, bar.child(4));
        emit_stats_group(writer, context, diff, bar.child(5));
        if !diff.is_commit_diff || diff.allows_stage || diff.allows_revert {
            emit_toolbar_divider(writer, context, bar.child(6));
            emit_actions_group(writer, context, diff, bar.child(7));
        }
        emit_toolbar_divider(writer, context, bar.child(8));
        emit_layout_group(writer, context, diff, bar.child(9));
    });
}

fn emit_toolbar_divider(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.shell.git_diff.diff_divider_v);
    writer.end();
}

fn emit_nav_group(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, context.styles.shell.frame.topbar_group, |writer| {
        icon_button(
            writer,
            node.child(1),
            styles.diff_icon_btn,
            KodeIcon::ArrowUp,
            context.styles.text.inherit_sm,
            g3_action(context, G3Command::DiffPrevHunk),
        );
        icon_button(
            writer,
            node.child(2),
            styles.diff_icon_btn,
            KodeIcon::ArrowDown,
            context.styles.text.inherit_sm,
            g3_action(context, G3Command::DiffNextHunk),
        );
        icon_button(
            writer,
            node.child(3),
            styles.diff_icon_btn,
            KodeIcon::ArrowLeft,
            context.styles.text.inherit_sm,
            g3_action(context, G3Command::DiffPrevFile),
        );
        icon_button(
            writer,
            node.child(4),
            styles.diff_icon_btn,
            KodeIcon::ArrowRight,
            context.styles.text.inherit_sm,
            g3_action(context, G3Command::DiffNextFile),
        );
        let nav_counter = if diff.hunk_count == 0 {
            format!("{}/{}", diff.file_index + 1, diff.file_count)
        } else {
            format!("{}/{}", diff.active_hunk + 1, diff.hunk_count)
        };
        writer.text_styled(node.child(5), context.styles.text.dim, &nav_counter);
    });
}

fn emit_badges_group(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, context.styles.shell.frame.topbar_group, |writer| {
        writer.container(node.child(1), styles.diff_badge, |writer| {
            writer.text_styled(
                node.child(1).child(1),
                context.styles.text.muted,
                &diff.left_badge,
            );
        });
        writer.text_static(node.child(2), context.styles.text.dim, "↔");
        writer.container(node.child(3), styles.diff_badge, |writer| {
            writer.text_styled(
                node.child(3).child(1),
                context.styles.text.muted,
                &diff.right_badge,
            );
        });
    });
}

/// Emits the flexible `grow_min_zero()` path cell using Unicode-safe left truncation.
fn emit_path_slot(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let max_chars = toolbar_path_max_chars(ToolbarBudgetInput {
        viewport_width: context.viewport.width.0,
        left_visible: context.left_visible,
        right_visible: context.right_visible,
        is_commit_diff: diff.is_commit_diff,
        allows_stage: diff.allows_stage,
        allows_revert: diff.allows_revert,
    });
    let short_path = truncate_path_tail(&diff.path, max_chars);
    writer.container(node, context.styles.shell.git_diff.diff_pane, |writer| {
        writer.text_styled(node.child(1), context.styles.text.body, &short_path);
    });
}

fn emit_stats_group(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, context.styles.shell.frame.topbar_group, |writer| {
        let added = format!("+{}", diff.added_lines);
        let removed = format!("-{}", diff.removed_lines);
        writer.text_styled(node.child(1), context.styles.text.git_a, &added);
        writer.text_styled(node.child(2), context.styles.text.git_d, &removed);
        if !diff.allows_stage && !diff.allows_revert {
            writer.text_static(node.child(4), context.styles.text.dim, " ");
            writer.container(node.child(3), styles.diff_badge, |writer| {
                writer.text_styled(node.child(3).child(1), context.styles.text.dim, &tr("git-diff-readonly"));
            });
        }
    });
}

/// Emits compare-mode toggles (outside `CommitVsParent`) and Stage/Revert hunk buttons when allowed.
fn emit_actions_group(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    writer.container(node, context.styles.shell.frame.topbar_group, |writer| {
        if !diff.is_commit_diff {
            let idx_lbl = tr("git-diff-side-index");
            let wt_lbl = tr("git-diff-side-worktree");
            let wt_active = diff.left_badge == idx_lbl && diff.right_badge == wt_lbl;
            let idx_active = diff.left_badge == "HEAD" && diff.right_badge == idx_lbl;
            toolbar_chip(
                writer,
                context,
                key("kode/diff/mode_worktree"),
                &tr("git-diff-mode-worktree"),
                wt_active,
                g3_action(context, G3Command::DiffModeIndexVsWorktree),
            );
            toolbar_chip(
                writer,
                context,
                key("kode/diff/mode_index"),
                &tr("git-diff-mode-index"),
                idx_active,
                g3_action(context, G3Command::DiffModeHeadVsIndex),
            );
        }
        if diff.allows_stage {
            toolbar_chip(
                writer,
                context,
                key("kode/diff/stage_hunk"),
                &tr("git-diff-stage-hunk"),
                false,
                g3_action(context, G3Command::DiffStageActiveHunk),
            );
        }
        if diff.allows_revert {
            toolbar_chip(
                writer,
                context,
                key("kode/diff/revert_hunk"),
                &tr("git-diff-revert-hunk"),
                false,
                g3_action(context, G3Command::DiffRevertActiveHunk),
            );
        }
        if diff.selected_line_count > 0 {
            use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
            if diff.can_stage_lines {
                let lbl = tr_args("git-diff-stage-lines", &[("count", ArgValue::Int(diff.selected_line_count as i64))]);
                toolbar_chip(writer, context, key("kode/diff/stage_lines"), &lbl, true, context.routes.commit_e2.bind(CommitE2Msg::DiffStageSelectedLines.encode()));
            }
            if diff.can_unstage_lines {
                let lbl = tr_args("git-diff-unstage-lines", &[("count", ArgValue::Int(diff.selected_line_count as i64))]);
                toolbar_chip(writer, context, key("kode/diff/unstage_lines"), &lbl, false, context.routes.commit_e2.bind(CommitE2Msg::DiffUnstageSelectedLines.encode()));
            }
            if diff.can_revert_lines {
                let lbl = tr_args("git-diff-revert-lines", &[("count", ArgValue::Int(diff.selected_line_count as i64))]);
                toolbar_chip(writer, context, key("kode/diff/revert_lines"), &lbl, false, context.routes.commit_e2.bind(CommitE2Msg::DiffRevertSelectedLines.encode()));
            }
        }
    });
}

fn toolbar_chip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    active: bool,
    action: kpui::prelude::BoundAction,
) {
    let styles = &context.styles.shell.git_diff;
    let style = if active {
        styles.log_chip_active
    } else {
        styles.log_chip
    };
    writer.begin_container(node, style);
    writer.on_click(action);
    writer.text_styled(node.child(1), context.styles.text.inherit_sm, label);
    writer.end();
}

/// Emits layout toggles (`SideBySide | TopBottom | Unified`), whitespace, wrap, jump (`F4`), and close.
fn emit_layout_group(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let word_wrap = diff.word_wrap;
    writer.container(node, context.styles.shell.frame.topbar_group, |writer| {
        layout_icon(
            writer,
            context,
            node.child(1),
            KodeIcon::DiffSideBySide.source(),
            diff.layout == DiffViewLayout::SideBySide,
            G3Command::DiffLayoutSideBySide,
        );
        layout_icon(
            writer,
            context,
            node.child(2),
            KodeIcon::DiffTopBottom.source(),
            diff.layout == DiffViewLayout::TopBottom,
            G3Command::DiffLayoutTopBottom,
        );
        layout_icon(
            writer,
            context,
            node.child(3),
            KodeIcon::DiffUnified.source(),
            diff.layout == DiffViewLayout::Unified,
            G3Command::DiffLayoutUnified,
        );
        layout_icon(
            writer,
            context,
            node.child(4),
            KodeIcon::IgnoreWhitespace.source(),
            diff.ignore_whitespace,
            G3Command::DiffToggleIgnoreWhitespace,
        );
        toolbar_chip(
            writer,
            context,
            node.child(5),
            &tr("git-diff-word-wrap"),
            word_wrap,
            context.routes.command.bind(DIFF_CMD_TOGGLE_WORD_WRAP),
        );
        icon_button(
            writer,
            node.child(6),
            styles.diff_icon_btn,
            KodeIcon::Code,
            context.styles.text.inherit_sm,
            context.routes.command.bind(DIFF_CMD_JUMP_TO_SOURCE),
        );
        icon_button(
            writer,
            node.child(7),
            styles.diff_icon_btn,
            KodeIcon::Close,
            context.styles.text.inherit_sm,
            g3_action(context, G3Command::DiffClose),
        );
    });
}

fn layout_icon(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    icon: kpui::render::IconSource,
    active: bool,
    command: G3Command,
) {
    let styles = &context.styles.shell.git_diff;
    let container_style = if active {
        styles.diff_icon_btn_active
    } else {
        styles.diff_icon_btn
    };
    icon_source_button(
        writer,
        node,
        container_style,
        icon,
        context.styles.text.inherit_sm,
        g3_action(context, command),
    );
}
