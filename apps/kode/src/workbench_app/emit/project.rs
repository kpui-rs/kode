// @author kongweiguang

//! Left and right dock shells with independent 32px headers and real panel bodies.

pub(crate) mod commit;
pub(crate) mod explorer;
mod misc;
pub(crate) mod outline;
pub(crate) mod search;

use crate::icons::KodeIcon;
use kpui::prelude::{SemanticRole, SlotWriter};

use super::common::{RenderContext, command_action, icon_button_a11y, key};
use super::stripes::zone_raw;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::{DockArea, PanelId};

/// Emits the left dock region inside its independent `REGION_LEFT` scope (no splitter/override).
pub(crate) fn emit_left_region(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if context.left_visible {
        emit_dock(writer, context, DockArea::Left);
    }
}

/// Emits the right dock region inside its independent `REGION_RIGHT` scope (no splitter/override).
pub(crate) fn emit_right_region(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if context.right_visible {
        emit_dock(writer, context, DockArea::Right);
    }
}

/// Attaches node-level pointer down/move/up bindings directly onto one rendered splitter handle.
pub(crate) fn bind_splitter_events(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    id: crate::workbench_app::input::splitters::SplitterId,
) {
    let raw = id.raw();
    writer.on_pointer_down(context.routes.w10.splitter_pointer_down.bind(raw));
    writer.on_pointer_move(context.routes.w10.splitter_pointer_move.bind(raw));
    writer.on_pointer_up(context.routes.w10.splitter_pointer_up.bind(raw));
}

pub(super) fn emit_vertical_splitter(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    id: crate::workbench_app::input::splitters::SplitterId,
) {
    let node = id.key();
    writer.begin_container(node, context.styles.splitters.vertical_hit);
    bind_splitter_events(writer, context, id);
    writer.begin_container(node.child(1), context.styles.splitters.vertical_line);
    writer.end();
    writer.end();
}

/// Emits one side dock without sharing tab state with any other tool.
fn emit_dock(writer: &mut SlotWriter, context: &RenderContext<'_>, area: DockArea) {
    let dock = context.shell.dock(area);
    let (node, style, wheel_tag) = match area {
        DockArea::Left => (key("kode/dock/left"), context.styles.shell.dock.left, 1),
        DockArea::Right => (key("kode/dock/right"), context.styles.shell.dock.right, 2),
        DockArea::Bottom => return,
    };
    writer.begin_container(node, style);
    writer.on_wheel(context.routes.w10.node_wheel.bind(wheel_tag));
    let active_lbl = dock.active.label();
    let pane_a11y = crate::workbench_app::i18n::tr_args(
        "common-dock-panel-a11y",
        &[("panel", kode_core::i18n::ArgValue::Str(&active_lbl))],
    );
    writer.a11y(SemanticRole::Pane, &pane_a11y);
    emit_header(writer, context, dock.active);
    writer.container(node.child(1), context.styles.shell.dock.body, |writer| {
        emit_panel(writer, context, dock.active);
    });
    writer.end();
}

/// Emits the dock title, adding a compact chevron next to the Project label.
fn emit_header_title(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
    panel: PanelId,
    title: &str,
) {
    if panel != PanelId::Project {
        writer.text_styled(node.child(1), context.styles.text.title, title);
        return;
    }
    // Minimal Project header matching commercial IDE chrome: title plus compact chevron.
    writer.container(node.child(1), context.styles.shell.frame.fit_row, |writer| {
        writer.text_styled(node.child(1).child(1), context.styles.text.title, title);
        writer.icon_source(
            node.child(1).child(2),
            KodeIcon::ChevronDown.source(),
            context.styles.text.muted,
        );
        if let Ok(ov) = kpui::types::LayoutOverride::new_checked(
            12.0,
            12.0,
            0.0,
            0.0,
            kpui::types::LayoutOverrideFlags::FIXED_W | kpui::types::LayoutOverrideFlags::FIXED_H,
        ) {
            writer.set_layout_override(ov);
        }
    });
}

/// Emits a panel title and its tool set, with a minimal 4-icon header for Project.
fn emit_header(writer: &mut SlotWriter, context: &RenderContext<'_>, panel: PanelId) {
    let node = key("kode/dock/header");
    let title = panel.label();
    let title = title.as_str();
    writer.begin_container(node, context.styles.shell.dock.header);
    let toolbar_a11y = crate::workbench_app::i18n::tr_args(
        "common-dock-toolbar-a11y",
        &[("title", kode_core::i18n::ArgValue::Str(title))],
    );
    writer.a11y(SemanticRole::Toolbar, &toolbar_a11y);
    emit_header_title(writer, context, node, panel, title);
    writer.container(
        node.child(2),
        context.styles.shell.frame.topbar_group,
        |writer| {
            if panel == PanelId::Project {
                emit_explorer_header_buttons(writer, context, node);
            }
            let (more_icon, more_label_key, more_action) = if panel == PanelId::Project {
                (
                    KodeIcon::MoreVertical,
                    "common-dock-more-files",
                    command_action(context, Command::ToggleExplorerMenu),
                )
            } else if panel == PanelId::Commit {
                (
                    KodeIcon::MoreVertical,
                    "git-commit-options-a11y",
                    context
                        .routes
                        .commit_e2
                        .bind(commit::actions::CommitE2Msg::ToggleMoreMenu.encode()),
                )
            } else {
                let zone = context.shell.placement(panel).zone;
                (
                    KodeIcon::MoreVertical,
                    "common-dock-more-panels",
                    context.routes.toggle_overflow.bind(zone_raw(zone)),
                )
            };
            let more_label = crate::workbench_app::i18n::tr(more_label_key);
            icon_button_a11y(
                writer,
                node.child(30),
                context.styles.shell.controls.header_icon_button,
                more_icon,
                context.styles.text.muted,
                more_action,
                (SemanticRole::Button, &more_label),
            );
            if matches!(panel, PanelId::Project | PanelId::Commit) {
                // Place a collapse/hide dash right beside the vertical options icon.
                let hide_label = crate::workbench_app::i18n::tr(if panel == PanelId::Project {
                    "common-hide"
                } else {
                    "git-w21-minimize"
                });
                icon_button_a11y(
                    writer,
                    node.child(31),
                    context.styles.shell.controls.header_icon_button,
                    KodeIcon::Minus,
                    context.styles.text.muted,
                    dock_hide_action(context, panel),
                    (SemanticRole::Button, &hide_label),
                );
            }
        },
    );
    writer.end();
}

/// Resolves the collapse/hide action for the dock currently hosting `panel`.
fn dock_hide_action(context: &RenderContext<'_>, panel: PanelId) -> kpui::prelude::BoundAction {
    match context.shell.placement(panel).zone.dock_area() {
        DockArea::Left => command_action(context, Command::ToggleLeftDock),
        DockArea::Right => context.routes.toggle_right.bind(panel.raw()),
        DockArea::Bottom => command_action(context, Command::ToggleBottomDock),
    }
}

/// Emits the compact Project header actions: Locate and Collapse All (Options and Hide follow).
fn emit_explorer_header_buttons(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
) {
    for (index, (icon, label_key, command)) in [
        (KodeIcon::Locate, "explorer-header-locate", Command::LocateActiveFile),
        (KodeIcon::CollapseAll, "explorer-header-collapse-all", Command::CollapseAllDirs),
    ]
    .into_iter()
    .enumerate()
    {
        let label = crate::workbench_app::i18n::tr(label_key);
        icon_button_a11y(
            writer,
            node.child(10 + index as u64),
            context.styles.shell.controls.header_icon_button,
            icon,
            context.styles.text.muted,
            command_action(context, command),
            (SemanticRole::Button, &label),
        );
    }
}

/// Routes the active side panel to its real controller-backed body.
fn emit_panel(writer: &mut SlotWriter, context: &RenderContext<'_>, panel: PanelId) {
    match panel {
        PanelId::Project => explorer::emit_with_context_menu(
            writer,
            context,
            Some(context.routes.explorer_context_menu),
        ),
        PanelId::Search => emit_search_panel(writer, context),
        PanelId::Commit => commit::emit(writer, context),
        PanelId::Git | PanelId::Terminal | PanelId::Problems | PanelId::Output => {
            super::bottom::emit_side_body(writer, context, panel);
        }
        PanelId::Outline | PanelId::Plugins | PanelId::Notifications | PanelId::Preview => {
            misc::emit(writer, context, panel);
        }
    }
}

/// Binds the sidebar Replace button to the selected visible non-dismissed hit.
fn bind_current_replace_action(
    context: &RenderContext<'_>,
    converted_hits: &[kode_core::search::SearchHit],
) -> Option<kpui::prelude::BoundAction> {
    let filter = context.shell.w6.search_view.filters.compile();
    let visible_hits: Vec<&kode_core::search::SearchHit> = converted_hits
        .iter()
        .filter(|hit| {
            !context
                .shell
                .w6
                .search_view
                .is_hit_dismissed(&hit.path, hit.line, hit.column)
                && filter.matches(&hit.path)
        })
        .collect();
    let selected_idx = context.shell.w6.search_view.modal.selected_index;
    visible_hits
        .get(selected_idx)
        .or_else(|| visible_hits.first())
        .map(|hit| {
            let loc_id = context.intern_location(&hit.path, hit.line, hit.column);
            context.routes.search_replace_current.bind(loc_id)
        })
}

/// Shared zero-I/O Search panel renderer reused by side docks and the bottom dock (fixes D1/D3/D4).
pub(super) fn emit_search_panel(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let mut snippets = std::collections::BTreeMap::new();
    let converted_hits: Vec<kode_core::search::SearchHit> = context
        .view
        .search
        .hits
        .iter()
        .map(|hit| {
            let normalized = crate::search_panel::view_state::normalize_search_path(&hit.path);
            let line_text = if hit.snippet.is_empty() {
                hit.matched_text.clone()
            } else {
                hit.snippet.as_ref().to_owned()
            };
            let (ms, me) = if hit.snippet_match_bytes.end <= line_text.len()
                && line_text.is_char_boundary(hit.snippet_match_bytes.start)
                && line_text.is_char_boundary(hit.snippet_match_bytes.end)
                && hit.snippet_match_bytes.start <= hit.snippet_match_bytes.end
            {
                (hit.snippet_match_bytes.start, hit.snippet_match_bytes.end)
            } else {
                (0, line_text.len().min(hit.matched_text.len()))
            };
            snippets.insert(
                (normalized, hit.line, hit.column),
                search::tree::SearchHitSnippet {
                    line_text,
                    match_start_byte: ms,
                    match_end_byte: me,
                },
            );
            kode_core::search::SearchHit {
                path: hit.path.clone(),
                line: hit.line,
                column: hit.column,
                matched_text: hit.matched_text.clone(),
                snippet: std::sync::Arc::clone(&hit.snippet),
                snippet_match_bytes: hit.snippet_match_bytes.clone(),
            }
        })
        .collect();
    let replace_current = bind_current_replace_action(context, &converted_hits);
    let actions = search::SearchPanelActions {
        toggle_filters: Some(command_action(context, Command::SearchToggleFilter)),
        focus_include_glob: Some(command_action(context, Command::SearchFocusInclude)),
        focus_exclude_glob: Some(command_action(context, Command::SearchFocusExclude)),
        toggle_replace: Some(command_action(context, Command::SearchToggleReplace)),
        focus_replace: Some(command_action(context, Command::SearchFocusReplace)),
        replace_current,
        replace_current_route: Some(context.routes.search_replace_current),
        replace_file_route: Some(context.routes.search_replace_file),
        replace_all: Some(command_action(context, Command::SearchReplaceAll)),
        confirm_replace_all: Some(command_action(
            context,
            Command::SearchConfirmReplaceAll,
        )),
        cancel_replace_all: Some(command_action(context, Command::SearchCancelReplaceAll)),
        collapse_all: Some(command_action(context, Command::SearchCollapseAll)),
        expand_all: Some(command_action(context, Command::SearchExpandAll)),
        toggle_view_mode: Some(command_action(context, Command::SearchToggleViewMode)),
        toggle_file_route: Some(context.routes.search_toggle_file),
        dismiss_hit_route: Some(context.routes.search_dismiss_hit),
        dismiss_file_route: Some(context.routes.search_dismiss_file),
    };
    let state = search::SearchEmitState {
        view_state: &context.shell.w6.search_view,
        hits: &converted_hits,
        snippets: &snippets,
        styles: Some(&context.styles.search_panel),
        actions,
    };
    search::emit_with_state(writer, context, &state);
}
