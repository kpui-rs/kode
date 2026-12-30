// @author kongweiguang

//! Right Git Log details pane with simultaneous top/bottom split (NO `Details | Files` tabs!):
//! - Top half (~62%): Changed Files tree with `26px` mini toolbar (`Show Diff`, `Group by Dir`, `Expand/Collapse`, `Options`).
//! - Crisp `1px` horizontal splitter.
//! - Bottom half (~38%): Commit Details (`bold title`, `[12x12 repo square] <hash> Author <name> <<email>>, <YYYY-MM-DD HH:mm>`, ref tags).

mod diffstat;
mod files;
mod files_tree;

use kode_core::i18n::ArgValue;
use kode_git::{CommitDetails, merge_commit_refs};
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use self::files::emit_files_pane;
use super::super::super::common::{RenderContext, spacer};
use super::log_models::VirtualUncommittedRow;
use super::repo_visuals::{emit_filled_tag, emit_repo_square};
use super::graph_icons::{apply_fixed_h, apply_fixed_w};
use super::graph_palette::{
    AMBER_TAG_COLOR, collect_workspace_repo_names, format_full_timestamp,
    repo_badge_color_in_workspace,
};
use super::graph_palette;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::shell_state::{DrawerMode, split_bottom_height};

/// Splits the Git Log details pane height into `(files_top_h, details_bottom_h)`.
///
/// Allocates enough minimum height (`114px`) for the bottom Commit Details pane so a 2-line
/// wrapped subject, author/date metadata line, `In N branches` summary, and ref chip row all
/// fit without bottom clipping at the default bottom dock height.
pub(super) fn split_details_heights(total_h: f32) -> (f32, f32) {
    let clamped_total = total_h.max(140.0);
    let usable_h = (clamped_total - 1.0).max(139.0);
    let bottom_h = (usable_h * 0.50)
        .round()
        .max(114.0)
        .min((usable_h - 48.0).max(48.0));
    let top_h = (usable_h - bottom_h).max(48.0);
    (top_h, bottom_h)
}

/// Emits the simultaneous top Changed Files + bottom Commit Details (min 114px) pane.
pub(super) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let workspace_names = collect_workspace_repo_names(context);
    let repo_name = selected_repo_name(context);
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
        .max(140.0);
    let (top_h, bottom_h) = split_details_heights(total_h);

    let (details, uncommitted, file_count) = if data.virtual_row_selected
        && let Some(row) = data.virtual_uncommitted.as_ref()
    {
        (None, Some(row), row.total_files)
    } else if let Some(d) = data.selected_details.as_ref() {
        (Some(d), None, d.files.len())
    } else {
        (None, None, 0)
    };

    // TOP HALF: Changed Files Tree (or centered empty prompt).
    let top_node = node.child(3);
    writer.begin_container(top_node, styles.log_center_pane);
    apply_fixed_h(writer, top_h);
    emit_files_pane(writer, context, details, uncommitted, file_count, repo_name, &workspace_names, top_node);
    writer.end();

    // Crisp 1px horizontal splitter.
    writer.begin_container(node.child(4), styles.diff_divider_h);
    writer.end();

    // BOTTOM HALF (min 114px): Commit Details (or centered empty prompt).
    let bottom_node = node.child(5);
    writer.begin_container(bottom_node, styles.log_center_pane);
    apply_fixed_h(writer, bottom_h);
    if let Some(d) = details {
        emit_commit_details_content(writer, context, d, repo_name, &workspace_names, bottom_node);
    } else if let Some(u) = uncommitted {
        emit_virtual_details_content(writer, context, u, repo_name, &workspace_names, bottom_node);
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
    workspace_names: &[String],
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
        writer.container(meta, styles.log_author_row, |writer| {
            emit_repo_square(
                writer,
                meta.child(1),
                context.styles.shell.frame.fit_row,
                12.0,
                repo_badge_color_in_workspace(repo_name, workspace_names),
            );
            writer.text_styled(meta.child(3), styles.log_author_email, &summary);
        });
    });
}

fn emit_commit_details_content(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: &CommitDetails,
    repo_name: &str,
    workspace_names: &[String],
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = graph_palette(context);
    let data = &context.view.git_log;
    let scroll = node.child(1);
    writer.container(scroll, styles.log_details_scroll, |writer| {
        let box_node = scroll.child(1);
        writer.container(box_node, styles.log_meta_box, |writer| {
            // Row 1: Bold commit title (`12.5px`, crisp primary text, compact 1-2 line cap).
            let title = super::graph_lanes_ui::truncate_width(&details.subject, 88);
            writer.text_styled(box_node.child(1), styles.log_details_subject, &title);

            // Row 2: SINGLE inline `NoWrap + Ellipsis` metadata line (NO split two-column gap!).
            let meta_row = box_node.child(2);
            writer.container(meta_row, styles.log_author_row, |writer| {
                emit_repo_square(
                    writer,
                    meta_row.child(1),
                    context.styles.shell.frame.fit_row,
                    12.0,
                    repo_badge_color_in_workspace(repo_name, workspace_names),
                );
                let ts = format_full_timestamp(&details.author_date);
                let author_prefix = tr("git-w21-author-prefix");
                let meta_text = if !details.author_email.is_empty() {
                    format!(
                        "{} {author_prefix} {} <{}>, {ts}",
                        details.short_oid, details.author, details.author_email
                    )
                } else {
                    format!("{} {author_prefix} {}, {ts}", details.short_oid, details.author)
                };
                writer.text_styled(meta_row.child(2), styles.log_author_email, &meta_text);
            });

            // Row 3: `In N branches: HEAD, main, origin/main` (localized, ellipsized if many).
            let raw_refs = data
                .commits
                .iter()
                .find(|c| c.oid == details.oid)
                .map(|c| c.refs.as_slice())
                .unwrap_or(&[]);
            let is_head = raw_refs
                .iter()
                .any(|r| r == "HEAD" || r.starts_with("HEAD -> "));
            if let Some(in_branches_line) =
                format_in_branches_summary(&details.containing_branches, is_head)
            {
                writer.text_styled(box_node.child(3), styles.log_author_email, &in_branches_line);
                writer.a11y(SemanticRole::Region, &in_branches_line);
            }

            // Row 4: Deduplicated ref tags row (`HEAD`, `main`, `origin/main` — zero duplicate HEAD).
            let ref_row = box_node.child(4);
            let tags = collect_dedup_detail_tags(raw_refs, data.head_branch.as_deref());
            if !tags.is_empty() {
                writer.container(ref_row, context.styles.shell.frame.fit_row, |writer| {
                    for (idx, (label, is_head)) in tags.iter().enumerate() {
                        let color = if *is_head {
                            AMBER_TAG_COLOR
                        } else {
                            palette.text_muted
                        };
                        emit_ref_tag_chip(
                            writer,
                            context,
                            ref_row.child(idx as u64 + 1),
                            label,
                            color,
                            palette.bg,
                        );
                    }
                });
            }

            let body = details.body.trim();
            if !body.is_empty() {
                writer.text_styled(box_node.child(5), styles.log_details_body, body);
            }

            // Optional clickable parent commit links inside scroll region below tags/body.
            if !details.parents.is_empty() {
                emit_parent_links_row(writer, context, details, box_node.child(6));
            }
        });
    });
}

const MAX_INLINE_CONTAINING_BRANCHES: usize = 5;

/// Formats `In N branches: HEAD, main, origin/main` with clean ellipsis when many branches contain the commit.
fn format_in_branches_summary(branches: &[String], is_head: bool) -> Option<String> {
    let mut normalized: Vec<&str> = Vec::with_capacity(branches.len() + usize::from(is_head));
    if is_head {
        normalized.push("HEAD");
    }
    for branch in branches {
        let trimmed = branch.trim();
        if trimmed.is_empty()
            || trimmed.ends_with("/HEAD")
            || trimmed.starts_with("(HEAD detached")
            || normalized.contains(&trimmed)
        {
            continue;
        }
        normalized.push(trimmed);
    }
    let count = normalized.len();
    if count == 0 {
        return None;
    }
    let list = if count > MAX_INLINE_CONTAINING_BRANCHES {
        let head = normalized[..MAX_INLINE_CONTAINING_BRANCHES].join(", ");
        format!("{head}, \u{2026}")
    } else {
        normalized.join(", ")
    };
    Some(tr_args(
        "git-log-in-branches",
        &[
            ("count", ArgValue::Int(count as i64)),
            ("branches", ArgValue::Str(&list)),
        ],
    ))
}

fn collect_dedup_detail_tags(raw_refs: &[String], head_branch: Option<&str>) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut push_unique = |label: String, is_head: bool| {
        if !label.is_empty() && !out.iter().any(|(existing, _)| existing == &label) {
            out.push((label, is_head));
        }
    };
    let summary = merge_commit_refs(raw_refs, head_branch);
    let has_head = summary.visible.iter().any(|b| b.is_head)
        || raw_refs.iter().any(|r| r == "HEAD" || r.starts_with("HEAD -> "));
    if has_head {
        push_unique("HEAD".to_owned(), true);
    }
    for raw in raw_refs {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed == "HEAD"
            || trimmed.ends_with("/HEAD")
            || trimmed.contains("refs/kode-backup/")
            || trimmed.contains("refs/kode-backups/")
        {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("HEAD -> ") {
            push_unique(rest.trim().to_owned(), false);
        } else if let Some(tag) = trimmed.strip_prefix("tag: ") {
            push_unique(format!("tag:{}", tag.trim()), false);
        } else {
            push_unique(trimmed.to_owned(), false);
        }
    }
    out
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

fn selected_repo_name<'a>(context: &'a RenderContext<'_>) -> &'a str {
    let data = &context.view.git_log;
    if !data.virtual_row_selected
        && let Some(handle) = data.selected_handle
        && let Some(name) = data.commit_repo_names.get(&handle)
    {
        return name.as_str();
    }
    let multi = &context.shell.w6.git_multi;
    if let Some(idx) = multi.log_filter_repo_index.or(multi.active_index)
        && let Some(repo) = multi.repos.get(idx)
    {
        return repo.name.as_str();
    }
    if !data.repo_name.is_empty() {
        return data.repo_name.as_str();
    }
    "kode"
}

#[cfg(test)]
mod tests {
    use super::collect_dedup_detail_tags;

    #[test]
    fn detail_tags_deduplicate_head_and_skip_symbolic_remote_head() {
        let raw = vec![
            "HEAD -> main".to_owned(),
            "origin/main".to_owned(),
            "origin/HEAD".to_owned(),
            "tag: v1.0.0".to_owned(),
        ];
        let tags = collect_dedup_detail_tags(&raw, Some("main"));
        let labels: Vec<&str> = tags.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(labels, vec!["HEAD", "main", "origin/main", "tag:v1.0.0"]);
        assert_eq!(labels.iter().filter(|l| **l == "HEAD").count(), 1);
    }

    #[test]
    fn in_branches_summary_formats_count_dedups_head_and_ellipsizes() {
        assert_eq!(super::format_in_branches_summary(&[], false), None);
        let three = super::format_in_branches_summary(
            &["main".to_owned(), "origin/main".to_owned(), "origin/HEAD".to_owned()],
            true,
        )
        .unwrap_or_default();
        assert!(three.contains("3"), "got {three:?}");
        assert!(three.contains("HEAD, main, origin/main"), "got {three:?}");

        let many: Vec<String> = (1..=7).map(|i| format!("b{i}")).collect();
        let truncated = super::format_in_branches_summary(&many, false).unwrap_or_default();
        assert!(truncated.contains("7"), "got {truncated:?}");
        assert!(truncated.contains('\u{2026}'), "got {truncated:?}");
        assert!(!truncated.contains("b6"), "got {truncated:?}");
    }

    #[test]
    fn details_height_split_fits_wrapped_subject_and_ref_chips() {
        let (top, bottom) = super::split_details_heights(215.0);
        assert!(bottom >= 114.0, "bottom pane too short to fit wrapped subject + chips: {bottom}");
        assert!(top >= 96.0, "top changed files pane too cramped: {top}");
        assert!((top + bottom - 214.0).abs() < 0.01);

        let (min_top, min_bottom) = super::split_details_heights(100.0);
        assert!(min_top >= 48.0);
        assert!(min_bottom >= 48.0);
    }
}
