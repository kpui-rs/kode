// @author kongweiguang

//! 1:1 Winc right Git Log details pane (fixed top -> bottom order):
//! Header (`Commit [short_oid + copy]`) -> Subject -> Body -> Ref badges -> Author avatar+name+email
//! -> Local timestamp + relative -> Aligned Parents/Children/Branches -> `1px` separator
//! -> changed-files section -> `30px` shortcut hints bar.

mod files;

use std::time::{SystemTime, UNIX_EPOCH};

use kode_core::i18n::ArgValue;
use kode_git::{CommitDetails, merge_commit_refs};
use kpui::prelude::{NodeKey, SlotWriter};

use self::files::emit_files_section;
use super::super::super::common::{RenderContext, g3_action, spacer};
use super::graph_lanes_ui::truncate_width;
use super::graph_pane::emit_winc_ref_badges;
use super::log_models::VirtualUncommittedRow;
use super::winc_icons::{apply_fixed_h, apply_fixed_w, emit_author_avatar};
use super::winc_palette::relative_time_hint;
use super::{DETAILS_FOOTER_HEIGHT_PX, LOG_HEADER_HEIGHT_PX, winc_palette};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::GitDetailsTab;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::G3Command;

const META_MAX_COLS: usize = 46;
const LABEL_COL_W_PX: f32 = 72.0;

/// Emits Winc's exact top-to-bottom details pane with fixed header and `30px` footer hints.
pub(super) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    writer.begin_container(node, styles.log_details_pane);
    if let Some(w10) = context.w10 {
        let panes = crate::workbench_app::layout_prefs::GitPaneVisibility {
            refs_visible: !context.shell.git_tree_collapsed,
            details_visible: true,
        };
        let w = w10
            .layout_prefs
            .effective_git_details_width(context.viewport.width.0, panes)
            .max(300.0);
        if let Some(ov) = crate::workbench_app::input::splitters::layout_override_fixed_w(w) {
            writer.set_layout_override(ov);
        }
    }

    if data.virtual_row_selected
        && let Some(uncommitted) = data.virtual_uncommitted.as_ref()
    {
        emit_details_header(writer, context, None, true, uncommitted.total_files, node.child(1));
        writer.begin_container(node.child(2), styles.diff_divider_h);
        writer.end();
        emit_details_scroll_body(writer, context, None, Some(uncommitted), uncommitted.total_files, node);
        emit_details_footer(writer, context, node.child(6));
        writer.end();
        return;
    }

    let Some(details) = &data.selected_details else {
        emit_details_header(writer, context, None, false, 0, node.child(1));
        writer.begin_container(node.child(2), styles.diff_divider_h);
        writer.end();
        let empty_wrap = node.child(3);
        writer.begin_container(empty_wrap, context.styles.shell.frame.spacer);
        writer.end();
        let center_row = node.child(4);
        writer.container(center_row, context.styles.shell.frame.fit_row, |writer| {
            spacer(writer, context, center_row.child(1));
            writer.text_styled(
                center_row.child(2),
                context.styles.text.dim,
                &tr("git-details-empty"),
            );
            spacer(writer, context, center_row.child(3));
        });
        writer.begin_container(node.child(5), context.styles.shell.frame.spacer);
        writer.end();
        writer.end();
        return;
    };

    emit_details_header(writer, context, Some(details), false, details.files.len(), node.child(1));
    writer.begin_container(node.child(2), styles.diff_divider_h);
    writer.end();
    emit_details_scroll_body(writer, context, Some(details), None, details.files.len(), node);
    emit_details_footer(writer, context, node.child(6));
    writer.end();
}

/// Emits either the pinned `Files` view or the scrollable combined `Details` view.
fn emit_details_scroll_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: Option<&CommitDetails>,
    uncommitted: Option<&VirtualUncommittedRow>,
    file_count: usize,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let show_files_only = context.view.git_log.details_tab == GitDetailsTab::Files;
    writer.container(node.child(8), styles.log_details_scroll, |writer| {
        if !show_files_only {
            if let Some(d) = details {
                emit_metadata_top(writer, context, d, node.child(3));
            } else if let Some(u) = uncommitted {
                emit_virtual_uncommitted_top(writer, context, u, node.child(3));
            }
            writer.begin_container(node.child(4), styles.diff_divider_h);
            writer.end();
        }
        emit_files_section(writer, context, details, file_count, node.child(5));
    });
}

/// Emits the aligned `36px` details header with `Details | Files (N)` tabs and commit hash pill.
fn emit_details_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: Option<&CommitDetails>,
    is_virtual: bool,
    file_count: usize,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, styles.log_filter_bar);
    apply_fixed_h(writer, LOG_HEADER_HEIGHT_PX);
    if !is_virtual && details.is_none() {
        writer.end();
        return;
    }
    let active_tab = context.view.git_log.details_tab;
    let details_lbl = tr("git-details-tab-details");
    let files_lbl = tr_args(
        "git-details-tab-files",
        &[("count", ArgValue::Int(file_count as i64))],
    );
    emit_details_tab_button(
        writer,
        context,
        node.child(10),
        &details_lbl,
        active_tab == GitDetailsTab::Details,
        G3Command::GitLogDetailsTabDetails,
    );
    emit_details_tab_button(
        writer,
        context,
        node.child(11),
        &files_lbl,
        active_tab == GitDetailsTab::Files,
        G3Command::GitLogDetailsTabFiles,
    );
    spacer(writer, context, node.child(3));
    if let Some(details) = details {
        let pill = node.child(2);
        writer.begin_container(pill, styles.log_chip);
        apply_fixed_h(writer, 22.0);
        if let (Some(menu_route), Some(handle)) = (
            context.routes.git_log_w9.open_commit_menu,
            context.view.git_log.selected_handle,
        ) {
            writer.on_click(menu_route.bind(handle.raw()));
        }
        writer.a11y(kpui::prelude::SemanticRole::Button, &tr("git-details-copy-hash-a11y"));
        writer.text_styled(pill.child(1), context.styles.text.accent, &details.short_oid);
        writer.icon_source(
            pill.child(2),
            KodeIcon::Copy.source(),
            context.styles.text.dim,
        );
        writer.end();
    }
    writer.end();
}

/// Emits one header mode tab using the shared `theme.accent` bottom underline style.
fn emit_details_tab_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    active: bool,
    command: G3Command,
) {
    let styles = &context.styles.shell.git_diff;
    let style = if active {
        styles.log_header_tab_active
    } else {
        styles.log_header_tab
    };
    let fg = if active {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    writer.begin_container(node, style);
    apply_fixed_h(writer, LOG_HEADER_HEIGHT_PX);
    writer.on_click(g3_action(context, command));
    writer.a11y(kpui::prelude::SemanticRole::Tab, label);
    writer.text_styled(node.child(1), fg, label);
    writer.end();
}

/// Emits Virtual Row 0 (uncommitted changes) summary metadata.
fn emit_virtual_uncommitted_top(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: &VirtualUncommittedRow,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, styles.log_meta_box, |writer| {
        let label = row.summary_label();
        let title = tr_args(
            "git-details-vrow-title",
            &[
                ("label", ArgValue::Str(&label)),
                ("count", ArgValue::Int(row.total_files as i64)),
            ],
        );
        writer.text_styled(node.child(1), styles.log_details_subject, &title);
        let summary = tr_args(
            "git-details-vrow-summary",
            &[
                ("staged", ArgValue::Int(row.staged_count as i64)),
                ("unstaged", ArgValue::Int(row.unstaged_count as i64)),
                ("untracked", ArgValue::Int(row.untracked_count as i64)),
            ],
        );
        writer.text_styled(node.child(2), styles.log_details_body, &summary);
        if row.conflict_count > 0 {
            let conflict = tr_args(
                "git-details-vrow-conflicts",
                &[("count", ArgValue::Int(row.conflict_count as i64))],
            );
            writer.text_styled(node.child(3), context.styles.text.error, &conflict);
        }
    });
}

/// Emits Subject -> Body -> Ref badges -> Author avatar+name+email -> Timestamp+relative ->
/// Aligned Parents / Children / Branches metadata grid.
fn emit_metadata_top(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: &CommitDetails,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    let data = &context.view.git_log;
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let children = find_child_oids(data, details);
    writer.container(node, styles.log_meta_box, |writer| {
        writer.text_styled(node.child(1), styles.log_details_subject, &details.subject);
        let body = details.body.trim();
        if !body.is_empty() {
            let compact = compact_commit_body(body);
            writer.text_styled(node.child(2), styles.log_details_body, &compact);
        }
        let commit_refs = data
            .commits
            .iter()
            .find(|c| c.oid == details.oid)
            .map(|c| merge_commit_refs(&c.refs, data.head_branch.as_deref()));
        if let Some(summary) = commit_refs
            && !summary.visible.is_empty()
        {
            emit_winc_ref_badges(writer, context, &summary.visible, &palette, node.child(3));
        }
        let author_row = node.child(4);
        writer.container(author_row, styles.log_author_row, |writer| {
            emit_author_avatar(
                writer,
                author_row.child(1),
                context.styles.shell.frame.fit_row,
                &details.author,
                &details.author_email,
                &palette,
            );
            let gap = author_row.child(2);
            writer.begin_container(gap, context.styles.shell.frame.fit_row);
            apply_fixed_w(writer, 6.0);
            writer.end();
            writer.text_styled(author_row.child(3), context.styles.text.body, &details.author);
            if !details.author_email.is_empty() {
                let email = format!(" {}", details.author_email);
                writer.text_styled(author_row.child(4), styles.log_author_email, &email);
            }
        });
        let time_row = node.child(5);
        writer.container(time_row, context.styles.shell.frame.fit_row, |writer| {
            let date_shown = details
                .author_date
                .get(0..16)
                .unwrap_or(&details.author_date);
            writer.text_styled(time_row.child(1), context.styles.text.muted, date_shown);
            if let Some(rel) = relative_time_hint(&details.author_date, now_secs) {
                let rel_text = format!("  {rel}");
                writer.text_styled(time_row.child(2), context.styles.text.dim, &rel_text);
            }
        });
        if !details.parents.is_empty() {
            emit_aligned_parent_row(writer, context, details, node.child(6));
        }
        if !children.is_empty() {
            emit_aligned_children_row(writer, context, &children, node.child(7));
        }
        if !details.containing_branches.is_empty() {
            emit_aligned_branches_row(writer, context, &details.containing_branches, node.child(8));
        }
    });
}

fn find_child_oids(
    data: &crate::workbench_app::controller::GitLogViewData,
    details: &CommitDetails,
) -> Vec<String> {
    data.commits
        .iter()
        .filter(|c| c.parents.iter().any(|p| p == &details.oid))
        .take(4)
        .map(|c| c.short_oid.clone())
        .collect()
}

fn emit_aligned_label(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey, text: &str) {
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, LABEL_COL_W_PX);
    writer.text_styled(node.child(1), context.styles.text.dim, text);
    writer.end();
}

fn emit_aligned_parent_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: &CommitDetails,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let label = if details.parents.len() > 1 {
        tr_args(
            "git-details-parents-count",
            &[("count", ArgValue::Int(details.parents.len() as i64))],
        )
    } else {
        tr("git-details-parent")
    };
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        emit_aligned_label(writer, context, node.child(1), &label);
        for (index, parent) in details.parents.iter().take(4).enumerate() {
            let link = node.child(10 + index as u64);
            let active = index == details.selected_parent_index;
            let short: String = parent.as_str().chars().take(7).collect();
            writer.begin_container(link, styles.log_parent_link);
            writer.on_click(context.routes.git_log_select_parent.bind(index as u64));
            writer.text_styled(
                link.child(1),
                if active {
                    context.styles.text.accent
                } else {
                    context.styles.text.muted
                },
                &short,
            );
            writer.end();
        }
    });
}

fn emit_aligned_children_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    children: &[String],
    node: NodeKey,
) {
    let label = if children.len() > 1 {
        tr_args(
            "git-details-children-count",
            &[("count", ArgValue::Int(children.len() as i64))],
        )
    } else {
        tr("git-details-child")
    };
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        emit_aligned_label(writer, context, node.child(1), &label);
        let joined = children.join("  ");
        writer.text_styled(node.child(2), context.styles.text.accent, &joined);
    });
}

fn emit_aligned_branches_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    branches: &[String],
    node: NodeKey,
) {
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        emit_aligned_label(writer, context, node.child(1), &tr("git-details-branches"));
        let shown: Vec<&str> = branches.iter().take(4).map(String::as_str).collect();
        let mut text = shown.join("  ");
        if branches.len() > 4 {
            text.push_str(&format!("  +{}", branches.len() - 4));
        }
        let clipped = truncate_width(&text, 34);
        writer.text_styled(node.child(2), context.styles.text.muted, &clipped);
    });
}

/// Emits Winc's pinned `24px` bottom shortcut-hints footer bar with concise non-clipping copy.
fn emit_details_footer(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, styles.log_center_pane);
    apply_fixed_h(writer, DETAILS_FOOTER_HEIGHT_PX);
    writer.begin_container(node.child(1), styles.diff_divider_h);
    writer.end();
    let bar = node.child(2);
    writer.begin_container(bar, styles.log_details_footer);
    let hints = [
        (tr("git-details-hint-click"), tr("git-details-hint-diff")),
        (tr("git-details-hint-rclick"), tr("git-details-hint-menu")),
        (tr("git-details-hint-tab"), tr("git-details-hint-files")),
    ];
    for (idx, (keycap, action)) in hints.into_iter().enumerate() {
        let base = 10 + idx as u64 * 4;
        let cap = bar.child(base);
        writer.container(cap, styles.log_ref_pill_overflow, |writer| {
            writer.text_styled(cap.child(1), context.styles.text.muted, &keycap);
        });
        writer.text_styled(bar.child(base + 1), context.styles.text.dim, &action);
    }
    spacer(writer, context, bar.child(99));
    writer.end();
    writer.end();
}

fn compact_commit_body(raw: &str) -> String {
    let mut lines = raw.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.next().unwrap_or_default();
    let second = lines.next();
    let has_more = lines.next().is_some();
    let combined = match second {
        Some(line) => format!("{first} {line}"),
        None => first.to_owned(),
    };
    let max_cols = META_MAX_COLS * 2;
    if has_more && combined.chars().count() < max_cols {
        format!("{}\u{2026}", truncate_width(&combined, max_cols.saturating_sub(1)))
    } else {
        truncate_width(&combined, max_cols)
    }
}
