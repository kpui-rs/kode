// @author kongweiguang

//! 1:1 Winc bottom Git Log (34px 3-group 10-icon rail + branches + graph + details) and Console.

pub(crate) mod canvas_graph;
mod details_pane;
mod graph_lanes_ui;
mod graph_pane;
pub(crate) mod log_models;
mod popups;
mod refs_pane;
mod winc_icons;
mod winc_palette;

/// Uniform commit-row pitch shared by the graph canvas, row styles, and hit-testing.
pub(crate) const GIT_LOG_COMMIT_ROW_HEIGHT_PX: f32 = 24.0;
/// Fixed top header height shared across branches, commit list, and details panes.
pub(crate) const LOG_HEADER_HEIGHT_PX: f32 = 36.0;
/// Fixed far-left vertical utility rail width matching Winc `LOG_RAIL_W`.
pub(crate) const LOG_RAIL_WIDTH_PX: f32 = 34.0;
/// Default left branches panel width matching Winc `BRANCHES_W`.
pub(crate) const LOG_BRANCHES_WIDTH_PX: f32 = 200.0;
/// Changed-file row height inside commit details matching Winc `LOG_FILE_ROW`.
pub(crate) const LOG_FILE_ROW_HEIGHT_PX: f32 = 26.0;
/// Details bottom shortcut-hints footer height pinned cleanly above the bottom edge.
pub(crate) const DETAILS_FOOTER_HEIGHT_PX: f32 = 24.0;

pub(crate) use self::refs_pane::refs_row_count;

#[cfg(test)]
pub(crate) use self::graph_lanes_ui::{LaneCellKind, lane_cells_for_row};

use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

pub(crate) use self::popups::GitLogW9Routes;
use self::popups::{
    emit_commit_context_menu, emit_destructive_reset_dialog, emit_filter_dropdown_popup,
};
use self::winc_icons::{
    WincRailGlyph, apply_fixed_size, emit_rail_divider, emit_rail_glyph,
};
use self::winc_palette::WincLogPalette;
use super::super::common::{
    RenderContext, command_action, g3_action, icon_button, key, spacer,
};
use crate::icons::KodeIcon;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::input::splitters::SplitterId;
use crate::workbench_app::messages::{Command, G3Command};

/// Typed action descriptor for each slot of the 10-icon Winc vertical utility rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RailActionTarget {
    G3(G3Command),
    CompareWorktree,
    CherryPick,
    DetailsToggle,
}

/// Complete specification of one vertical rail icon button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RailIconSpec {
    pub(crate) group: u8,
    pub(crate) glyph: WincRailGlyph,
    pub(crate) target: RailActionTarget,
    pub(crate) tooltip: &'static str,
}

/// Canonical 3-group, 10-icon Winc vertical rail table (`Refresh`, `Fetch`, `CompareWorktree`,
/// `CherryPick`, `Columns` | `BranchesToggle`, `DetailsToggle` | `LocateHead`, `ExpandAll`, `CollapseAll`).
pub(crate) const fn rail_icon_specs() -> [RailIconSpec; 10] {
    [
        RailIconSpec {
            group: 0,
            glyph: WincRailGlyph::Refresh,
            target: RailActionTarget::G3(G3Command::GitLogRefresh),
            tooltip: "Refresh",
        },
        RailIconSpec {
            group: 0,
            glyph: WincRailGlyph::Fetch,
            target: RailActionTarget::G3(G3Command::GitLogFetch),
            tooltip: "Fetch",
        },
        RailIconSpec {
            group: 0,
            glyph: WincRailGlyph::CompareWorktree,
            target: RailActionTarget::CompareWorktree,
            tooltip: "Compare with Worktree",
        },
        RailIconSpec {
            group: 0,
            glyph: WincRailGlyph::CherryPick,
            target: RailActionTarget::CherryPick,
            tooltip: "Cherry-Pick Commit",
        },
        RailIconSpec {
            group: 0,
            glyph: WincRailGlyph::Columns,
            target: RailActionTarget::G3(G3Command::GitLogToggleOptions),
            tooltip: "Columns and View Options",
        },
        RailIconSpec {
            group: 1,
            glyph: WincRailGlyph::BranchesToggle { active: true },
            target: RailActionTarget::G3(G3Command::GitLogToggleTreeCollapse),
            tooltip: "Toggle Branches Panel",
        },
        RailIconSpec {
            group: 1,
            glyph: WincRailGlyph::DetailsToggle { active: true },
            target: RailActionTarget::DetailsToggle,
            tooltip: "Toggle Details Panel",
        },
        RailIconSpec {
            group: 2,
            glyph: WincRailGlyph::LocateHead,
            target: RailActionTarget::G3(G3Command::GitLogLocateHead),
            tooltip: "Locate HEAD",
        },
        RailIconSpec {
            group: 2,
            glyph: WincRailGlyph::ExpandAll,
            target: RailActionTarget::G3(G3Command::GitLogExpandAll),
            tooltip: "Expand All Directories",
        },
        RailIconSpec {
            group: 2,
            glyph: WincRailGlyph::CollapseAll,
            target: RailActionTarget::G3(G3Command::GitLogCollapseAll),
            tooltip: "Collapse All Directories",
        },
    ]
}

/// Emits the complete 3-pane Winc Git Log workbench inside the bottom `Git` tool body.
pub(super) fn emit_log(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    emit_log_with_routes(writer, context, context.routes.git_log_w9);
}

/// Emits the 3-pane Winc Git Log workbench with optional Wave 9 popup/menu route bindings.
pub(crate) fn emit_log_with_routes(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    w9_routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    let data = &context.view.git_log;
    let show_virtual = data.graph_scroll_offset == 0 && data.virtual_uncommitted.is_some();
    let combined_empty = data.commits.is_empty() && !show_virtual;
    let root = key("kode/git_log/root");
    writer.container(root, styles.log_root, |writer| {
        emit_vertical_rail(writer, context, root.child(1), w9_routes);
        writer.begin_container(root.child(2), styles.diff_divider_v);
        writer.end();
        if !context.shell.git_tree_collapsed {
            refs_pane::emit_refs_pane(writer, context, root.child(3));
            emit_git_splitter(writer, context, SplitterId::GitRefs);
        }
        if combined_empty {
            graph_pane::emit_combined_empty(writer, context, root.child(5), w9_routes);
        } else {
            graph_pane::emit(writer, context, root.child(5), w9_routes);
            if !context.shell.git_details_collapsed {
                emit_git_splitter(writer, context, SplitterId::GitDetails);
                details_pane::emit(writer, context, root.child(7));
            }
        }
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
                KodeIcon::Trash,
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
        // Expose full 2,000-entry redacted ring buffer.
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

/// Resolves the Winc palette for the active theme polarity.
pub(crate) fn winc_palette(context: &RenderContext<'_>) -> WincLogPalette {
    let is_dark = matches!(
        context.shell.theme,
        crate::workbench_app::theme::UiTheme::Dark
    );
    WincLogPalette::from_theme(context.shell.theme.colors(), is_dark)
}

/// Emits Winc's far-left `34px` 3-group, 10-icon vertical utility rail (`24x24` buttons,
/// `4px` gap, `1px` horizontal dividers separating groups).
fn emit_vertical_rail(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    w9_routes: GitLogW9Routes,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    let data = &context.view.git_log;
    let branches_on = !context.shell.git_tree_collapsed;
    let details_on = !context.shell.git_details_collapsed;
    let selected_commit = data
        .selected_handle
        .filter(|_| !data.virtual_row_selected)
        .and_then(|h| data.commits.iter().find(|c| c.handle == h));
    let can_compare = selected_commit.is_some()
        && data
            .selected_details
            .as_ref()
            .is_some_and(|d| !d.files.is_empty());
    let selected_is_head = selected_commit.is_some_and(|c| {
        data.head_branch.as_deref().is_some_and(|head| {
            c.refs
                .iter()
                .any(|r| r.contains(&format!("HEAD -> {head}")) || r == "HEAD")
        })
    });
    let can_cherry_pick = selected_commit.is_some() && !selected_is_head && w9_routes.open_commit_menu.is_some();
    let specs = rail_icon_specs();
    writer.container(node, styles.log_rail, |writer| {
        let mut prev_group = 0_u8;
        for (idx, spec) in specs.into_iter().enumerate() {
            if spec.group != prev_group {
                emit_rail_divider(
                    writer,
                    node.child(100 + u64::from(spec.group)),
                    context.styles.shell.frame.fit_row,
                    palette.separator,
                );
                prev_group = spec.group;
            }
            let (enabled, active, glyph, action) = resolve_rail_slot(
                context,
                spec,
                RailCapabilities {
                    branches_on,
                    details_on,
                    can_compare,
                    can_cherry_pick,
                },
                w9_routes,
            );
            let btn_style = if active {
                styles.diff_icon_btn_active
            } else {
                styles.diff_icon_btn
            };
            let ink = if !enabled {
                kpui::kit::with_alpha(palette.text_dim, 0.5)
            } else if active {
                palette.text
            } else {
                palette.text_muted
            };
            let btn = node.child(idx as u64 + 1);
            writer.begin_container(btn, btn_style);
            apply_fixed_size(writer, 24.0, 24.0);
            writer.a11y(kpui::prelude::SemanticRole::Button, spec.tooltip);
            writer.on_click(action);
            emit_rail_glyph(writer, btn.child(1), context.styles.shell.frame.fit_row, glyph, ink);
            writer.end();
        }
    });
}

struct RailCapabilities {
    branches_on: bool,
    details_on: bool,
    can_compare: bool,
    can_cherry_pick: bool,
}

fn resolve_rail_slot(
    context: &RenderContext<'_>,
    spec: RailIconSpec,
    caps: RailCapabilities,
    w9_routes: GitLogW9Routes,
) -> (bool, bool, WincRailGlyph, BoundAction) {
    let data = &context.view.git_log;
    match spec.target {
        RailActionTarget::G3(G3Command::GitLogToggleTreeCollapse) => (
            true,
            caps.branches_on,
            WincRailGlyph::BranchesToggle { active: caps.branches_on },
            g3_action(context, G3Command::GitLogToggleTreeCollapse),
        ),
        RailActionTarget::DetailsToggle => (
            true,
            caps.details_on,
            WincRailGlyph::DetailsToggle { active: caps.details_on },
            g3_action(context, G3Command::GitLogToggleDetails),
        ),
        RailActionTarget::G3(G3Command::GitLogToggleOptions) => (
            true,
            context.shell.git_options_open,
            spec.glyph,
            g3_action(context, G3Command::GitLogToggleOptions),
        ),
        RailActionTarget::CompareWorktree => {
            let action = if caps.can_compare {
                context.routes.git_log_open_file.bind(0)
            } else {
                command_action(context, Command::Noop)
            };
            (caps.can_compare, false, spec.glyph, action)
        }
        RailActionTarget::CherryPick => {
            let action = match (caps.can_cherry_pick, data.selected_handle, w9_routes.open_commit_menu) {
                (true, Some(handle), Some(route)) => route.bind(handle.raw()),
                _ => command_action(context, Command::Noop),
            };
            (caps.can_cherry_pick, false, spec.glyph, action)
        }
        RailActionTarget::G3(cmd) => {
            let enabled = match cmd {
                G3Command::GitLogExpandAll | G3Command::GitLogCollapseAll => caps.branches_on,
                _ => true,
            };
            (enabled, false, spec.glyph, g3_action(context, cmd))
        }
    }
}
