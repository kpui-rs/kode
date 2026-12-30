// @author kongweiguang

//! Top half of the right Git Log pane: `26px` mini toolbar (`Show Diff`, `Group by Dir`,
//! `Expand/Collapse All`, `Options`), `[12x12 color square] <repo>  N files`, and directory tree.

use kode_core::i18n::ArgValue;
use kode_git::{CommitDetails, CommitFileTreeNode};
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::super::common::{RenderContext, command_action, g3_action, spacer};
use super::super::log_models::VirtualUncommittedRow;
use super::super::repo_visuals::{CompactGlyph, emit_compact_glyph, emit_repo_square};
use super::super::winc_icons::{apply_fixed_h, apply_fixed_size, apply_fixed_w};
use super::super::winc_palette::repo_badge_color_in_workspace;
use super::super::{LOG_FILE_ROW_HEIGHT_PX, LOG_MINI_TOOLBAR_HEIGHT_PX, winc_palette};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::{Command, G3Command};

const MAX_VISIBLE_DETAIL_ROWS: usize = GitLogController::MAX_VISIBLE_DETAIL_ROWS;

/// Emits the top Changed Files toolbar + repo header + hierarchical tree (or empty state).
#[allow(clippy::too_many_arguments, reason = "Direct emitter helper forwarding pane state")]
pub(super) fn emit_files_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    details: Option<&CommitDetails>,
    uncommitted: Option<&VirtualUncommittedRow>,
    file_count: usize,
    repo_name: &str,
    workspace_names: &[String],
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let has_dirs = data.file_nodes.iter().any(|n| n.is_dir);
    let any_open = data.file_nodes.iter().any(|n| n.is_dir && !n.collapsed);
    let has_selection = details.is_some() || uncommitted.is_some();

    let is_virtual = data.virtual_row_selected;
    emit_files_mini_toolbar(
        writer,
        context,
        FilesToolbarState {
            can_show_diff: has_selection && file_count > 0,
            show_diff_payload: show_diff_payload(is_virtual, uncommitted),
            tree_mode: data.tree_mode,
            any_open: has_dirs && any_open,
        },
        node.child(1),
    );
    writer.begin_container(node.child(2), styles.diff_divider_h);
    writer.end();

    if !has_selection {
        writer.begin_container(node.child(3), context.styles.shell.frame.spacer);
        writer.end();
        let center = node.child(4);
        writer.container(center, context.styles.shell.frame.fit_row, |writer| {
            spacer(writer, context, center.child(1));
            writer.text_styled(
                center.child(2),
                context.styles.text.dim,
                &tr("git-w21-select-commit-changes"),
            );
            spacer(writer, context, center.child(3));
        });
        writer.begin_container(node.child(5), context.styles.shell.frame.spacer);
        writer.end();
        return;
    }

    let scroll = node.child(6);
    writer.container(scroll, styles.log_details_scroll, |writer| {
        let list = scroll.child(1);
        writer.container(list, styles.log_files_box, |writer| {
            // Root repo summary header: `[12x12 color square] <repo>  N files`.
            let repo_hdr = list.child(1);
            writer.begin_container(repo_hdr, styles.log_row);
            apply_fixed_h(writer, LOG_FILE_ROW_HEIGHT_PX);
            emit_repo_square(
                writer,
                repo_hdr.child(1),
                context.styles.shell.frame.fit_row,
                12.0,
                repo_badge_color_in_workspace(repo_name, workspace_names),
            );
            writer.text_styled(repo_hdr.child(2), context.styles.text.title, repo_name);
            let count_txt = tr_args(
                "git-w21-files-count",
                &[("count", ArgValue::Int(file_count as i64))],
            );
            writer.text_styled(repo_hdr.child(3), context.styles.text.dim, &count_txt);
            writer.end();

            let display_nodes = compact_and_order_file_rows(&data.file_nodes, data.tree_mode);
            let start = data
                .details_scroll_offset
                .min(display_nodes.len().saturating_sub(1));
            for (offset, item) in display_nodes
                .iter()
                .skip(start)
                .take(MAX_VISIBLE_DETAIL_ROWS)
                .enumerate()
            {
                let row_node = list.child(100 + (start + offset) as u64);
                emit_file_tree_row(writer, context, details, item, row_node);
            }
            let end = (start + MAX_VISIBLE_DETAIL_ROWS).min(display_nodes.len());
            if start > 0 || end < display_nodes.len() {
                emit_files_pager(writer, context, start, end, display_nodes.len(), list.child(21));
            }
        });
    });
}

struct FilesToolbarState {
    can_show_diff: bool,
    show_diff_payload: u64,
    tree_mode: bool,
    any_open: bool,
}

fn show_diff_payload(is_virtual: bool, uncommitted: Option<&VirtualUncommittedRow>) -> u64 {
    if is_virtual && let Some(row) = uncommitted {
        (row.repo_gen & 0xFFFF_FFFF) << 32 // TOKEN-ALLOW: 32-bit gen mask
    } else {
        0
    }
}

struct MiniBtnProps<'a> {
    glyph: CompactGlyph,
    tooltip: &'a str,
    active: bool,
    enabled: bool,
    ink: kpui::types::Color,
}

fn emit_files_mini_toolbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: FilesToolbarState,
    bar: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    writer.begin_container(bar, styles.log_filter_bar);
    apply_fixed_h(writer, LOG_MINI_TOOLBAR_HEIGHT_PX);

    let show_diff_action = if state.can_show_diff {
        context.routes.git_log_open_file.bind(state.show_diff_payload)
    } else {
        command_action(context, Command::Noop)
    };
    mini_btn(
        writer,
        context,
        bar.child(1),
        MiniBtnProps {
            glyph: CompactGlyph::ShowDiff,
            tooltip: &tr("git-w21-show-diff"),
            active: false,
            enabled: state.can_show_diff,
            ink: palette.text_muted,
        },
        show_diff_action,
    );
    mini_btn(
        writer,
        context,
        bar.child(2),
        MiniBtnProps {
            glyph: CompactGlyph::GroupByDir { active: state.tree_mode },
            tooltip: &tr("git-w21-group-by-dir"),
            active: state.tree_mode,
            enabled: true,
            ink: if state.tree_mode { palette.text } else { palette.text_muted },
        },
        g3_action(context, G3Command::GitLogToggleTreeFlat),
    );
    let fold_cmd = if state.any_open {
        G3Command::GitLogCollapseAll
    } else {
        G3Command::GitLogExpandAll
    };
    mini_btn(
        writer,
        context,
        bar.child(3),
        MiniBtnProps {
            glyph: CompactGlyph::ExpandCollapse,
            tooltip: &tr("git-w21-expand-collapse-all"),
            active: false,
            enabled: state.tree_mode,
            ink: palette.text_muted,
        },
        g3_action(context, fold_cmd),
    );
    mini_btn(
        writer,
        context,
        bar.child(4),
        MiniBtnProps {
            glyph: CompactGlyph::Settings,
            tooltip: &tr("git-w21-rail-settings"),
            active: context.shell.git_options_open,
            enabled: true,
            ink: palette.text_muted,
        },
        g3_action(context, G3Command::GitLogToggleOptions),
    );
    spacer(writer, context, bar.child(5));
    writer.end();
}

fn mini_btn(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: MiniBtnProps<'_>,
    action: kpui::prelude::BoundAction,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, if props.active { styles.diff_icon_btn_active } else { styles.diff_icon_btn });
    apply_fixed_size(writer, 22.0, 22.0);
    writer.a11y(SemanticRole::Button, props.tooltip);
    writer.on_click(action);
    let color = if props.enabled { props.ink } else { kpui::kit::with_alpha(props.ink, 0.45) };
    emit_compact_glyph(writer, node.child(1), context.styles.shell.frame.fit_row, props.glyph, color);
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
            writer.text_styled(prev.child(1), context.styles.text.accent, &tr("git-log-prev-page"));
            writer.end();
        }
        let range = format!("{}-{}/{total}", start + 1, end);
        writer.text_styled(footer.child(2), context.styles.text.dim, &range);
        if end < total {
            let next = footer.child(3);
            writer.begin_container(next, styles.diff_badge);
            writer.on_click(g3_action(context, G3Command::GitLogDetailsScrollDown));
            writer.text_styled(next.child(1), context.styles.text.accent, &tr("git-log-next-page"));
            writer.end();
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
    apply_fixed_h(writer, LOG_FILE_ROW_HEIGHT_PX);
    bind_file_row_click(writer, context, details, item, is_virtual);
    writer.a11y(
        if item.is_dir { SemanticRole::ListItem } else { SemanticRole::Button },
        &item.path,
    );
    let depth = item.depth.min(5) + 1;
    let pad = node.child(1);
    writer.begin_container(pad, context.styles.shell.frame.fit_row);
    apply_fixed_w(writer, depth as f32 * 14.0);
    writer.end();
    if item.is_dir {
        let chev = if item.collapsed { KodeIcon::ChevronRight } else { KodeIcon::ChevronDown };
        writer.icon_source(node.child(2), chev.source(), context.styles.text.dim);
        let folder = if item.collapsed { KodeIcon::Folder } else { KodeIcon::FolderOpen };
        writer.icon_source(node.child(3), folder.source(), context.styles.text.muted);
        let label = truncate_path_tail_cols(&item.label, 30_usize.saturating_sub(depth * 2).max(12));
        writer.text_styled(node.child(4), context.styles.text.body, &label);
        writer.end();
        return;
    }
    writer.icon_source(node.child(2), KodeIcon::File.source(), context.styles.text.muted);
    apply_fixed_size(writer, 14.0, 14.0);
    let name_style = match item.status.as_str() {
        "A" | "?" => context.styles.text.git_a,
        "D" => context.styles.text.git_d,
        "!" => context.styles.text.error,
        _ => context.styles.text.git_m,
    };
    let label = truncate_path_tail_cols(&item.label, 34_usize.saturating_sub(depth * 2).max(14));
    writer.text_styled(node.child(4), name_style, &label);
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
            let packed = ((file_idx as u64) & 0xFFFF_FFFF)
                | ((uncommitted.repo_gen & 0xFFFF_FFFF) << 32); // TOKEN-ALLOW: 32-bit index/gen bitmask
            writer.on_click(context.routes.git_log_open_file.bind(packed));
        }
    } else if let Some(details) = details
        && let Some(file_idx) = details.files.iter().position(|f| f.path == item.path)
    {
        writer.on_click(context.routes.git_log_open_file.bind(file_idx as u64));
    }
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

struct TreeBucket {
    node: CommitFileTreeNode,
    dirs: Vec<Self>,
    files: Vec<CommitFileTreeNode>,
}

/// Compacts single-child directory chains and lists direct files before nested subdirectories
/// so actual changed files stay visible at default dock height.
fn compact_and_order_file_rows(nodes: &[CommitFileTreeNode], tree_mode: bool) -> Vec<CommitFileTreeNode> {
    if !tree_mode || nodes.is_empty() {
        return nodes.to_vec();
    }
    let mut roots: Vec<TreeBucket> = Vec::new();
    let mut root_files: Vec<CommitFileTreeNode> = Vec::new();
    let mut stack: Vec<TreeBucket> = Vec::new();

    let flush_to = |depth: usize, stack: &mut Vec<TreeBucket>, roots: &mut Vec<TreeBucket>| {
        while stack.len() > depth {
            if let Some(done) = stack.pop() {
                if let Some(parent) = stack.last_mut() {
                    parent.dirs.push(done);
                } else {
                    roots.push(done);
                }
            }
        }
    };

    for item in nodes {
        flush_to(item.depth, &mut stack, &mut roots);
        if item.is_dir {
            stack.push(TreeBucket { node: item.clone(), dirs: Vec::new(), files: Vec::new() });
        } else if let Some(parent) = stack.last_mut() {
            parent.files.push(item.clone());
        } else {
            root_files.push(item.clone());
        }
    }
    flush_to(0, &mut stack, &mut roots);

    let mut out = Vec::with_capacity(nodes.len());
    for mut file in root_files {
        file.depth = 0;
        out.push(file);
    }
    for dir in roots {
        flatten_compacted_bucket(dir, 0, &mut out);
    }
    out
}

fn flatten_compacted_bucket(mut bucket: TreeBucket, depth: usize, out: &mut Vec<CommitFileTreeNode>) {
    let mut label = bucket.node.label.clone();
    while !bucket.node.collapsed && bucket.files.is_empty() && bucket.dirs.len() == 1 {
        let Some(child) = bucket.dirs.pop() else {
            break;
        };
        label.push('/');
        label.push_str(&child.node.label);
        bucket = child;
    }
    let mut dir_row = bucket.node;
    dir_row.label = label;
    dir_row.depth = depth;
    let collapsed = dir_row.collapsed;
    out.push(dir_row);
    if collapsed {
        return;
    }
    for mut file in bucket.files {
        file.depth = depth + 1;
        out.push(file);
    }
    for child in bucket.dirs {
        flatten_compacted_bucket(child, depth + 1, out);
    }
}

#[cfg(test)]
mod tests {
    use kode_git::DiffstatBlock;

    use super::*;

    fn dir(path: &str, label: &str, depth: usize, collapsed: bool) -> CommitFileTreeNode {
        CommitFileTreeNode {
            path: path.to_owned(), label: label.to_owned(), depth, is_dir: true, collapsed,
            status: String::new(), added: 1, removed: 0, bars: [DiffstatBlock::Empty; 5],
        }
    }

    fn file(path: &str, label: &str, depth: usize) -> CommitFileTreeNode {
        CommitFileTreeNode {
            path: path.to_owned(), label: label.to_owned(), depth, is_dir: false, collapsed: false,
            status: "M".to_owned(), added: 1, removed: 0, bars: [DiffstatBlock::Empty; 5],
        }
    }

    #[test]
    fn compacts_single_child_dir_chains_and_surfaces_direct_files_first() {
        let uncompacted = vec![
            dir("apps", "apps", 0, false),
            dir("apps/kode", "kode", 1, false),
            dir("apps/kode/emit", "emit", 2, false),
            dir("apps/kode/emit/overlays", "overlays", 3, false),
            dir("apps/kode/emit/overlays/branch", "branch", 4, false),
            file("apps/kode/emit/overlays/branch/widgets.rs", "widgets.rs", 5),
            file("apps/kode/emit/overlays/branch_tests.rs", "branch_tests.rs", 4),
            file("apps/kode/emit/topbar_menu.rs", "topbar_menu.rs", 3),
        ];
        let out = compact_and_order_file_rows(&uncompacted, true);
        let summary: Vec<(&str, &str, usize, bool)> = out
            .iter()
            .map(|n| (n.path.as_str(), n.label.as_str(), n.depth, n.is_dir))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("apps/kode/emit", "apps/kode/emit", 0, true),
                ("apps/kode/emit/topbar_menu.rs", "topbar_menu.rs", 1, false),
                ("apps/kode/emit/overlays", "overlays", 1, true),
                ("apps/kode/emit/overlays/branch_tests.rs", "branch_tests.rs", 2, false),
                ("apps/kode/emit/overlays/branch", "branch", 2, true),
                ("apps/kode/emit/overlays/branch/widgets.rs", "widgets.rs", 3, false),
            ]
        );
    }

    #[test]
    fn show_diff_payload_encodes_virtual_gen_and_zero_for_commits() {
        use crate::workbench_app::emit::bottom::git_log::log_models::VirtualUncommittedFile;
        assert_eq!(show_diff_payload(false, None), 0);
        assert_eq!(show_diff_payload(true, VirtualUncommittedRow::from_files(7, Vec::new()).as_ref()), 0);
        let vfile = VirtualUncommittedFile {
            path: "a.rs".to_owned(), badge: "M", stage_state: kode_git::StageCheckState::Unstaged,
            is_untracked: false, is_deleted: false, is_conflict: false,
        };
        assert_eq!(show_diff_payload(true, VirtualUncommittedRow::from_files(7, vec![vfile]).as_ref()), 7_u64 << 32);
    }
}
