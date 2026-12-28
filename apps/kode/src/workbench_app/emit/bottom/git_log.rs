// @author kongweiguang

//! Independent 3-pane bottom Git Log (28px 8-icon rail + refs tree + graph + details) and Console.

pub(crate) mod canvas_graph;
mod details_pane;
mod graph_lanes_ui;
mod graph_pane;
pub(crate) mod log_models;
mod popups;
mod refs_pane;

/// Uniform commit-row pitch shared by the graph canvas, row styles, and hit-testing.
pub(crate) const GIT_LOG_COMMIT_ROW_HEIGHT_PX: f32 = 24.0;
pub(crate) use self::refs_pane::refs_row_count;

#[cfg(test)]
pub(crate) use self::graph_lanes_ui::{LaneCellKind, lane_cells_for_row};

use kpui::prelude::{BoundAction, IconId, NodeKey, SlotWriter};

pub(crate) use self::popups::GitLogW9Routes;
use self::popups::{
    emit_commit_context_menu, emit_destructive_reset_dialog, emit_filter_dropdown_popup,
};
use super::super::common::{
    RenderContext, command_action, g3_action, icon_button, icon_source_button, key, spacer,
};
use crate::icons::KodeIcon;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::input::splitters::SplitterId;
use crate::workbench_app::messages::{Command, G3Command};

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
            tooltip: "git-log-rail-toggle-tree",
        },
        RailIconSpec {
            icon: KodeIcon::Plus,
            target: RailActionTarget::Shared(Command::ToggleBranchPopup),
            tooltip: "git-log-rail-new-branch",
        },
        RailIconSpec {
            icon: KodeIcon::GitPull,
            target: RailActionTarget::G3(G3Command::GitLogFetch),
            tooltip: "git-log-rail-fetch",
        },
        RailIconSpec {
            icon: KodeIcon::Trash,
            target: RailActionTarget::G3(G3Command::GitLogClearFilters),
            tooltip: "git-log-rail-clear-filters",
        },
        RailIconSpec {
            icon: KodeIcon::Locate,
            target: RailActionTarget::G3(G3Command::GitLogLocateHead),
            tooltip: "git-log-rail-locate-head",
        },
        RailIconSpec {
            icon: KodeIcon::Settings,
            target: RailActionTarget::G3(G3Command::GitLogToggleOptions),
            tooltip: "git-log-rail-options",
        },
        RailIconSpec {
            icon: KodeIcon::ExpandAll,
            target: RailActionTarget::G3(G3Command::GitLogExpandAll),
            tooltip: "git-log-rail-expand-all",
        },
        RailIconSpec {
            icon: KodeIcon::CollapseAll,
            target: RailActionTarget::G3(G3Command::GitLogCollapseAll),
            tooltip: "git-log-rail-collapse-all",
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
            refs_pane::emit_refs_pane(writer, context, root.child(3));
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
            writer.text_styled(
                root.child(1).child(1),
                context.styles.text.muted,
                &tr("git-log-console-header"),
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
            writer.text_styled(
                root.child(3),
                context.styles.text.dim,
                &tr("git-log-console-empty"),
            );
            return;
        }
        // Expose full 2,000-entry redacted ring buffer (no legacy `.take(60)` cap).
        for entry in entries
            .iter()
            .rev()
            .take(kode_git::DEFAULT_CONSOLE_CAPACITY)
        {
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
