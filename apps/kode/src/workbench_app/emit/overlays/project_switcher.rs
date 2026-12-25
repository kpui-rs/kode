// @author kongweiguang
#![allow(
    dead_code,
    reason = "Standalone popup entry point retained alongside menu::emit_project_switcher"
)]

//! Topbar Project Switcher popup backed by `kode_core::RecentWorkspaces` and `OpenFolderDialog`.
//!
//! Integration Owner wiring:
//! - Add `pub(crate) mod project_switcher;` in `apps/kode/src/workbench_app/emit/overlays.rs`.
//! - Route `PopupKind::Project` inside `emit/overlays/menu.rs` to
//!   `super::project_switcher::emit(...)`.
//! - On `open_folder` click, push `open_folder_dialog_command(state.window_id, req_id)` into
//!   `state.pending_commands`.

use kode_core::RecentWorkspaceEntry;
use kpui::platform::PlatformCommand;
use kpui::prelude::{BoundAction, IconId, NodeKey, Route, SemanticRole, SlotWriter, WindowId};

use super::super::common::{RenderContext, command_action, key, spacer};
use super::context_menu::{AnchorSlot, emit_anchored_popup};
use crate::explorer::recent::{RecentProjectsService, format_dimmed_path, is_active_workspace};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;

const MAX_DISPLAY_NAME_CHARS: usize = 18;
const MAX_DIMMED_PATH_CHARS: usize = 18;

/// Interactive bindings supplied by the host shell when rendering the Project Switcher.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ProjectSwitcherRoutes {
    /// Route invoked with an interned workspace path when a recent entry is clicked.
    pub(crate) select_recent: Option<Route<u64>>,
    /// Action invoked when the "Open Folder..." row triggers `PlatformCommand::OpenFolderDialog`.
    pub(crate) open_folder: Option<BoundAction>,
    /// Action invoked when clicking outside the popup scrim.
    pub(crate) dismiss: BoundAction,
}

/// Builds the asynchronous native folder picker command for the Project Switcher.
#[must_use]
pub(crate) const fn open_folder_dialog_command(
    window: WindowId,
    request_id: u64,
) -> PlatformCommand {
    PlatformCommand::OpenFolderDialog { window, request_id }
}

/// Emits the anchored Project Switcher popup card listing recent workspaces and Open Folder.
pub(crate) fn emit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    recent: &RecentProjectsService,
    active_root: &str,
    routes: ProjectSwitcherRoutes,
) {
    let scrim = key("kode/project_switcher/scrim");
    let menu = key("kode/project_switcher/menu");
    let slot = AnchorSlot::LeftCard(context.styles.shell.controls.popup_anchor_project);
    emit_anchored_popup(
        writer,
        context,
        scrim,
        menu,
        slot,
        routes.dismiss,
        |writer| {
            emit_contents(writer, context, menu, recent.entries(), active_root, routes);
        },
    );
}

/// Emits the switcher header, recent-project rows, divider action, and workspace utility items.
pub(crate) fn emit_contents(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    menu: NodeKey,
    entries: &[RecentWorkspaceEntry],
    active_root: &str,
    routes: ProjectSwitcherRoutes,
) {
    emit_header(writer, context, menu.child(1));
    emit_open_folder_row(writer, context, menu.child(2), routes.open_folder);

    if entries.is_empty() {
        let empty = menu.child(10);
        let label = tr("explorer-project-empty");
        writer.container(empty, context.styles.shell.controls.menu_item, |writer| {
            writer.text_styled(empty.child(1), context.styles.text.dim, &label);
        });
    } else {
        let recent_label = tr("explorer-project-recent");
        writer.text_styled(menu.child(9), context.styles.text.dim, &recent_label);
        for (index, entry) in entries.iter().enumerate() {
            let active = is_active_workspace(&entry.path, active_root);
            emit_recent_row(
                writer,
                context,
                menu.child(10 + index as u64),
                entry,
                active,
                routes.select_recent,
            );
        }
    }

    emit_utility_actions(writer, context, menu.child(40));
}

/// Emits the popup title header showing the switcher title and current workspace name.
fn emit_header(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.container(node, context.styles.shell.dock.header, |writer| {
        let title = tr("explorer-project-switch");
        writer.icon(node.child(1), IconId::Project, context.styles.text.accent);
        writer.text_styled(node.child(2), context.styles.text.title, &title);
        spacer(writer, context, node.child(3));
        writer.text_styled(
            node.child(4),
            context.styles.text.dim,
            &context.view.title,
        );
    });
}

/// Emits the primary Open Folder row that launches `PlatformCommand::OpenFolderDialog`.
fn emit_open_folder_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    open_folder: Option<BoundAction>,
) {
    let action = open_folder.unwrap_or_else(|| command_action(context, Command::Noop));
    let a11y_label = tr("cmd-file-open-folder");
    let display_label = tr("common-open-folder-ellipsis");
    writer.begin_container(node, context.styles.shell.controls.menu_item);
    writer.on_click(action);
    writer.a11y(SemanticRole::MenuItem, &a11y_label);
    writer.icon(
        node.child(1),
        IconId::FolderOpen,
        context.styles.text.accent,
    );
    writer.text_styled(node.child(2), context.styles.text.body, &display_label);
    writer.end();
}

/// Emits one recent workspace row with display name, dimmed path, and active badge.
fn emit_recent_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    entry: &RecentWorkspaceEntry,
    active: bool,
    select_recent: Option<Route<u64>>,
) {
    let path_id = context.intern(&entry.path);
    let container_style = if active {
        context.styles.shell.dock.tree_row_selected
    } else {
        context.styles.shell.controls.menu_item
    };
    let display_name = truncate_display_name(&entry.display_name, MAX_DISPLAY_NAME_CHARS);
    writer.begin_container(row, container_style);
    if !active && let Some(route) = select_recent {
        writer.on_click(route.bind(path_id));
    }
    writer.a11y(SemanticRole::ListItem, &entry.display_name);
    writer.icon(
        row.child(1),
        IconId::Folder,
        if active {
            context.styles.text.accent
        } else {
            context.styles.text.muted
        },
    );
    writer.text_styled(
        row.child(2),
        if active {
            context.styles.text.accent
        } else {
            context.styles.text.body
        },
        &display_name,
    );
    spacer(writer, context, row.child(3));
    if active {
        let current = tr("explorer-project-current");
        writer.text_styled(row.child(4), context.styles.text.accent, &current);
    } else if entry.display_name.chars().count() <= 14 {
        let dimmed = format_dimmed_path(&entry.path, MAX_DIMMED_PATH_CHARS);
        writer.text_styled(row.child(5), context.styles.text.dim, &dimmed);
    }
    writer.end();
}

/// Emits quick refresh and settings entries below the recent workspaces list.
fn emit_utility_actions(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let refresh = node.child(1);
    let refresh_label = tr("common-refresh-workspace");
    writer.begin_container(refresh, context.styles.shell.controls.menu_item);
    writer.on_click(command_action(context, Command::RefreshExplorer));
    writer.a11y(SemanticRole::MenuItem, &refresh_label);
    writer.icon(refresh.child(1), IconId::Refresh, context.styles.text.muted);
    writer.text_styled(refresh.child(2), context.styles.text.body, &refresh_label);
    writer.end();

    let settings = node.child(2);
    let settings_label = tr("cmd-view-settings");
    writer.begin_container(settings, context.styles.shell.controls.menu_item);
    writer.on_click(command_action(context, Command::ToggleSettings));
    writer.a11y(SemanticRole::MenuItem, &settings_label);
    writer.icon(
        settings.child(1),
        IconId::Settings,
        context.styles.text.muted,
    );
    writer.text_styled(settings.child(2), context.styles.text.body, &settings_label);
    writer.end();
}

/// Truncates long project names cleanly at a Unicode scalar boundary inside the switcher card.
fn truncate_display_name(name: &str, max_chars: usize) -> String {
    let mut chars = name.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}
