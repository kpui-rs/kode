// @author kongweiguang

//! 1:1 bottom Git Log workbench (28px icon rail + collapsible 230px branch tree +
//! dense 22px commit graph + simultaneous top/bottom Changed Files & Commit Details split).

pub(crate) mod canvas_graph;
mod details_pane;
mod graph_lanes_ui;
mod graph_pane;
pub(crate) mod log_models;
mod popups;
mod reflog_view;
mod refs_pane;
mod repo_visuals;
mod winc_icons;
mod winc_palette;

/// Uniform dense commit-row pitch shared by the graph canvas, row styles, and hit-testing.
pub(crate) const GIT_LOG_COMMIT_ROW_HEIGHT_PX: f32 = 22.0;
/// Fixed single-row filter bar height for the center commit table.
pub(crate) const LOG_HEADER_HEIGHT_PX: f32 = 28.0;
/// Fixed mini toolbar height for the branch search box and changed-files toolbar.
pub(crate) const LOG_MINI_TOOLBAR_HEIGHT_PX: f32 = 26.0;
/// Fixed far-left vertical icon rail width.
pub(crate) const LOG_RAIL_WIDTH_PX: f32 = 28.0;
/// Default left branch/tag filter tree width (collapsible via `<`).
pub(crate) const LOG_BRANCHES_WIDTH_PX: f32 = 230.0;
/// Changed-file row height inside the right-pane top tree.
pub(crate) const LOG_FILE_ROW_HEIGHT_PX: f32 = 22.0;
/// Retained footer height constant for compatibility.
#[allow(dead_code, reason = "Retained for layout calculations when footer bar is hidden")]
pub(crate) const DETAILS_FOOTER_HEIGHT_PX: f32 = 0.0;

pub(crate) use self::refs_pane::refs_row_count;

#[cfg(test)]
pub(crate) use self::graph_lanes_ui::{LaneCellKind, lane_cells_for_row};

use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

pub(crate) use self::popups::GitLogW9Routes;
use self::popups::{
    emit_branch_context_menu, emit_branch_delete_confirm_dialog, emit_commit_context_menu,
    emit_destructive_reset_dialog, emit_filter_dropdown_popup, emit_tag_prompt_dialog,
};
use self::repo_visuals::{CompactGlyph, emit_compact_glyph};
use self::winc_icons::{apply_fixed_size, apply_fixed_w};
use self::winc_palette::WincLogPalette;
use super::super::common::{RenderContext, command_action, g3_action, icon_button, key, spacer};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::input::splitters::SplitterId;
use crate::workbench_app::messages::{Command, G3Command};

/// Typed action descriptor for each slot of the 11-icon vertical utility rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RailActionTarget {
    CollapseTree,
    NewBranch,
    Fetch,
    Delete,
    Compare,
    SearchBranches,
    GroupByRepo,
    Favorites,
    LocateHead,
    Settings,
    ExpandCollapseAll,
}

/// Complete specification of one vertical rail icon button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RailIconSpec {
    pub(crate) glyph: CompactGlyph,
    pub(crate) target: RailActionTarget,
    pub(crate) tooltip_key: &'static str,
}

/// Canonical 11-icon vertical rail table matching the reference bottom Git Log layout.
pub(crate) const fn rail_icon_specs() -> [RailIconSpec; 11] {
    [
        RailIconSpec {
            glyph: CompactGlyph::CollapseLeft,
            target: RailActionTarget::CollapseTree,
            tooltip_key: "git-log-rail-toggle-tree",
        },
        RailIconSpec {
            glyph: CompactGlyph::Plus,
            target: RailActionTarget::NewBranch,
            tooltip_key: "git-log-rail-new-branch",
        },
        RailIconSpec {
            glyph: CompactGlyph::Fetch,
            target: RailActionTarget::Fetch,
            tooltip_key: "git-log-rail-fetch",
        },
        RailIconSpec {
            glyph: CompactGlyph::Trash,
            target: RailActionTarget::Delete,
            tooltip_key: "git-w21-rail-delete",
        },
        RailIconSpec {
            glyph: CompactGlyph::Compare,
            target: RailActionTarget::Compare,
            tooltip_key: "git-w21-rail-compare",
        },
        RailIconSpec {
            glyph: CompactGlyph::Search,
            target: RailActionTarget::SearchBranches,
            tooltip_key: "git-w21-rail-search",
        },
        RailIconSpec {
            glyph: CompactGlyph::GroupByRepo { active: true },
            target: RailActionTarget::GroupByRepo,
            tooltip_key: "git-w21-group-by-repo",
        },
        RailIconSpec {
            glyph: CompactGlyph::Favorites,
            target: RailActionTarget::Favorites,
            tooltip_key: "git-w21-rail-favorites",
        },
        RailIconSpec {
            glyph: CompactGlyph::Locate,
            target: RailActionTarget::LocateHead,
            tooltip_key: "git-log-rail-locate-head",
        },
        RailIconSpec {
            glyph: CompactGlyph::Settings,
            target: RailActionTarget::Settings,
            tooltip_key: "git-w21-rail-settings",
        },
        RailIconSpec {
            glyph: CompactGlyph::ExpandCollapse,
            target: RailActionTarget::ExpandCollapseAll,
            tooltip_key: "git-w21-expand-collapse-all",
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
    let data = &context.view.git_log;
    let show_virtual = data.graph_scroll_offset == 0 && data.virtual_uncommitted.is_some();
    let combined_empty = data.commits.is_empty() && !show_virtual;
    let root = key("kode/git_log/root");
    writer.container(root, styles.log_root, |writer| {
        emit_vertical_rail(writer, context, root.child(1));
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
    if let Some(prompt) = data.tag_prompt.as_ref() {
        emit_tag_prompt_dialog(writer, context, key("kode/git_log/tag_prompt_overlay"), prompt);
    }
    if let Some(branch_menu) = data.branch_menu.as_ref() {
        emit_branch_context_menu(
            writer,
            context,
            key("kode/git_log/branch_menu_overlay"),
            branch_menu,
        );
    }
    if let Some(confirm) = data.branch_delete_confirm.as_ref() {
        emit_branch_delete_confirm_dialog(
            writer,
            context,
            key("kode/git_log/branch_delete_overlay"),
            confirm,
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

/// Emits the bounded `Reflog` recovery tab inside the bottom `Git` tool body.
pub(super) fn emit_reflog(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    reflog_view::emit(writer, context);
}

/// Resolves the Git Log palette for the active theme polarity.
pub(crate) fn winc_palette(context: &RenderContext<'_>) -> WincLogPalette {
    let is_dark = matches!(
        context.shell.theme,
        crate::workbench_app::theme::UiTheme::Dark
    );
    WincLogPalette::from_theme(context.shell.theme.colors(), is_dark)
}

/// Emits the far-left `28px` vertical utility rail with compact `24x24` icon buttons.
fn emit_vertical_rail(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let palette = winc_palette(context);
    let data = &context.view.git_log;
    let can_compare = data.selected_handle.is_some()
        && !data.virtual_row_selected
        && data
            .selected_details
            .as_ref()
            .is_some_and(|d| !d.files.is_empty());
    let any_collapsed = data.collapsed_ref_groups != 0;
    let specs = rail_icon_specs();
    writer.begin_container(node, styles.log_rail);
    apply_fixed_w(writer, LOG_RAIL_WIDTH_PX);
    let rail_state = RailState {
        can_compare,
        any_collapsed,
    };
    for (idx, spec) in specs.into_iter().enumerate() {
        let (enabled, active, glyph, action) = resolve_rail_slot(context, spec, rail_state);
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
        writer.a11y(SemanticRole::Button, &tr(spec.tooltip_key));
        writer.on_click(action);
        emit_compact_glyph(writer, btn.child(1), context.styles.shell.frame.fit_row, glyph, ink);
        writer.end();
    }
    writer.end();
}

#[derive(Clone, Copy)]
struct RailState {
    can_compare: bool,
    any_collapsed: bool,
}

fn resolve_rail_slot(
    context: &RenderContext<'_>,
    spec: RailIconSpec,
    state: RailState,
) -> (bool, bool, CompactGlyph, BoundAction) {
    let data = &context.view.git_log;
    let g3 = |cmd| g3_action(context, cmd);
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);
    match spec.target {
        RailActionTarget::CollapseTree => (true, false, spec.glyph, g3(G3Command::GitLogToggleTreeCollapse)),
        RailActionTarget::NewBranch => (true, false, spec.glyph, command_action(context, Command::ToggleBranchPopup)),
        RailActionTarget::Fetch => (true, false, spec.glyph, g3(G3Command::GitLogFetch)),
        RailActionTarget::Delete => (
            data.selected_ref_index.is_some() || data.filter.branch.is_some(),
            false,
            spec.glyph,
            sel(GitLogController::ref_delete_selected_payload()),
        ),
        RailActionTarget::Compare => {
            let act = if state.can_compare { context.routes.git_log_open_file.bind(0) } else { command_action(context, Command::Noop) };
            (state.can_compare, false, spec.glyph, act)
        }
        RailActionTarget::SearchBranches => (
            true,
            context.shell.w6.git_log_refs_filter_focused,
            spec.glyph,
            sel(GitLogController::ref_focus_refs_filter_payload()),
        ),
        RailActionTarget::GroupByRepo => (
            true,
            !data.group_by_repo,
            CompactGlyph::GroupByRepo { active: !data.group_by_repo },
            sel(GitLogController::ref_toggle_group_by_repo_payload()),
        ),
        RailActionTarget::Favorites => (
            true,
            data.favorites_only,
            spec.glyph,
            sel(GitLogController::ref_toggle_favorites_only_payload()),
        ),
        RailActionTarget::LocateHead => (true, false, spec.glyph, g3(G3Command::GitLogLocateHead)),
        RailActionTarget::Settings => (true, context.shell.git_options_open, spec.glyph, g3(G3Command::GitLogToggleOptions)),
        RailActionTarget::ExpandCollapseAll => {
            let payload = if state.any_collapsed {
                GitLogController::ref_expand_all_groups_payload()
            } else {
                GitLogController::ref_collapse_all_groups_payload()
            };
            (!context.shell.git_tree_collapsed, false, spec.glyph, sel(payload))
        }
    }
}
