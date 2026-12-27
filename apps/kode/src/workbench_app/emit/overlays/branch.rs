// @author kongweiguang

//! Topbar Branch Picker Popover (`300..360px`, unlimited virtualized list, fuzzy ranking,
//! `Alt` -> `Pull --rebase`, five primary actions, and tracked branch badges).

use kode_git::BranchEntry;
use kpui::prelude::{
    IconId, LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter,
};

use crate::icons::KodeIcon;

use super::super::common::{RenderContext, command_action, spacer, text_button};
use super::super::scrollbar::{self, ScrollbarThumb};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;
use kode_core::i18n::ArgValue;

#[cfg(test)]
pub(crate) use crate::workbench_app::chrome::tokens::BRANCH_PICKER_RADIUS_PX;
use crate::workbench_app::chrome::tokens::{BRANCH_ROW_HEIGHT_PX, spacing};
#[cfg(test)]
pub(crate) use crate::workbench_app::chrome::tokens::BRANCH_PICKER_MAX_HEIGHT_PX;
#[cfg(test)]
pub(crate) const BRANCH_PICKER_MIN_WIDTH_PX: f32 = 300.0;
#[cfg(test)]
pub(crate) const BRANCH_PICKER_MAX_WIDTH_PX: f32 = 360.0;
const BRANCH_SCROLLBAR_GUTTER_PX: f32 = 10.0;
#[derive(Clone, Copy)]
enum ScrollbarGutter { Hidden, Visible }

// Pure ranking, viewport slicing, and popup-scroll geometry shared with the branch action layer.
pub(crate) use super::branch_actions::{
    BRANCH_LIST_WIDTH_PX, branch_list_height, branch_visible_rows, branch_virtual_slice,
    clamp_branch_popup_scroll, create_branch_fallback_label, filter_and_rank_branches,
};
#[cfg(test)]
pub(crate) use super::branch_actions::{
    create_branch_fallback_label_for_names, pull_action_label, rank_branch_ref_indices,
};

/// Applies a fixed width (and optional fixed height) override to the last emitted node.
fn apply_list_bounds(writer: &mut SlotWriter, width_px: f32, height_px: Option<f32>) {
    let flags = if height_px.is_some() {
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H
    } else {
        LayoutOverrideFlags::FIXED_W
    };
    let height = height_px.unwrap_or(0.0);
    if let Ok(over) = LayoutOverride::new_checked(width_px, height, 0.0, 0.0, flags) {
        writer.set_layout_override(over);
    }
}

/// Applies a fixed-height override to the last emitted node for stable virtual row pitch.
fn apply_row_height(writer: &mut SlotWriter, height_px: f32) {
    if let Ok(over) = LayoutOverride::new_checked(
        0.0,
        height_px,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(over);
    }
}

/// One virtualized row in the unified Local/Remote branch list.
enum BranchRow<'a> {
    Header(&'static str),
    Entry { branch: &'a BranchEntry, is_local: bool },
}

/// Builds the flat virtual row sequence including collapsible Local/Remote section headers.
fn build_branch_rows<'a>(
    local: &'a [&'a BranchEntry],
    remote: &'a [&'a BranchEntry],
) -> Vec<BranchRow<'a>> {
    let mut rows = Vec::with_capacity(local.len() + remote.len() + 2);
    if !local.is_empty() {
        rows.push(BranchRow::Header("git-branch-section-local"));
        rows.extend(local.iter().map(|branch| BranchRow::Entry {
            branch,
            is_local: true,
        }));
    }
    if !remote.is_empty() {
        rows.push(BranchRow::Header("git-branch-section-remote"));
        rows.extend(remote.iter().map(|branch| BranchRow::Entry {
            branch,
            is_local: false,
        }));
    }
    rows
}

/// Emits the complete interactive Branch popup inside the shared popup menu surface.
pub(super) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    emit_filter_input(writer, context, menu.child(1));
    emit_quick_actions(writer, context, menu.child(2));
    emit_new_branch_section(writer, context, menu.child(20));
    emit_branch_list(writer, context, menu.child(40));
}

/// Emits the clickable branch filter input box.
fn emit_filter_input(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let a11y_lbl = tr("git-branch-filter-a11y");
    let placeholder = tr("git-branch-filter-placeholder");
    writer.begin_container(node, context.styles.shell.dock.input);
    writer.on_click(command_action(context, Command::FocusBranchFilter));
    writer.a11y(SemanticRole::TextBox, &a11y_lbl);
    writer.icon(node.child(1), IconId::Search, context.styles.text.muted);
    if context.shell.branch_filter.is_empty() {
        writer.text_styled(node.child(2), context.styles.text.dim, &placeholder);
    } else {
        writer.text_styled(
            node.child(2),
            context.styles.text.body,
            &context.shell.branch_filter,
        );
    }
    writer.end();
}

/// Emits the IDEA-style vertical Git actions and filters them with the branch search query.
fn emit_quick_actions(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let actions = [
        (
            KodeIcon::GitPull,
            "git-branch-action-update",
            "Ctrl+T",
            Command::UpdateProject,
            false,
        ),
        (
            KodeIcon::GitCommit,
            "git-branch-action-commit",
            "Ctrl+K",
            Command::OpenCommit,
            false,
        ),
        (
            KodeIcon::GitPush,
            "git-branch-action-push",
            "Ctrl+Shift+K",
            Command::PushCurrentBranch,
            false,
        ),
        (
            KodeIcon::Plus,
            "git-branch-action-new",
            "Ctrl+Alt+N",
            Command::ToggleNewBranchInput,
            true,
        ),
        (
            KodeIcon::GitCommit,
            "git-branch-action-log",
            "Alt+9",
            Command::OpenGitLog,
            false,
        ),
    ];
    let mut emitted = 0_u64;
    for (index, (icon, label_key, shortcut, command, separator_before)) in
        actions.into_iter().enumerate()
    {
        let label = if index == 0 && context.shell.w6.branch_alt_held {
            tr("git-branch-pull-rebase")
        } else {
            tr(label_key)
        };
        if !branch_action_matches(&context.shell.branch_filter, &label, shortcut) {
            continue;
        }
        let row = node.child(index as u64 + 1);
        if separator_before && emitted > 0 {
            emit_separator(writer, context, row.child(10));
        }
        writer.begin_container(row, context.styles.shell.controls.menu_item);
        writer.on_click(command_action(context, command));
        writer.a11y(SemanticRole::MenuItem, &label);
        writer.icon_source(row.child(1), icon.source(), context.styles.text.muted);
        writer.text_styled(row.child(2), context.styles.text.body, &label);
        spacer(writer, context, row.child(3));
        writer.text_static(row.child(4), context.styles.text.dim, shortcut);
        writer.end();
        emitted = emitted.saturating_add(1);
    }
}

/// Matches action labels and shortcut hints against the live branch search text.
fn branch_action_matches(query: &str, label: &str, shortcut: &str) -> bool {
    let needle = query.trim().to_lowercase();
    needle.is_empty()
        || label.to_lowercase().contains(&needle)
        || shortcut.to_lowercase().contains(&needle)
}

/// Emits the shared one-pixel divider used between Git action groups and branch sections.
fn emit_separator(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.shell.controls.menu_separator);
    writer.end();
}

/// Emits the inline new-branch creation form when expanded (no duplicate trigger row).
fn emit_new_branch_section(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    if !context.shell.new_branch_open {
        return;
    }
    let form = node.child(2);
    let placeholder = tr("git-branch-name-placeholder");
    let checkout_lbl = tr("git-branch-checkout-after");
    let create_lbl = tr("git-branch-create");
    let cancel_lbl = tr("git-commit-cancel");
    writer.container(form, context.styles.shell.dock.commit_footer, |writer| {
        if let Some((_, short_oid)) = context.shell.w6.pending_branch_base.as_ref() {
            let base_label = tr_args(
                "git-branch-base-commit",
                &[("short", ArgValue::Str(short_oid))],
            );
            writer.text_styled(form.child(10), context.styles.text.accent, &base_label);
        }
        writer.begin_container(form.child(1), context.styles.shell.dock.input);
        writer.on_click(command_action(context, Command::Noop));
        if context.shell.new_branch_name.is_empty() {
            writer.text_styled(form.child(2), context.styles.text.dim, &placeholder);
        } else {
            writer.text_styled(
                form.child(2),
                context.styles.text.body,
                &context.shell.new_branch_name,
            );
        }
        writer.end();

        writer.begin_container(form.child(3), context.styles.shell.frame.topbar_group);
        writer.on_click(command_action(context, Command::ToggleNewBranchCheckout));
        writer.a11y(SemanticRole::CheckBox, &checkout_lbl);
        let glyph = if context.shell.new_branch_checkout {
            "☑"
        } else {
            "☐"
        };
        writer.text_static(form.child(4), context.styles.text.accent, glyph);
        writer.text_styled(form.child(5), context.styles.text.body, &checkout_lbl);
        writer.end();

        if let Some(error) = &context.shell.new_branch_error {
            writer.text_styled(form.child(6), context.styles.text.error, error);
        }

        writer.container(
            form.child(7),
            context.styles.shell.frame.fit_row,
            |writer| {
                text_button(
                    writer,
                    form.child(8),
                    context.styles.shell.controls.button_for(&create_lbl, true),
                    &create_lbl,
                    context.styles.text.white,
                    command_action(context, Command::ConfirmNewBranch),
                );
                text_button(
                    writer,
                    form.child(9),
                    context.styles.shell.controls.button_for(&cancel_lbl, false),
                    &cancel_lbl,
                    context.styles.text.body,
                    command_action(context, Command::CancelNewBranch),
                );
            },
        );
    });
}

/// Emits fuzzy-ranked Local/Remote sections driven strictly by `branch_popup_scroll`.
fn emit_branch_list(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    // The legacy pager route stays registered for older keyboard handlers, but the popup never
    // renders arrow pager controls; wheel input drives `branch_popup_scroll` directly.
    let _legacy_pager_route = context.routes.extra_w9.branch_scroll_page;
    let query = context.shell.branch_filter.trim();
    let local = filter_and_rank_branches(context.view.branches.local(), query);
    let remote = filter_and_rank_branches(context.view.branches.remote(), query);
    if !local.is_empty() || !remote.is_empty() {
        emit_separator(writer, context, node.child(0));
    }
    let fallback = create_branch_fallback_label(
        context.view.branches.local(),
        context.view.branches.remote(),
        query,
    );
    let rows = build_branch_rows(&local, &remote);
    let total = rows.len();
    if total > 0 {
        let visible_rows =
            branch_visible_rows(context.viewport.height.0, context.shell.new_branch_open);
        let offset = clamp_branch_popup_scroll(
            total,
            visible_rows,
            context.shell.w6.branch_popup_scroll,
        );
        let window = branch_virtual_slice(total, offset, visible_rows);
        let overflow = total > visible_rows;
        let gutter = if overflow { ScrollbarGutter::Visible } else { ScrollbarGutter::Hidden };
        let list_node = node.child(10);
        writer.begin_container(list_node, context.styles.shell.controls.project_text);
        apply_list_bounds(
            writer,
            BRANCH_LIST_WIDTH_PX,
            overflow.then(|| branch_list_height(visible_rows)),
        );
        for absolute_index in window {
            let row_key = list_node.child(100 + absolute_index as u64);
            match &rows[absolute_index] {
                BranchRow::Header(label_key) => {
                    emit_section_header(writer, context, row_key, &tr(label_key), gutter);
                }
                BranchRow::Entry { branch, is_local } => {
                    emit_branch_row(writer, context, row_key, branch, *is_local, gutter);
                }
            }
        }
        if overflow {
            let track_height = branch_list_height(visible_rows);
            if let Some(thumb) =
                scrollbar::compute_thumb(offset, visible_rows, total, track_height)
            {
                emit_branch_scrollbar(
                    writer,
                    context,
                    list_node,
                    thumb,
                    track_height,
                );
            }
        }
        writer.end();
    }
    if let Some(fallback) = fallback {
        let fb_node = node.child(50_000);
        writer.begin_container(fb_node, context.styles.shell.controls.menu_item);
        writer.on_click(command_action(context, Command::ToggleNewBranchInput));
        writer.icon(fb_node.child(1), IconId::Plus, context.styles.text.accent);
        writer.text_styled(fb_node.child(2), context.styles.text.accent, &fallback);
        writer.end();
    } else if local.is_empty() && remote.is_empty() {
        let empty = tr("git-branch-empty");
        writer.text_styled(node.child(60_000), context.styles.text.dim, &empty);
    }
}

/// Emits the slim proportional overlay scrollbar anchored to the branch list right edge.
fn emit_branch_scrollbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    list_node: NodeKey,
    thumb: ScrollbarThumb,
    track_height_px: f32,
) {
    let track_x =
        (BRANCH_LIST_WIDTH_PX - scrollbar::SCROLLBAR_TRACK_WIDTH_PX).max(0.0);
    scrollbar::emit_overlay_scrollbar(
        writer,
        &context.styles.scrollbar,
        list_node.child(900_000),
        thumb,
        track_x,
        track_height_px,
    );
}

/// Emits one IDEA section header row with a disclosure chevron and muted label.
fn emit_section_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    label: &str,
    gutter: ScrollbarGutter,
) {
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    apply_row_height(writer, BRANCH_ROW_HEIGHT_PX);
    writer.a11y(SemanticRole::ListItem, label);
    writer.icon(row.child(1), IconId::ChevronDown, context.styles.text.muted);
    writer.text_styled(row.child(2), context.styles.text.dim, label);
    emit_scrollbar_gutter(writer, context, row, gutter);
    writer.end();
}

/// Reserves a 10px right gutter beside the 6px overlay scrollbar thumb when overflowing.
fn emit_scrollbar_gutter(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    gutter: ScrollbarGutter,
) {
    if matches!(gutter, ScrollbarGutter::Hidden) {
        return;
    }
    let trailing_w = (BRANCH_SCROLLBAR_GUTTER_PX - spacing().s8().0).max(0.0);
    writer.begin_container(row.child(30), context.styles.shell.frame.spacer);
    if let Ok(over) = LayoutOverride::new_checked(
        trailing_w,
        0.0,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W,
    ) {
        writer.set_layout_override(over);
    }
    writer.end();
}

/// Emits one branch row with a current tag, upstream tracking, sync counts, and local actions.
fn emit_branch_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    branch: &BranchEntry,
    is_local: bool,
    gutter: ScrollbarGutter,
) {
    let ref_id = context.intern(branch.full_ref());
    let name_style = if branch.is_current() {
        context.styles.text.accent
    } else if branch.occupied_by_other_worktree() {
        context.styles.text.dim
    } else {
        context.styles.text.body
    };
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    apply_row_height(writer, BRANCH_ROW_HEIGHT_PX);
    if !branch.is_current() {
        writer.on_click(context.routes.checkout_branch.bind(ref_id));
    }
    writer.a11y(SemanticRole::ListItem, branch.name());
    let has_sync = branch.ahead() > 0 || branch.behind() > 0;
    let has_upstream = branch.upstream().is_some();
    let has_worktree = branch.occupied_by_other_worktree();
    let show_local_ops = is_local && !branch.is_current() && !has_worktree;
    let max_name_chars = if show_local_ops || (has_sync && has_worktree) {
        14
    } else if has_sync || has_upstream || has_worktree {
        20
    } else {
        30
    };
    let display_name = truncate_branch_name(branch.name(), max_name_chars);
    let marker = if branch.is_current() {
        KodeIcon::Tag
    } else {
        KodeIcon::GitBranch
    };
    writer.icon_source(row.child(1), marker.source(), name_style);
    writer.text_styled(row.child(2), name_style, &display_name);
    if has_upstream || has_sync || has_worktree || show_local_ops {
        spacer(writer, context, row.child(3));
    }
    if let Some(upstream) = branch.upstream() {
        writer.text_styled(row.child(4), context.styles.text.dim, upstream);
    }
    if has_sync {
        let sync = format!("↑{} ↓{}", branch.ahead(), branch.behind());
        writer.text_styled(row.child(5), context.styles.text.muted, &sync);
    }
    if has_worktree {
        writer.text_static(row.child(6), context.styles.text.warn, "WT");
    }
    if show_local_ops {
        super::branch_actions::emit_local_branch_ops(writer, context, row, branch, ref_id);
    }
    emit_scrollbar_gutter(writer, context, row, gutter);
    writer.end();
}

/// Formats a detached `HEAD` label via Fluent with a 7-character short OID.
#[cfg(test)]
fn format_detached_head(oid: &str) -> String {
    let short = oid.get(..7).unwrap_or(oid);
    tr_args("git-branch-detached-at", &[("short", ArgValue::Str(short))])
}

/// Truncates a long branch name cleanly at Unicode character boundaries to prevent badge overlap.
fn truncate_branch_name(name: &str, max_chars: usize) -> String {
    if name.chars().count() <= max_chars {
        return name.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = name.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
#[path = "branch_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "branch/popup_tests.rs"]
mod popup_tests;
