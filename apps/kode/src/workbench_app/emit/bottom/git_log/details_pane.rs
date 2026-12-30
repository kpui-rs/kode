// @author kongweiguang

//! Right Git Log details pane with simultaneous top/bottom split (NO `Details | Files` tabs!):
//! - Top half (~62%): Changed Files tree with `26px` mini toolbar (`Show Diff`, `Group by Dir`, `Expand/Collapse`, `Options`).
//! - Crisp `1px` horizontal splitter.
//! - Bottom half (~38%): Commit Details (`bold title`, `[12x12 repo square] <hash> Author <name> <<email>>, <YYYY-MM-DD HH:mm>`, ref tags).

mod files;

use kode_core::i18n::ArgValue;
use kode_git::{CommitDetails, merge_commit_refs};
use kpui::prelude::{NodeKey, SlotWriter};

use self::files::emit_files_pane;
use super::super::super::common::{RenderContext, spacer};
use super::log_models::VirtualUncommittedRow;
use super::repo_visuals::{emit_filled_tag, emit_repo_square};
use super::winc_icons::{apply_fixed_h, apply_fixed_w};
use super::winc_palette::{AMBER_TAG_COLOR, format_full_timestamp, repo_badge_color};
use super::winc_palette;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::shell_state::{DrawerMode, split_bottom_height};

/// Emits the simultaneous top Changed Files (~62%) + bottom Commit Details (~38%) pane.
pub(super) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let repo_name = active_repo_name(context);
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

    let total_h = context
        .view
        .pane_heights
        .git_log_px
        .filter(|h| h.is_finite() && *h > 80.0)
        .unwrap_or_else(|| match context.drawer {
            DrawerMode::Hidden => 280.0,
            DrawerMode::Split => split_bottom_height(context.viewport.height.0, context.diff_toolbar) - 31.0,
        })
        .max(120.0);
    let top_h = ((total_h - 1.0) * 0.62).round().max(64.0);
    let bottom_h = (total_h - 1.0 - top_h).max(48.0);

    let (details, uncommitted, file_count) = if data.virtual_row_selected
        && let Some(row) = data.virtual_uncommitted.as_ref()
    {
        (None, Some(row), row.total_files)
    } else if let Some(d) = data.selected_details.as_ref() {
        (Some(d), None, d.files.len())
    } else {
        (None, None, 0)
    };

    // TOP HALF (~62%): Changed Files Tree (or centered empty prompt).
    let top_node = node.child(3);
    writer.begin_container(top_node, styles.log_center_pane);
    apply_fixed_h(writer, top_h);
    emit_files_pane(writer, context, details, uncommitted, file_count, repo_name, top_node);
    writer.end();

    // Crisp 1px horizontal splitter.
    writer.begin_container(node.child(4), styles.diff_divider_h);
    writer.end();

    // BOTTOM HALF (~38%): Commit Details (or centered empty prompt).
    let bottom_node = node.child(5);
    writer.begin_container(bottom_node, styles.log_center_pane);
    apply_fixed_h(writer, bottom_h);
    if let Some(d) = details {
        emit_commit_details_content(writer, context, d, repo_name, bottom_node);
    } else if let Some(u) = uncommitted {
        emit_virtual_details_content(writer, context, u, repo_name, bottom_node);
    } else {
        emit_centered_empty(writer, context, bottom_node, &tr("git-w21-commit-details-empty"));
    }
    writer.end();

    writer.end();
}

fn emit_centered_empty(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
) {
    writer.begin_container(node.child(1), context.styles.shell.frame.spacer);
    writer.end();
    let row = node.child(2);
    writer.container(row, context.styles.shell.frame.fit_row, |writer| {
        spacer(writer, context, row.child(1));
        writer.text_styled(row.child(2), context.styles.text.dim, label);
        spacer(writer, context, row.child(3));
    });
    writer.begin_container(node.child(3), context.styles.shell.frame.spacer);
    writer.end();
}

fn emit_virtual_details_content(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: &VirtualUncommittedRow,
    repo_name: &str,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node.child(1), styles.log_meta_box, |writer| {
        let label = row.summary_label();
        let title = tr_args(
            "git-details-vrow-title",
            &[("label", ArgValue::Str(&label)), ("count", ArgValue::Int(row.total_files as i64))],
        );
        writer.text_styled(node.child(1).child(1), styles.log_details_subject, &title);
        let summary = tr_args(
            "git-details-vrow-summary",
            &[
                ("staged", ArgValue::Int(row.staged_count as i64)),
                ("unstaged", ArgValue::Int(row.unstaged_count as i64)),
                ("untracked", ArgValue::Int(row.untracked_count as i64)),
            ],
        );
        let meta = node.child(1).child(2);
        writer.container(meta, context.styles.shell.frame.fit_row, |writer| {
            emit_repo_square(writer, meta.child(1), context.styles.shell.frame.fit_row, 12.0, repo_badge_color(repo_name));
            let gap = meta.child(2);
            writer.begin_container(gap, context.styles.shell.frame.fit_row);
            apply_fixed_w(writer, 6.0);
            writer.end();
            writer.text_styled(meta.child(3), context.styles.text.muted, &summary);
        });
    });
}

fn emit_commit_details_content(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: &CommitDetails,
    repo_name: &str,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    let data = &context.view.git_log;
    let scroll = node.child(1);
    writer.container(scroll, styles.log_details_scroll, |writer| {
        let box_node = scroll.child(1);
        writer.container(box_node, styles.log_meta_box, |writer| {
            // Bold commit title (`13-14px`, crisp primary text, wraps cleanly).
            writer.text_styled(box_node.child(1), styles.log_details_subject, &details.subject);

            // Metadata row: `[12x12 color square] <short-hash> Author <name> <<email>>, <YYYY-MM-DD HH:mm>`.
            let meta_row = box_node.child(2);
            writer.container(meta_row, styles.log_author_row, |writer| {
                emit_repo_square(
                    writer,
                    meta_row.child(1),
                    context.styles.shell.frame.fit_row,
                    12.0,
                    repo_badge_color(repo_name),
                );
                let gap = meta_row.child(2);
                writer.begin_container(gap, context.styles.shell.frame.fit_row);
                apply_fixed_w(writer, 6.0);
                writer.end();
                let ts = format_full_timestamp(&details.author_date);
                let author_prefix = tr("git-w21-author-prefix");
                let head_line = format!("{} {author_prefix} {}", details.short_oid, details.author);
                writer.text_styled(meta_row.child(3), styles.log_details_body, &head_line);
                if !details.author_email.is_empty() {
                    let email_ts = format!(" <{}>, {ts}", details.author_email);
                    writer.text_styled(meta_row.child(4), styles.log_author_email, &email_ts);
                } else {
                    let only_ts = format!(", {ts}");
                    writer.text_styled(meta_row.child(4), styles.log_author_email, &only_ts);
                }
            });

            // Ref tags row: amber tag for HEAD, clean muted/colored tags for refs.
            let ref_row = box_node.child(3);
            let commit_refs = data
                .commits
                .iter()
                .find(|c| c.oid == details.oid)
                .map(|c| merge_commit_refs(&c.refs, data.head_branch.as_deref()));
            writer.container(ref_row, context.styles.shell.frame.fit_row, |writer| {
                let mut slot_idx = 1_u64;
                let has_head = commit_refs
                    .as_ref()
                    .is_some_and(|s| s.visible.iter().any(|b| b.is_head));
                if has_head {
                    emit_ref_tag_chip(writer, context, ref_row.child(slot_idx), "HEAD", AMBER_TAG_COLOR, palette.bg);
                    slot_idx += 1;
                }
                if let Some(summary) = commit_refs {
                    for badge in &summary.visible {
                        let color = if badge.is_head {
                            AMBER_TAG_COLOR
                        } else {
                            palette.text_muted
                        };
                        emit_ref_tag_chip(writer, context, ref_row.child(slot_idx), &badge.label, color, palette.bg);
                        slot_idx += 1;
                    }
                }
            });

            // Optional clickable parent commit links.
            if !details.parents.is_empty() {
                emit_parent_links_row(writer, context, details, box_node.child(5));
            }

            let body = details.body.trim();
            if !body.is_empty() {
                writer.text_styled(box_node.child(4), styles.log_details_body, body);
            }
        });
    });
}

fn emit_parent_links_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: &CommitDetails,
    parent_row: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(parent_row, context.styles.shell.frame.fit_row, |writer| {
        let lbl = tr("git-details-parent");
        writer.text_styled(parent_row.child(1), context.styles.text.dim, &lbl);
        for (idx, parent) in details.parents.iter().take(4).enumerate() {
            let link = parent_row.child(10 + idx as u64);
            let short: String = parent.as_str().chars().take(7).collect();
            writer.begin_container(link, styles.log_parent_link);
            writer.on_click(context.routes.git_log_select_parent.bind(idx as u64));
            writer.text_styled(
                link.child(1),
                if idx == details.selected_parent_index {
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

fn emit_ref_tag_chip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    tag_color: kpui::types::Color,
    cutout_bg: kpui::types::Color,
) {
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        emit_filled_tag(
            writer,
            node.child(1),
            context.styles.shell.frame.fit_row,
            tag_color,
            cutout_bg,
        );
        writer.text_styled(node.child(2), context.styles.text.muted, label);
        let pad = node.child(3);
        writer.begin_container(pad, context.styles.shell.frame.fit_row);
        apply_fixed_w(writer, 10.0);
        writer.end();
    });
}

fn active_repo_name<'a>(context: &'a RenderContext<'_>) -> &'a str {
    let multi = &context.shell.w6.git_multi;
    if let Some(idx) = multi.log_filter_repo_index.or(multi.active_index)
        && let Some(repo) = multi.repos.get(idx)
    {
        return repo.name.as_str();
    }
    if !context.view.git_log.repo_name.is_empty() {
        return context.view.git_log.repo_name.as_str();
    }
    "kode"
}
