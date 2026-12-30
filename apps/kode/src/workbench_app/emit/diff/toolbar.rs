// @author kongweiguang
#![deny(unsafe_code)]

//! Compact `28px` Diff toolbar and `24px` aligned sub-header metadata strip (1:1 reference layout).

use kode_core::i18n::ArgValue;
use kode_git::DiffViewLayout;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::center_gutter::{
    CHECKBOX_SLOT_X_PX, detect_line_endings, subheader_hairline_commands,
};
use super::gutter_widgets::{
    emit_lock_icon, emit_positioned_checkbox, emit_word_wrap_button, fixed_box, fixed_height,
    fixed_width,
};
use super::viewport::{ToolbarBudgetInput, toolbar_path_max_chars, truncate_path_tail};
use super::{DIFF_CMD_JUMP_TO_SOURCE, DIFF_CMD_TOGGLE_OPTIONS, DIFF_CMD_TOGGLE_WORD_WRAP};
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens::DIFF_CENTER_COLUMN_WIDTH_PX;
use crate::workbench_app::controller::DiffViewData;
use crate::workbench_app::emit::common::{
    RenderContext, g3_action, icon_button, icon_source_button, key,
};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::G3Command;

/// Compact Diff action toolbar height in logical pixels.
pub(super) const DIFF_COMPACT_TOOLBAR_H_PX: f32 = 28.0;
/// Aligned Diff revision metadata sub-header strip height in logical pixels.
pub(super) const DIFF_SUBHEADER_H_PX: f32 = 24.0;
/// Combined header chrome height (`28px` toolbar + `1px` divider + `24px` sub-header).
const DIFF_SBS_HEADER_TOTAL_H_PX: f32 = DIFF_COMPACT_TOOLBAR_H_PX + 1.0 + DIFF_SUBHEADER_H_PX;

/// Emits the compact `28px` toolbar plus (for Side-by-Side) the `24px` metadata sub-header strip.
///
/// Wraps both strips under `key("kode/diff/toolbar")` so existing toolbar assertions remain valid
/// while keeping the top action bar uncluttered and aligning the sub-header to the `108px` gutter.
pub(super) fn emit_toolbar(writer: &mut SlotWriter, context: &RenderContext<'_>, diff: &DiffViewData) {
    let styles = &context.styles.shell.git_diff;
    let bar = key("kode/diff/toolbar");
    let show_subheader = diff.layout == DiffViewLayout::SideBySide;
    let total_h = if show_subheader {
        DIFF_SBS_HEADER_TOTAL_H_PX
    } else {
        DIFF_COMPACT_TOOLBAR_H_PX
    };
    writer.begin_container(bar, styles.log_center_pane);
    if let Some(ov) = fixed_height(total_h) {
        writer.set_layout_override(ov);
    }
    emit_action_strip(writer, context, diff, bar.child(10));
    if show_subheader {
        writer.begin_container(bar.child(11), styles.diff_divider_h);
        writer.end();
        emit_subheader_strip(writer, context, diff, bar.child(12));
    }
    writer.end();
}

fn emit_action_strip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, styles.diff_toolbar);
    if let Some(ov) = fixed_height(DIFF_COMPACT_TOOLBAR_H_PX) {
        writer.set_layout_override(ov);
    }
    emit_change_nav(writer, context, node.child(1));
    emit_divider(writer, context, node.child(2));
    emit_file_nav(writer, context, diff, node.child(3));
    emit_divider(writer, context, node.child(4));
    emit_view_icons(writer, context, diff, node.child(5));
    writer.begin_container(node.child(6), context.styles.shell.frame.spacer);
    writer.end();
    emit_right_summary_and_actions(writer, context, diff, node.child(7));
    writer.end();
}

fn emit_divider(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.shell.git_diff.diff_divider_v);
    if let Some(ov) = fixed_height(14.0) {
        writer.set_layout_override(ov);
    }
    writer.end();
}

fn emit_change_nav(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, context.styles.shell.frame.topbar_group, |writer| {
        icon_button(
            writer,
            node.child(1),
            styles.diff_icon_btn,
            KodeIcon::ArrowDown,
            context.styles.text.inherit_sm,
            g3_action(context, G3Command::DiffNextHunk),
        );
        icon_button(
            writer,
            node.child(2),
            styles.diff_icon_btn,
            KodeIcon::ArrowUp,
            context.styles.text.inherit_sm,
            g3_action(context, G3Command::DiffPrevHunk),
        );
    });
}

fn emit_file_nav(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let file_label = tr_args("git-diff-files-count", &[("count", ArgValue::Int(diff.file_count.max(1) as i64))]);
    let file_nav_text = if diff.file_count > 1 {
        format!("{}/{}", diff.file_index + 1, diff.file_count)
    } else {
        file_label
    };
    writer.container(node, context.styles.shell.frame.topbar_group, |writer| {
        icon_button(writer, node.child(1), styles.diff_icon_btn, KodeIcon::ArrowLeft, context.styles.text.inherit_sm, g3_action(context, G3Command::DiffPrevFile));
        writer.text_styled(node.child(2), context.styles.text.muted, &file_nav_text);
        icon_button(writer, node.child(3), styles.diff_icon_btn, KodeIcon::ArrowRight, context.styles.text.inherit_sm, g3_action(context, G3Command::DiffNextFile));
    });
}

fn emit_view_icons(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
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
        emit_word_wrap_button(
            writer,
            context,
            node.child(5),
            diff.word_wrap,
            context.routes.command.bind(DIFF_CMD_TOGGLE_WORD_WRAP),
            &tr("git-diff-word-wrap"),
        );
        icon_button(
            writer,
            node.child(6),
            styles.diff_icon_btn,
            KodeIcon::Code,
            context.styles.text.inherit_sm,
            context.routes.command.bind(DIFF_CMD_JUMP_TO_SOURCE),
        );
        let opts_style = if context.shell.diff_options_open {
            styles.diff_icon_btn_active
        } else {
            styles.diff_icon_btn
        };
        writer.begin_container(node.child(7), opts_style);
        writer.on_click(context.routes.command.bind(DIFF_CMD_TOGGLE_OPTIONS));
        writer.a11y(SemanticRole::Button, &tr("git-diff-options-a11y"));
        writer.icon_source(
            node.child(7).child(1),
            KodeIcon::Settings.source(),
            context.styles.text.inherit_sm,
        );
        writer.end();
    });
}

fn emit_right_summary_and_actions(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let diff_count_label = if diff.hunk_count > 0 {
        let current = diff.active_hunk.min(diff.hunk_count - 1) + 1;
        tr_args(
            "git-diff-hunk-indicator",
            &[
                ("current", ArgValue::Int(current as i64)),
                ("total", ArgValue::Int(diff.hunk_count as i64)),
            ],
        )
    } else {
        tr_args(
            "git-diff-differences-count",
            &[("count", ArgValue::Int(0))],
        )
    };
    let idx_lbl = tr("git-diff-side-index");
    let wt_lbl = tr("git-diff-side-worktree");
    let wt_active = diff.left_badge == idx_lbl && diff.right_badge == wt_lbl;
    let idx_active = diff.left_badge == "HEAD" && diff.right_badge == idx_lbl;
    writer.container(node, context.styles.shell.frame.topbar_group, |writer| {
        if !diff.is_commit_diff {
            ghost_link(
                writer, context, key("kode/diff/mode_worktree"), &tr("git-diff-mode-worktree"),
                wt_active, g3_action(context, G3Command::DiffModeIndexVsWorktree),
            );
            ghost_link(
                writer, context, key("kode/diff/mode_index"), &tr("git-diff-mode-index"),
                idx_active, g3_action(context, G3Command::DiffModeHeadVsIndex),
            );
        }
        if diff.allows_stage {
            ghost_link(
                writer, context, key("kode/diff/stage_hunk"), &tr("git-diff-stage-hunk"),
                false, g3_action(context, G3Command::DiffStageActiveHunk),
            );
        }
        if diff.allows_revert {
            let revert_key = if idx_active { "git-diff-unstage-hunk" } else { "git-diff-revert-hunk" };
            ghost_link(
                writer, context, key("kode/diff/revert_hunk"), &tr(revert_key),
                false, g3_action(context, G3Command::DiffRevertActiveHunk),
            );
        }
        emit_selected_line_actions(writer, context, diff, node.child(2));
        if diff.layout != DiffViewLayout::SideBySide {
            emit_non_sbs_path_badge(writer, context, diff, node.child(3));
        }
        let summary_a11y = format!("{diff_count_label} (+{}, -{})", diff.added_lines, diff.removed_lines);
        writer.begin_container(node.child(4), context.styles.shell.frame.topbar_group);
        writer.a11y(SemanticRole::Region, &summary_a11y);
        writer.text_styled(node.child(4).child(1), context.styles.text.dim, &diff_count_label);
        writer.end();
        if !diff.allows_stage && !diff.allows_revert {
            writer.text_styled(node.child(5), context.styles.text.dim, &tr("git-diff-readonly"));
        }
        icon_button(
            writer,
            node.child(6),
            styles.diff_icon_btn,
            KodeIcon::Close,
            context.styles.text.inherit_sm,
            g3_action(context, G3Command::DiffClose),
        );
    });
}

fn emit_selected_line_actions(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    if diff.selected_line_count == 0 {
        return;
    }
    use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
    writer.container(node, context.styles.shell.frame.topbar_group, |writer| {
        if diff.can_stage_lines {
            let lbl = tr_args(
                "git-diff-stage-lines",
                &[("count", ArgValue::Int(diff.selected_line_count as i64))],
            );
            ghost_link(
                writer,
                context,
                key("kode/diff/stage_lines"),
                &lbl,
                true,
                context.routes.commit_e2.bind(CommitE2Msg::DiffStageSelectedLines.encode()),
            );
        }
        if diff.can_unstage_lines {
            let lbl = tr_args(
                "git-diff-unstage-lines",
                &[("count", ArgValue::Int(diff.selected_line_count as i64))],
            );
            ghost_link(
                writer,
                context,
                key("kode/diff/unstage_lines"),
                &lbl,
                false,
                context.routes.commit_e2.bind(CommitE2Msg::DiffUnstageSelectedLines.encode()),
            );
        }
        if diff.can_revert_lines {
            let lbl = tr_args(
                "git-diff-revert-lines",
                &[("count", ArgValue::Int(diff.selected_line_count as i64))],
            );
            ghost_link(
                writer,
                context,
                key("kode/diff/revert_lines"),
                &lbl,
                false,
                context.routes.commit_e2.bind(CommitE2Msg::DiffRevertSelectedLines.encode()),
            );
        }
    });
}

fn emit_non_sbs_path_badge(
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
    writer.container(node, context.styles.shell.frame.topbar_group, |writer| {
        writer.text_styled(node.child(1), context.styles.text.muted, &diff.left_badge);
        writer.text_styled(node.child(2), context.styles.text.dim, &short_path);
    });
}

/// Resolves the secondary label rendered right after `Current:` in the Side-by-Side sub-header.
pub(super) fn subheader_right_detail<'a>(
    diff: &'a DiffViewData,
    short_path: &'a str,
) -> Option<&'a str> {
    if diff.is_commit_diff {
        (!diff.right_badge.is_empty()).then_some(diff.right_badge.as_str())
    } else {
        (!short_path.is_empty()).then_some(short_path)
    }
}

/// Emits the `24px` metadata sub-header aligned with the left pane, `108px` center gutter, and right pane.
fn emit_subheader_strip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let colors = context.shell.theme.colors();
    let (left_eol, right_eol) = detect_line_endings(&diff.rows);
    let max_chars = toolbar_path_max_chars(ToolbarBudgetInput {
        viewport_width: context.viewport.width.0,
        left_visible: context.left_visible,
        right_visible: context.right_visible,
        is_commit_diff: diff.is_commit_diff,
        allows_stage: diff.allows_stage,
        allows_revert: diff.allows_revert,
    });
    let short_path = truncate_path_tail(&diff.path, max_chars);

    writer.begin_container(node, styles.diff_header_row);
    if let Some(ov) = fixed_height(DIFF_SUBHEADER_H_PX) { writer.set_layout_override(ov); }

    // Left pane metadata: [lock] [left_badge] [truncated_path] ... [LF/CRLF].
    writer.begin_container(node.child(1), styles.diff_half_header);
    if let Some(ov) = fixed_height(DIFF_SUBHEADER_H_PX) { writer.set_layout_override(ov); }
    emit_lock_icon(writer, node.child(1).child(1), styles.diff_center_gutter, colors.text_dim);
    writer.text_styled(node.child(1).child(2), context.styles.text.muted, &diff.left_badge);
    writer.container(node.child(1).child(3), styles.diff_path_slot, |writer| {
        writer.text_styled(node.child(1).child(3).child(1), context.styles.text.dim, &short_path);
    });
    writer.text_styled(node.child(1).child(5), context.styles.text.dim, left_eol);
    writer.end();

    // Center `108px` header cell aligned vertically with the dual-line-number gutter below.
    writer.begin_container(node.child(2), styles.diff_center_gutter);
    if let Some(ov) = fixed_width(DIFF_CENTER_COLUMN_WIDTH_PX) { writer.set_layout_override(ov); }
    writer.canvas(
        node.child(2).child(1),
        styles.diff_center_gutter,
        subheader_hairline_commands(DIFF_SUBHEADER_H_PX, colors.divider),
    );
    if let Some(ov) = fixed_box(DIFF_CENTER_COLUMN_WIDTH_PX, DIFF_SUBHEADER_H_PX) { writer.set_layout_override(ov); }
    emit_positioned_checkbox(
        writer,
        context,
        node.child(2).child(2),
        (CHECKBOX_SLOT_X_PX, 1.0),
        false,
        diff.allows_stage.then(|| g3_action(context, G3Command::DiffStageActiveHunk)),
        &tr("git-diff-stage-hunk"),
    );
    writer.end();

    // Right pane metadata: localized "Current:" label + filename or commit hash ... [LF/CRLF].
    writer.begin_container(node.child(3), styles.diff_half_header);
    if let Some(ov) = fixed_height(DIFF_SUBHEADER_H_PX) { writer.set_layout_override(ov); }
    let current_lbl = tr("git-diff-current-label");
    writer.text_styled(node.child(3).child(1), context.styles.text.muted, &current_lbl);
    if let Some(detail) = subheader_right_detail(diff, &short_path) {
        writer.container(node.child(3).child(2), styles.diff_path_slot, |writer| {
            writer.text_styled(node.child(3).child(2).child(1), context.styles.text.dim, detail);
        });
    } else {
        writer.begin_container(node.child(3).child(3), context.styles.shell.frame.spacer);
        writer.end();
    }
    let right_eol_style = if left_eol != right_eol { context.styles.text.git_d } else { context.styles.text.dim };
    writer.text_styled(node.child(3).child(4), right_eol_style, right_eol);
    writer.end();

    writer.end();
}

fn ghost_link(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    active: bool,
    action: BoundAction,
) {
    let text_style = if active {
        context.styles.text.body
    } else {
        context.styles.text.dim
    };
    writer.begin_container(node, context.styles.shell.git_diff.log_parent_link);
    writer.on_click(action);
    writer.a11y(SemanticRole::Button, label);
    writer.text_styled(node.child(1), text_style, label);
    writer.end();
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
