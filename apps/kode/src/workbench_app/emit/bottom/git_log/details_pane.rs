// @author kongweiguang

//! Right Git Log pane: stacked non-overlapping metadata on top and collapsible file tree below.

use kode_core::i18n::ArgValue;
use kode_git::{CommitDetails, CommitFileTreeNode, DiffstatBlock};
use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, g3_action, icon_source_button, spacer};
use super::graph_lanes_ui::truncate_width;
use super::log_models::VirtualUncommittedRow;
use crate::icons::KodeIcon;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::G3Command;

const MAX_VISIBLE_DETAIL_ROWS: usize = GitLogController::MAX_VISIBLE_DETAIL_ROWS;
const META_MAX_COLS: usize = 44;
const PARENTS_PER_ROW: usize = 3;
const MAX_DISPLAYED_PARENTS: usize = 6;
/// Compact header height for the changed-files strip so more file rows fit at 1280x820.
const FILES_HEADER_HEIGHT_PX: f32 = 22.0;
/// Compact row height for changed-file entries so the 3rd+ rows stay unclipped at 1280x820.
const FILE_ROW_HEIGHT_PX: f32 = 20.0;

/// Applies a fixed logical height override to the most recently opened slot.
fn apply_fixed_height(writer: &mut SlotWriter, height_px: f32) {
    if let Ok(ov) = LayoutOverride::new_checked(
        0.0,
        height_px,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
}

/// Emits metadata (or Virtual Row 0 uncommitted summary) on top and changed-file tree on bottom.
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
            .effective_git_details_width(context.viewport.width.0, panes);
        if let Some(ov) = crate::workbench_app::input::splitters::layout_override_fixed_w(w) {
            writer.set_layout_override(ov);
        }
    }
    if data.virtual_row_selected
        && let Some(uncommitted) = data.virtual_uncommitted.as_ref()
    {
        emit_files_bottom(
            writer,
            context,
            None,
            uncommitted.total_files,
            node.child(4),
        );
        writer.begin_container(node.child(3), styles.diff_divider_h);
        writer.end();
        emit_virtual_uncommitted_top(writer, context, uncommitted, node.child(2));
        writer.end();
        return;
    }
    let Some(details) = &data.selected_details else {
        let empty = tr("git-details-empty");
        writer.text_styled(node.child(1), context.styles.text.dim, &empty);
        writer.end();
        return;
    };
    emit_files_bottom(
        writer,
        context,
        Some(details),
        details.files.len(),
        node.child(4),
    );
    writer.begin_container(node.child(3), styles.diff_divider_h);
    writer.end();
    emit_metadata_top(writer, context, details, node.child(2));
    writer.end();
}

/// Emits Virtual Row 0 (uncommitted changes) summary header with live bucket counts and `repo_gen`.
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
        writer.text_styled(node.child(1), context.styles.text.title, &title);
        let summary = tr_args(
            "git-details-vrow-summary",
            &[
                ("staged", ArgValue::Int(row.staged_count as i64)),
                ("unstaged", ArgValue::Int(row.unstaged_count as i64)),
                ("untracked", ArgValue::Int(row.untracked_count as i64)),
            ],
        );
        writer.text_styled(node.child(2), context.styles.text.muted, &summary);
        if row.conflict_count > 0 {
            let conflict = tr_args(
                "git-details-vrow-conflicts",
                &[("count", ArgValue::Int(row.conflict_count as i64))],
            );
            writer.text_styled(node.child(3), context.styles.text.error, &conflict);
        }
        let gen_label = tr_args(
            "git-details-vrow-gen",
            &[("gen", ArgValue::Int(row.repo_gen as i64))],
        );
        writer.text_styled(node.child(4), context.styles.text.dim, &gen_label);
    });
}

/// Emits full commit identity and message text before parents, branch labels, and changed files.
fn emit_metadata_top(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: &CommitDetails,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, styles.log_meta_box, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, &details.subject);
        let body = details.body.trim();
        if !body.is_empty() {
            let compact = compact_commit_body(body);
            writer.text_styled(node.child(2), context.styles.text.muted, &compact);
        }
        let date_short = details
            .author_date
            .split_whitespace()
            .next()
            .unwrap_or(&details.author_date);
        let short_hash = tr_args(
            "git-details-hash",
            &[("short", ArgValue::Str(&details.short_oid))],
        );
        let meta_line = truncate_width(
            &format!("{short_hash} · {} · {date_short}", details.author),
            META_MAX_COLS,
        );
        writer.text_styled(node.child(3), context.styles.text.dim, &meta_line);
        if !details.parents.is_empty() {
            emit_parent_links_inline(writer, context, details, node.child(6));
        }
        if !details.containing_branches.is_empty() {
            emit_branch_badges_wrapped(
                writer,
                context,
                &details.containing_branches,
                node.child(7),
            );
        }
    });
}

/// Emits subtle inline parent links (no filled blue box) inside one compact details row.
fn emit_parent_links_inline(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: &CommitDetails,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let label = if details.parents.len() > 1 {
        tr_args(
            "git-details-parents-many",
            &[("count", ArgValue::Int(details.parents.len() as i64))],
        )
    } else {
        tr("git-details-parents-one")
    };
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        writer.text_styled(node.child(1), context.styles.text.dim, &label);
        let shown = details.parents.len().min(MAX_DISPLAYED_PARENTS);
        let overflow = details.parents.len().saturating_sub(shown);
        for (row_idx, chunk) in details.parents[..shown].chunks(PARENTS_PER_ROW).enumerate() {
            let row_node = node.child(10 + row_idx as u64);
            writer.container(row_node, context.styles.shell.frame.fit_row, |writer| {
                for (offset, parent) in chunk.iter().enumerate() {
                    let index = row_idx * PARENTS_PER_ROW + offset;
                    let link = row_node.child(index as u64 + 1);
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
                if overflow > 0 && row_idx == (shown.saturating_sub(1) / PARENTS_PER_ROW) {
                    let more = format!("+{overflow}");
                    writer.text_styled(row_node.child(99), context.styles.text.dim, &more);
                }
            });
        }
    });
}

/// Renders containing branch labels cleanly on their own row separated from parent chips.
fn emit_branch_badges_wrapped(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    branches: &[String],
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let shown = branches.len().min(3);
    let overflow = branches.len().saturating_sub(shown);
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        for (idx, branch) in branches[..shown].iter().enumerate() {
            let chip = node.child(idx as u64 + 1);
            let short = truncate_width(branch, 24);
            writer.container(chip, styles.log_chip, |writer| {
                writer.text_styled(chip.child(1), context.styles.text.accent, &short);
            });
        }
        if overflow > 0 {
            let more = format!("+{overflow}");
            writer.text_styled(node.child(9), context.styles.text.dim, &more);
        }
    });
}

/// Emits the tree/flat header toggle and collapsible changed-file rows.
fn emit_files_bottom(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: Option<&CommitDetails>,
    file_count: usize,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    writer.container(node, styles.log_files_box, |writer| {
        writer.begin_container(node.child(1), styles.log_filter_bar);
        apply_fixed_height(writer, FILES_HEADER_HEIGHT_PX);
        let header = tr_args(
            "git-details-files-changed",
            &[("count", ArgValue::Int(file_count as i64))],
        );
        writer.text_styled(node.child(1).child(1), context.styles.text.muted, &header);
        spacer(writer, context, node.child(1).child(2));
        let mode_icon = if data.tree_mode {
            KodeIcon::GroupByDir.source()
        } else {
            KodeIcon::ListFlat.source()
        };
        icon_source_button(
            writer,
            node.child(1).child(3),
            styles.diff_icon_btn,
            mode_icon,
            context.styles.text.muted,
            g3_action(context, G3Command::GitLogToggleTreeFlat),
        );
        writer.end();
        let start = data
            .details_scroll_offset
            .min(data.file_nodes.len().saturating_sub(1));
        for (offset, item) in data
            .file_nodes
            .iter()
            .skip(start)
            .take(MAX_VISIBLE_DETAIL_ROWS)
            .enumerate()
        {
            let row_node = node.child(100 + (start + offset) as u64);
            emit_file_tree_row(writer, context, details, item, row_node);
        }
        let end = (start + MAX_VISIBLE_DETAIL_ROWS).min(data.file_nodes.len());
        if start > 0 || end < data.file_nodes.len() {
            let footer = node.child(21);
            writer.container(footer, styles.diff_fold_bar, |writer| {
                if start > 0 {
                    let prev = footer.child(1);
                    writer.begin_container(prev, styles.diff_badge);
                    writer.on_click(g3_action(context, G3Command::GitLogDetailsScrollUp));
                    let prev_lbl = tr("git-log-prev-page");
                    writer.text_styled(prev.child(1), context.styles.text.accent, &prev_lbl);
                    writer.end();
                }
                let range = format!("{}-{}/{}", start + 1, end, data.file_nodes.len());
                writer.text_styled(footer.child(2), context.styles.text.dim, &range);
                if end < data.file_nodes.len() {
                    let next = footer.child(3);
                    writer.begin_container(next, styles.diff_badge);
                    writer.on_click(g3_action(context, G3Command::GitLogDetailsScrollDown));
                    let next_lbl = tr("git-log-next-page");
                    writer.text_styled(next.child(1), context.styles.text.accent, &next_lbl);
                    writer.end();
                }
            });
        }
    });
}

fn emit_file_tree_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: Option<&CommitDetails>,
    item: &CommitFileTreeNode,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let is_virtual = context.view.git_log.virtual_row_selected;
    writer.begin_container(node, styles.log_row);
    apply_fixed_height(writer, FILE_ROW_HEIGHT_PX);
    if item.is_dir {
        let dir_id = context.intern(&item.path);
        writer.on_click(context.routes.git_log_toggle_dir.bind(dir_id));
    } else if is_virtual {
        if let Some(uncommitted) = context.view.git_log.virtual_uncommitted.as_ref()
            && let Some(file_idx) = uncommitted.files.iter().position(|f| f.path == item.path)
        {
            let packed =
                ((file_idx as u64) & 0xFFFF_FFFF) | ((uncommitted.repo_gen & 0xFFFF_FFFF) << 32); // TOKEN-ALLOW: 32-bit index/gen bitmask, not a color
            writer.on_click(context.routes.git_log_open_file.bind(packed));
        }
    } else if let Some(details) = details
        && let Some(file_idx) = details.files.iter().position(|f| f.path == item.path)
    {
        writer.on_click(context.routes.git_log_open_file.bind(file_idx as u64));
    }
    let depth = item.depth.min(5);
    let indent = "  ".repeat(depth);
    if !indent.is_empty() {
        writer.text_styled(node.child(1), context.styles.text.dim, &indent);
    }
    let icon = if item.is_dir {
        if item.collapsed {
            KodeIcon::Folder
        } else {
            KodeIcon::FolderOpen
        }
    } else {
        KodeIcon::File
    };
    writer.icon_source(node.child(2), icon.source(), context.styles.text.muted);
    if !item.is_dir && !item.status.is_empty() {
        let st_style = match item.status.as_str() {
            "A" | "?" => context.styles.text.git_a,
            "D" => context.styles.text.git_d,
            "!" => context.styles.text.error,
            _ => context.styles.text.git_m,
        };
        writer.container(node.child(3), styles.log_status_badge, |writer| {
            writer.text_styled(node.child(3).child(1), st_style, &item.status);
        });
    }
    let show_stat = !item.is_dir && !is_virtual;
    let add_text = format!("+{}", item.added);
    let del_text = format!("-{}", item.removed);
    let label = if item.is_dir || is_virtual {
        let cols = 30_usize.saturating_sub(depth * 2).max(12);
        truncate_path_tail_cols(&item.label, cols)
    } else {
        let stat_cols = add_text.len() + del_text.len() + 6;
        let cols = 30_usize
            .saturating_sub(depth * 2)
            .saturating_sub(stat_cols)
            .max(10);
        truncate_path_tail_cols(&item.label, cols)
    };
    writer.text_styled(node.child(4), context.styles.text.body, &label);
    if show_stat {
        spacer(writer, context, node.child(5));
        writer.text_styled(node.child(6), context.styles.text.git_a, &add_text);
        writer.text_styled(node.child(7), context.styles.text.git_d, &del_text);
        emit_diffstat_bars(writer, context, item.bars, node.child(8));
    }
    writer.end();
}

/// Condenses multi-line commit bodies to at most two compact lines so the file list keeps height.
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
        format!("{}…", truncate_width(&combined, max_cols.saturating_sub(1)))
    } else {
        truncate_width(&combined, max_cols)
    }
}

/// Truncates long directory chains or flat paths from the left while preserving the trailing segment.
fn truncate_path_tail_cols(text: &str, max_cols: usize) -> String {
    let total: usize = text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
    if total <= max_cols || max_cols <= 1 {
        return text.to_owned();
    }
    let limit = max_cols.saturating_sub(1);
    let mut used = 0_usize;
    let mut kept: Vec<char> = Vec::new();
    for ch in text.chars().rev() {
        let w = if ch.is_ascii() { 1 } else { 2 };
        if used + w > limit {
            break;
        }
        kept.push(ch);
        used += w;
    }
    kept.reverse();
    let tail: String = kept.into_iter().collect();
    format!("…{tail}")
}

/// Emits the 5-block proportional diffstat bar strictly beside changed file rows.
fn emit_diffstat_bars(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    bars: [DiffstatBlock; 5],
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        for (idx, block) in bars.iter().enumerate() {
            let block_style = match block {
                DiffstatBlock::Added => styles.log_stat_add,
                DiffstatBlock::Deleted => styles.log_stat_del,
                DiffstatBlock::Empty => styles.log_stat_empty,
            };
            writer.begin_container(node.child(idx as u64 + 1), block_style);
            writer.end();
        }
    });
}
