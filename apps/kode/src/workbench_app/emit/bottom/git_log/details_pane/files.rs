// @author kongweiguang

//! Winc changed-files section inside the Git Log details pane (`26px` rows,
//! `"N file(s) changed +A −D"`, `[Expand/Collapse][List/Tree]`, `6x6 r=1.5` diffstat blocks).

use kode_git::{CommitDetails, CommitFileTreeNode};
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::super::common::{RenderContext, g3_action, icon_source_button, spacer};
use super::super::winc_icons::{
    apply_fixed_h, apply_fixed_size, apply_fixed_w, emit_winc_diffstat_blocks,
};
use super::super::winc_palette::format_removed;
use super::super::{LOG_FILE_ROW_HEIGHT_PX, winc_palette};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::i18n::{tr, tr_count};
use crate::workbench_app::messages::G3Command;

const MAX_VISIBLE_DETAIL_ROWS: usize = GitLogController::MAX_VISIBLE_DETAIL_ROWS;
const FILES_HEADER_HEIGHT_PX: f32 = 22.0;

/// Emits Winc's `"N file(s) changed  +A −D"` header, `[Expand/Collapse][List/Tree]` buttons,
/// and `26px` status-colored changed-file rows with `6x6 r=1.5` diffstat blocks.
pub(super) fn emit_files_section(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: Option<&CommitDetails>,
    file_count: usize,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let (total_added, total_removed) = details.map_or((0_u64, 0_u64), |d| {
        d.files
            .iter()
            .fold((0_u64, 0_u64), |(a, r), f| (a + f.added, r + f.removed))
    });
    let has_dirs = data.file_nodes.iter().any(|n| n.is_dir);
    let any_open = data.file_nodes.iter().any(|n| n.is_dir && !n.collapsed);
    writer.container(node, styles.log_files_box, |writer| {
        emit_files_header(
            writer,
            context,
            FilesHeaderState {
                has_stats: details.is_some(),
                file_count,
                total_added,
                total_removed,
                tree_mode: data.tree_mode,
                has_dirs,
                any_open,
            },
            node.child(1),
        );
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
            emit_files_pager(writer, context, start, end, data.file_nodes.len(), node.child(21));
        }
    });
}

struct FilesHeaderState {
    has_stats: bool,
    file_count: usize,
    total_added: u64,
    total_removed: u64,
    tree_mode: bool,
    has_dirs: bool,
    any_open: bool,
}

fn emit_files_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: FilesHeaderState,
    hdr: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(hdr, styles.log_filter_bar);
    apply_fixed_h(writer, FILES_HEADER_HEIGHT_PX);
    let count_lbl = tr_count("git-details-files-changed", state.file_count as i64);
    writer.text_styled(hdr.child(1), context.styles.text.muted, &count_lbl);
    if state.has_stats {
        let add_lbl = format!("  +{}", state.total_added);
        let del_lbl = format!(" {}", format_removed(state.total_removed));
        writer.text_styled(hdr.child(2), context.styles.text.git_a, &add_lbl);
        writer.text_styled(hdr.child(3), context.styles.text.git_d, &del_lbl);
    }
    spacer(writer, context, hdr.child(4));
    if state.tree_mode && state.has_dirs {
        let (fold_icon, fold_cmd) = if state.any_open {
            (KodeIcon::CollapseAll.source(), G3Command::GitLogCollapseAll)
        } else {
            (KodeIcon::ExpandAll.source(), G3Command::GitLogExpandAll)
        };
        icon_source_button(
            writer,
            hdr.child(5),
            styles.diff_icon_btn,
            fold_icon,
            context.styles.text.muted,
            g3_action(context, fold_cmd),
        );
    }
    let mode_icon = if state.tree_mode {
        KodeIcon::ListFlat.source()
    } else {
        KodeIcon::GroupByDir.source()
    };
    icon_source_button(
        writer,
        hdr.child(6),
        styles.diff_icon_btn,
        mode_icon,
        context.styles.text.muted,
        g3_action(context, G3Command::GitLogToggleTreeFlat),
    );
    writer.end();
}

fn emit_files_pager(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    start: usize,
    end: usize,
    total: usize,
    footer: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(footer, styles.diff_fold_bar, |writer| {
        if start > 0 {
            let prev = footer.child(1);
            writer.begin_container(prev, styles.diff_badge);
            writer.on_click(g3_action(context, G3Command::GitLogDetailsScrollUp));
            writer.text_styled(
                prev.child(1),
                context.styles.text.accent,
                &tr("git-log-prev-page"),
            );
            writer.end();
        }
        let range = format!("{}-{}/{total}", start + 1, end);
        writer.text_styled(footer.child(2), context.styles.text.dim, &range);
        if end < total {
            let next = footer.child(3);
            writer.begin_container(next, styles.diff_badge);
            writer.on_click(g3_action(context, G3Command::GitLogDetailsScrollDown));
            writer.text_styled(
                next.child(1),
                context.styles.text.accent,
                &tr("git-log-next-page"),
            );
            writer.end();
        }
    });
}

/// Emits one Winc `26px` changed-file row colored by Git status (NO boxed `A`/`M`/`D` badge!),
/// with Unicode `−` diffstat counts, `"binary"` label, and `6x6 r=1.5` blocks.
fn emit_file_tree_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: Option<&CommitDetails>,
    item: &CommitFileTreeNode,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    let is_virtual = context.view.git_log.virtual_row_selected;
    writer.begin_container(node, styles.log_row);
    apply_fixed_h(writer, LOG_FILE_ROW_HEIGHT_PX);
    bind_file_row_click(writer, context, details, item, is_virtual);
    let a11y_role = if item.is_dir {
        SemanticRole::ListItem
    } else {
        SemanticRole::Button
    };
    writer.a11y(a11y_role, &item.path);
    let depth = item.depth.min(5);
    if depth > 0 {
        let pad = node.child(1);
        writer.begin_container(pad, context.styles.shell.frame.fit_row);
        apply_fixed_w(writer, depth as f32 * 14.0);
        writer.end();
    }
    if item.is_dir {
        emit_dir_row_contents(writer, context, item, depth, node);
        writer.end();
        return;
    }
    writer.icon_source(
        node.child(2),
        KodeIcon::File.source(),
        context.styles.text.muted,
    );
    apply_fixed_size(writer, 15.0, 15.0);
    let name_style = match item.status.as_str() {
        "A" | "?" => context.styles.text.git_a,
        "D" => context.styles.text.git_d,
        "!" => context.styles.text.error,
        _ => context.styles.text.git_m,
    };
    let is_binary = details
        .and_then(|d| d.files.iter().find(|f| f.path == item.path))
        .is_some_and(|f| f.binary);
    let label = truncate_path_tail_cols(&item.label, 28_usize.saturating_sub(depth * 2).max(12));
    writer.text_styled(node.child(4), name_style, &label);
    if !is_virtual {
        spacer(writer, context, node.child(5));
        if is_binary {
            writer.text_styled(node.child(6), context.styles.text.dim, &tr("git-details-binary"));
        } else {
            writer.text_styled(node.child(6), context.styles.text.git_a, &format!("+{}", item.added));
            writer.text_styled(node.child(7), context.styles.text.git_d, &format_removed(item.removed));
            emit_winc_diffstat_blocks(
                writer,
                node.child(8),
                context.styles.shell.frame.fit_row,
                item.bars,
                &palette,
            );
        }
    }
    writer.end();
}

fn bind_file_row_click(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: Option<&CommitDetails>,
    item: &CommitFileTreeNode,
    is_virtual: bool,
) {
    if item.is_dir {
        let dir_id = context.intern(&item.path);
        writer.on_click(context.routes.git_log_toggle_dir.bind(dir_id));
    } else if is_virtual {
        if let Some(uncommitted) = context.view.git_log.virtual_uncommitted.as_ref()
            && let Some(file_idx) = uncommitted.files.iter().position(|f| f.path == item.path)
        {
            let packed =
                ((file_idx as u64) & 0xFFFF_FFFF) | ((uncommitted.repo_gen & 0xFFFF_FFFF) << 32); // TOKEN-ALLOW: 32-bit index/gen bitmask
            writer.on_click(context.routes.git_log_open_file.bind(packed));
        }
    } else if let Some(details) = details
        && let Some(file_idx) = details.files.iter().position(|f| f.path == item.path)
    {
        writer.on_click(context.routes.git_log_open_file.bind(file_idx as u64));
    }
}

fn emit_dir_row_contents(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    item: &CommitFileTreeNode,
    depth: usize,
    node: NodeKey,
) {
    let chev = if item.collapsed {
        KodeIcon::ChevronRight
    } else {
        KodeIcon::ChevronDown
    };
    writer.icon_source(node.child(2), chev.source(), context.styles.text.dim);
    let folder = if item.collapsed {
        KodeIcon::Folder
    } else {
        KodeIcon::FolderOpen
    };
    writer.icon_source(node.child(3), folder.source(), context.styles.text.muted);
    let label = truncate_path_tail_cols(&item.label, 30_usize.saturating_sub(depth * 2).max(12));
    writer.text_styled(node.child(4), context.styles.text.body, &label);
}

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
    format!("\u{2026}{tail}")
}
