// @author kongweiguang

//! Independent 3-pane bottom Git Log (28px 8-icon rail + refs tree + graph + details) and Console.

pub(crate) mod canvas_graph;
mod details_pane;
mod graph_lanes_ui;
mod graph_pane;
mod popups;
pub(crate) mod log_models;

#[cfg(test)]
pub(crate) use self::graph_lanes_ui::{LaneCellKind, lane_cells_for_row};

use kode_git::{GitRefEntry, GitRefKind};
use kpui::prelude::{BoundAction, IconId, NodeKey, SlotWriter};

pub(crate) use self::popups::GitLogW9Routes;
use self::popups::{
    emit_commit_context_menu, emit_destructive_reset_dialog, emit_filter_dropdown_popup,
};
use super::super::common::{
    RenderContext, command_action, g3_action, icon_button, icon_source_button, key, spacer,
};
use crate::icons::KodeIcon;
use crate::workbench_app::input::splitters::{SplitterId, layout_override_fixed_w};
use crate::workbench_app::layout_prefs::GitPaneVisibility;
use crate::workbench_app::messages::{Command, G3Command};
use crate::workbench_app::shell_state::{DrawerMode, ListViewport, split_bottom_height};

const REF_ROW_HEIGHT_PX: f32 = 22.0;

/// Typed action descriptor for each slot of the 8-icon vertical utility rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RailActionTarget {
    G3(G3Command),
    Shared(Command),
}

/// Complete specification of one vertical rail icon button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RailIconSpec {
    pub(crate) icon: KodeIcon,
    pub(crate) target: RailActionTarget,
    pub(crate) tooltip: &'static str,
}

/// Canonical 8-icon rail table verified to contain zero `Command::Noop` slots.
pub(crate) const fn rail_icon_specs() -> [RailIconSpec; 8] {
    [
        RailIconSpec {
            icon: KodeIcon::CollapseAll,
            target: RailActionTarget::G3(G3Command::GitLogToggleTreeCollapse),
            tooltip: "折叠/展开分支树",
        },
        RailIconSpec {
            icon: KodeIcon::Plus,
            target: RailActionTarget::Shared(Command::ToggleBranchPopup),
            tooltip: "新建/切换分支",
        },
        RailIconSpec {
            icon: KodeIcon::GitPull,
            target: RailActionTarget::G3(G3Command::GitLogFetch),
            tooltip: "拉取远程引用 (Fetch)",
        },
        RailIconSpec {
            icon: KodeIcon::Trash,
            target: RailActionTarget::G3(G3Command::GitLogClearFilters),
            tooltip: "清除全部筛选条件",
        },
        RailIconSpec {
            icon: KodeIcon::Locate,
            target: RailActionTarget::G3(G3Command::GitLogLocateHead),
            tooltip: "定位当前 HEAD 提交",
        },
        RailIconSpec {
            icon: KodeIcon::Settings,
            target: RailActionTarget::G3(G3Command::GitLogToggleOptions),
            tooltip: "分支视图选项",
        },
        RailIconSpec {
            icon: KodeIcon::ExpandAll,
            target: RailActionTarget::G3(G3Command::GitLogExpandAll),
            tooltip: "展开所有变更目录",
        },
        RailIconSpec {
            icon: KodeIcon::CollapseAll,
            target: RailActionTarget::G3(G3Command::GitLogCollapseAll),
            tooltip: "折叠所有变更目录",
        },
    ]
}

/// Emits the complete 3-pane Git Log workbench inside the bottom `Git` tool body.
pub(super) fn emit_log(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    emit_log_with_routes(writer, context, context.routes.git_log_w9);
}

/// Emits the 3-pane Git Log workbench with optional Wave 9 popup/menu route bindings.
pub(crate) fn emit_log_with_routes(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    w9_routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    let root = key("kode/git_log/root");
    writer.container(root, styles.log_root, |writer| {
        emit_vertical_rail(writer, context, root.child(1));
        writer.begin_container(root.child(2), styles.diff_divider_v);
        writer.end();
        if !context.shell.git_tree_collapsed {
            emit_refs_pane(writer, context, root.child(3));
            emit_git_splitter(writer, context, SplitterId::GitRefs);
        }
        graph_pane::emit(writer, context, root.child(5), w9_routes);
        emit_git_splitter(writer, context, SplitterId::GitDetails);
        details_pane::emit(writer, context, root.child(7));
    });
}

fn emit_git_splitter(writer: &mut SlotWriter, context: &RenderContext<'_>, id: SplitterId) {
    let node = id.key();
    writer.begin_container(node, context.styles.splitters.vertical_hit);
    super::super::project::bind_splitter_events(writer, context, id);
    writer.begin_container(node.child(1), context.styles.splitters.vertical_line);
    writer.end();
    writer.end();
}

/// Emits floating Git Log filter dropdown, commit context menu, and destructive reset dialog.
pub(crate) fn emit_overlays(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let data = &context.view.git_log;
    let w9_routes = context.routes.git_log_w9;
    if data.active_dropdown.is_open() {
        emit_filter_dropdown_popup(
            writer,
            context,
            key("kode/git_log/dropdown_overlay"),
            data.active_dropdown,
            w9_routes,
        );
    }
    if let Some(menu_state) = data.commit_menu.as_ref() {
        emit_commit_context_menu(
            writer,
            context,
            key("kode/git_log/commit_menu_overlay"),
            menu_state,
            w9_routes,
        );
    }
    if let Some(guard) = data.destructive_guard.as_ref() {
        emit_destructive_reset_dialog(
            writer,
            context,
            key("kode/git_log/reset_dialog_overlay"),
            guard,
            w9_routes,
        );
    }
}

/// Emits the bounded, secret-redacted `Console` audit tab.
pub(super) fn emit_console(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell.git_diff;
    let root = key("kode/git_console/root");
    writer.container(root, styles.log_center_pane, |writer| {
        writer.container(root.child(1), styles.log_filter_bar, |writer| {
            writer.text_static(
                root.child(1).child(1),
                context.styles.text.muted,
                "Git 控制台（已脱敏审计日志）",
            );
            spacer(writer, context, root.child(1).child(3));
            icon_button(
                writer,
                root.child(1).child(2),
                styles.diff_icon_btn,
                IconId::Trash,
                context.styles.text.muted,
                g3_action(context, G3Command::GitLogClearConsole),
            );
        });
        writer.begin_container(root.child(2), styles.diff_divider_h);
        writer.end();
        let entries = &context.view.git_log.console_entries;
        if entries.is_empty() {
            writer.text_static(root.child(3), context.styles.text.dim, "暂无 Git 执行记录");
            return;
        }
        // Expose full 2,000-entry redacted ring buffer (no legacy `.take(60)` cap).
        for entry in entries.iter().rev().take(kode_git::DEFAULT_CONSOLE_CAPACITY) {
            let row = root.child(100 + entry.op_id);
            writer.container(row, styles.log_row, |writer| {
                let code = entry
                    .exit_code
                    .map_or_else(|| "err".to_owned(), |c| format!("exit:{c}"));
                let line = format!(
                    "#{} [{}] {} ({}ms, {})",
                    entry.op_id, entry.repo_name, entry.command_label, entry.duration_ms, code
                );
                let style = if entry.exit_code == Some(0) {
                    context.styles.text.muted
                } else {
                    context.styles.text.warn
                };
                writer.text_styled(row.child(1), style, &line);
                if !entry.stderr_redacted.is_empty() {
                    writer.text_styled(
                        row.child(2),
                        context.styles.text.error,
                        &entry.stderr_redacted,
                    );
                }
            });
        }
    });
}

/// Emits the far-left 28px vertical 8-icon utility rail with zero `Noop` bindings.
fn emit_vertical_rail(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let specs = rail_icon_specs();
    writer.container(node, styles.log_rail, |writer| {
        for (idx, spec) in specs.into_iter().enumerate() {
            let active = matches!(
                spec.target,
                RailActionTarget::G3(G3Command::GitLogToggleTreeCollapse)
            ) && context.shell.git_tree_collapsed
                || matches!(
                    spec.target,
                    RailActionTarget::G3(G3Command::GitLogToggleOptions)
                ) && context.shell.git_options_open
                || matches!(
                    spec.target,
                    RailActionTarget::G3(G3Command::GitLogClearFilters)
                ) && context.view.git_log.active_filter_count > 0;
            let action: BoundAction = match spec.target {
                RailActionTarget::G3(cmd) => g3_action(context, cmd),
                RailActionTarget::Shared(cmd) => command_action(context, cmd),
            };
            let btn_style = if active {
                styles.diff_icon_btn_active
            } else {
                styles.diff_icon_btn
            };
            let fg = if active {
                context.styles.text.accent
            } else {
                context.styles.text.muted
            };
            icon_source_button(
                writer,
                node.child(idx as u64 + 1),
                btn_style,
                spec.icon.source(),
                fg,
                action,
            );
        }
    });
}

enum RefRow<'a> {
    Header(&'static str, u64),
    Entry(usize, &'a GitRefEntry),
}

/// Emits the virtualized branch/tag tree pane (HEAD, local, remote, and tags with ahead/behind).
fn emit_refs_pane(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let flat_rows = collect_ref_rows(&data.refs);
    let visible_rows = refs_visible_rows(context);
    let vp = ListViewport::new(
        context.shell.w6.scroll.git_refs,
        visible_rows,
        0,
        flat_rows.len(),
    );
    let track_px = visible_rows as f32 * REF_ROW_HEIGHT_PX;
    writer.begin_container(node, styles.log_refs_pane);
    if let Some(w10) = context.w10 {
        let panes = GitPaneVisibility {
            refs_visible: !context.shell.git_tree_collapsed,
            details_visible: true,
        };
        let w = w10
            .layout_prefs
            .effective_git_refs_width(context.viewport.width.0, panes);
        if let Some(ov) = layout_override_fixed_w(w) {
            writer.set_layout_override(ov);
        }
    }
    let heading = format!("分支 / 标签 · {}", data.refs.len());
    writer.text_styled(node.child(1), context.styles.text.dim, &heading);
    if context.shell.git_options_open {
        emit_options_popover(writer, context, node.child(2));
    }
    let body_row = node.child(3);
    writer.container(body_row, styles.diff_body_row, |writer| {
        let list = body_row.child(1);
        writer.container(list, styles.log_center_pane, |writer| {
            for row in &flat_rows[vp.visible_range()] {
                match row {
                    RefRow::Header(title, gid) => {
                        writer.text_styled(list.child(*gid), context.styles.text.dim, title);
                    }
                    RefRow::Entry(index, entry) => {
                        emit_ref_entry(
                            writer,
                            context,
                            list.child(100 + *index as u64),
                            *index,
                            entry,
                        );
                    }
                }
            }
        });
        if let Some((top_px, thumb_px)) = vp.scrollbar_thumb(track_px) {
            let travel = (track_px - thumb_px).max(1.0);
            let progress = (top_px / travel).clamp(0.0, 1.0);
            let track = if progress < 0.33 {
                styles.scroll_track_top
            } else if progress > 0.66 {
                styles.scroll_track_bot
            } else {
                styles.scroll_track_mid
            };
            writer.container(body_row.child(2), track, |writer| {
                writer.begin_container(
                    body_row.child(2).child(1),
                    context.styles.shell.dock.scrollbar_thumb,
                );
                writer.end();
            });
        }
    });
    writer.end();
}

fn collect_ref_rows(refs: &[GitRefEntry]) -> Vec<RefRow<'_>> {
    let groups = [
        (GitRefKind::Head, "HEAD", 10_u64),
        (GitRefKind::Local, "本地", 11_u64),
        (GitRefKind::Remote, "远程", 12_u64),
        (GitRefKind::Tag, "标签", 13_u64),
    ];
    let mut rows = Vec::new();
    for (kind, title, gid) in groups {
        let mut has_any = false;
        for (index, entry) in refs.iter().enumerate() {
            if entry.kind == kind {
                if !has_any {
                    rows.push(RefRow::Header(title, gid));
                    has_any = true;
                }
                rows.push(RefRow::Entry(index, entry));
            }
        }
    }
    rows
}

fn emit_ref_entry(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row_node: NodeKey,
    index: usize,
    entry: &GitRefEntry,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let selected = data.filter.branch.as_deref() == Some(entry.name.as_str())
        || (entry.kind == GitRefKind::Head && data.filter.branch.is_none());
    let style = if selected {
        styles.log_row_selected
    } else {
        styles.log_row
    };
    let has_diverge = entry.ahead > 0 || entry.behind > 0;
    let max_cols = if has_diverge { 10 } else { 15 };
    let label = graph_lanes_ui::truncate_width(&entry.name, max_cols);
    writer.begin_container(row_node, style);
    writer.on_click(context.routes.git_log_select_branch.bind(index as u64));
    let icon = match entry.kind {
        GitRefKind::Tag => KodeIcon::Tag.source(),
        _ => KodeIcon::GitBranch.source(),
    };
    writer.icon_source(row_node.child(1), icon, context.styles.text.muted);
    writer.text_styled(
        row_node.child(2),
        if entry.is_current {
            context.styles.text.accent
        } else {
            context.styles.text.body
        },
        &label,
    );
    if has_diverge {
        let diverge = format!("+{} -{}", entry.ahead, entry.behind);
        writer.text_styled(row_node.child(3), context.styles.text.dim, &diverge);
    }
    writer.end();
}

/// Renders the branch-view options popover when `git_options_open` is active.
fn emit_options_popover(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let tree_mode = context.view.git_log.tree_mode;
    writer.container(node, styles.log_options_bar, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.frame.fit_row,
            |writer| {
                writer.text_static(
                    node.child(1).child(1),
                    context.styles.text.title,
                    "分支视图选项",
                );
                spacer(writer, context, node.child(1).child(2));
                let close = node.child(1).child(3);
                writer.begin_container(close, styles.log_chip);
                writer.on_click(g3_action(context, G3Command::GitLogToggleOptions));
                writer.text_static(close.child(1), context.styles.text.muted, "关闭");
                writer.end();
            },
        );
        writer.text_static(
            node.child(2),
            context.styles.text.dim,
            "点击分支：筛选提交图",
        );
        let group_btn = node.child(3);
        let group_label = if tree_mode {
            "目录分组：开启"
        } else {
            "目录分组：平铺"
        };
        writer.begin_container(
            group_btn,
            if tree_mode {
                styles.log_chip_active
            } else {
                styles.log_chip
            },
        );
        writer.on_click(g3_action(context, G3Command::GitLogToggleTreeFlat));
        writer.text_static(
            group_btn.child(1),
            if tree_mode {
                context.styles.text.accent
            } else {
                context.styles.text.muted
            },
            group_label,
        );
        writer.end();
        writer.text_static(node.child(4), context.styles.text.dim, "显示标签：已启用");
    });
}

/// Counts flattened ref rows including section headers (`HEAD`, `Local`, `Remote`, `Tag`).
pub(crate) fn refs_row_count(refs: &[GitRefEntry]) -> usize {
    collect_ref_rows(refs).len()
}

/// Viewport inputs shared by refs pane emission and mouse-wheel clamping.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RefsViewportMetrics {
    pub(crate) viewport_height: f32,
    pub(crate) drawer: DrawerMode,
    pub(crate) diff_toolbar: bool,
    pub(crate) options_open: bool,
}

/// Computes visible ref rows from viewport height, drawer mode, diff toolbar, and options state.
pub(crate) fn refs_visible_rows_for(metrics: RefsViewportMetrics) -> usize {
    let bottom_h = match metrics.drawer {
        DrawerMode::Hidden => 0.0,
        DrawerMode::Split => split_bottom_height(metrics.viewport_height, metrics.diff_toolbar),
        DrawerMode::FullBody => (metrics.viewport_height - 66.0).max(120.0),
    };
    let options_h = if metrics.options_open { 92.0 } else { 0.0 };
    let available = (bottom_h - 32.0 - 28.0 - options_h).max(REF_ROW_HEIGHT_PX * 3.0);
    (available / REF_ROW_HEIGHT_PX).floor().max(3.0) as usize
}

fn refs_visible_rows(context: &RenderContext<'_>) -> usize {
    refs_visible_rows_for(RefsViewportMetrics {
        viewport_height: context.viewport.height.0,
        drawer: context.drawer,
        diff_toolbar: context.diff_toolbar,
        options_open: context.shell.git_options_open,
    })
}
