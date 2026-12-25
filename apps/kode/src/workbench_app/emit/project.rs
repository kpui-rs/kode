// @author kongweiguang

//! Left and right dock shells with independent 32px headers and real panel bodies.

pub(crate) mod commit;
mod explorer;
mod misc;
pub(crate) mod search;

use kpui::prelude::{IconId, SlotWriter};

use super::common::{RenderContext, command_action, icon_button, key};
use super::stripes::zone_raw;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::{DockArea, PanelId};

/// Emits the 264px left dock only while open and inline space allows it.
pub(crate) fn emit_left(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if context.left_visible {
        emit_dock(writer, context, DockArea::Left);
    }
}

/// Emits the 280px right dock only while open and inline space allows it.
pub(crate) fn emit_right(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if context.right_visible {
        emit_dock(writer, context, DockArea::Right);
    }
}

/// Emits one side dock without sharing tab state with any other tool.
fn emit_dock(writer: &mut SlotWriter, context: &RenderContext<'_>, area: DockArea) {
    let dock = context.shell.dock(area);
    let (node, style) = match area {
        DockArea::Left => (key("kode/dock/left"), context.styles.shell.dock.left),
        DockArea::Right => (key("kode/dock/right"), context.styles.shell.dock.right),
        DockArea::Bottom => return,
    };
    writer.container(node, style, |writer| {
        emit_header(writer, context, dock.active);
        writer.container(node.child(1), context.styles.shell.dock.body, |writer| {
            emit_panel(writer, context, dock.active);
        });
    });
}

/// Emits a panel title and its tool set, including the exact five Project actions.
fn emit_header(writer: &mut SlotWriter, context: &RenderContext<'_>, panel: PanelId) {
    let node = key("kode/dock/header");
    writer.container(node, context.styles.shell.dock.header, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, panel.label());
        writer.container(
            node.child(2),
            context.styles.shell.frame.topbar_group,
            |writer| {
                if panel == PanelId::Project {
                    for (index, (icon, command)) in [
                        (IconId::NewFile, Command::NewFile),
                        (IconId::NewFolder, Command::NewFolder),
                        (IconId::Refresh, Command::RefreshExplorer),
                        (IconId::CollapseAll, Command::CollapseAllDirs),
                        (IconId::Locate, Command::LocateActiveFile),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        icon_button(
                            writer,
                            node.child(10 + index as u64),
                            context.styles.shell.controls.header_icon_button,
                            icon,
                            context.styles.text.muted,
                            command_action(context, command),
                        );
                    }
                }
                let more_action = if panel == PanelId::Project {
                    command_action(context, Command::ToggleExplorerMenu)
                } else {
                    let zone = context.shell.placement(panel).zone;
                    context.routes.toggle_overflow.bind(zone_raw(zone))
                };
                icon_button(
                    writer,
                    node.child(30),
                    context.styles.shell.controls.header_icon_button,
                    IconId::MoreVertical,
                    context.styles.text.muted,
                    more_action,
                );
            },
        );
    });
}

/// Routes the active side panel to its real controller-backed body.
fn emit_panel(writer: &mut SlotWriter, context: &RenderContext<'_>, panel: PanelId) {
    match panel {
        PanelId::Project => explorer::emit_with_context_menu(
            writer,
            context,
            Some(context.routes.explorer_context_menu),
        ),
        PanelId::Search => {
            let converted_hits: Vec<kode_core::search::SearchHit> = context
                .view
                .search
                .hits
                .iter()
                .map(|hit| kode_core::search::SearchHit {
                    path: hit.path.clone(),
                    line: hit.line,
                    column: hit.column,
                    matched_text: hit.matched_text.clone(),
                })
                .collect();
            let empty_snippets = std::collections::BTreeMap::new();
            let actions = search::SearchPanelActions {
                toggle_filters: Some(command_action(context, Command::SearchToggleFilter)),
                focus_include_glob: Some(command_action(context, Command::SearchFocusInclude)),
                focus_exclude_glob: Some(command_action(context, Command::SearchFocusExclude)),
                toggle_replace: Some(command_action(context, Command::SearchToggleReplace)),
                focus_replace: Some(command_action(context, Command::SearchFocusReplace)),
                replace_all: Some(command_action(context, Command::SearchReplaceAll)),
                confirm_replace_all: Some(command_action(
                    context,
                    Command::SearchConfirmReplaceAll,
                )),
                cancel_replace_all: Some(command_action(context, Command::SearchCancelReplaceAll)),
                collapse_all: Some(command_action(context, Command::SearchCollapseAll)),
                expand_all: Some(command_action(context, Command::SearchExpandAll)),
                toggle_file_route: Some(context.routes.search_toggle_file),
                ..search::SearchPanelActions::default()
            };
            let state = search::SearchEmitState {
                view_state: &context.shell.w6.search_view,
                hits: &converted_hits,
                snippets: &empty_snippets,
                styles: Some(&context.styles.search_panel),
                actions,
            };
            search::emit_with_state(writer, context, &state);
        }
        PanelId::Commit => commit::emit(writer, context),
        PanelId::Git | PanelId::Terminal | PanelId::Problems | PanelId::Output => {
            super::bottom::emit_side_body(writer, context, panel);
        }
        PanelId::Outline | PanelId::Plugins | PanelId::Notifications | PanelId::Preview => {
            misc::emit(writer, context, panel);
        }
    }
}
