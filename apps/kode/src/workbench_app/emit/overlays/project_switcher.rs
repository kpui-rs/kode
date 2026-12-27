// @author kongweiguang
#![deny(unsafe_code)]

//! IDEA-style Project Switcher backed by recent workspaces and the native folder picker.

use std::borrow::Cow;

use kode_core::recent_workspaces::RecentWorkspaceEntry;
use kpui::platform::PlatformCommand;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter, WindowId};

use super::super::common::RenderContext;
use crate::workbench_app::i18n::tr;

const MAX_PROJECT_NAME_CHARS: usize = 28;
const MAX_PROJECT_PATH_CHARS: usize = 48;

/// Required host bindings keep every visible Project Switcher action connected to a live route.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ProjectSwitcherRoutes {
    pub(crate) select_recent: kpui::prelude::Route<u64>,
    pub(crate) open_folder: BoundAction,
}

/// Builds the native asynchronous folder picker command for the Project Switcher.
#[must_use]
pub(crate) const fn open_folder_dialog_command(
    window: WindowId,
    request_id: u64,
) -> PlatformCommand {
    PlatformCommand::OpenFolderDialog { window, request_id }
}

/// Emits Open, Current Project, and Recent Projects sections in IDEA's two-line row layout.
pub(crate) fn emit_contents(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    menu: NodeKey,
    entries: &[RecentWorkspaceEntry],
    active_root: &str,
    routes: ProjectSwitcherRoutes,
) {
    emit_open_folder_row(writer, context, menu.child(1), routes.open_folder);
    emit_separator(writer, context, menu.child(2));

    let current_heading = tr("explorer-project-current-heading");
    writer.text_styled(menu.child(3), context.styles.text.dim, &current_heading);
    emit_workspace_row(
        writer,
        context,
        menu.child(4),
        &context.view.title,
        active_root,
        true,
        None,
    );
    emit_separator(writer, context, menu.child(5));

    let recent_heading = tr("explorer-project-recent");
    writer.text_styled(menu.child(6), context.styles.text.dim, &recent_heading);
    let mut visible_index = 0_u64;
    for entry in entries
        .iter()
        .filter(|entry| !is_active_workspace(&entry.path, active_root))
    {
        emit_workspace_row(
            writer,
            context,
            menu.child(10 + visible_index),
            &entry.display_name,
            &entry.path,
            false,
            Some(routes.select_recent.bind(context.intern(&entry.path))),
        );
        visible_index = visible_index.saturating_add(1);
    }
    if visible_index == 0 {
        let empty = tr("explorer-project-empty");
        writer.text_styled(menu.child(7), context.styles.text.dim, &empty);
    }
}

/// Emits the Open... action with the folder icon and its native folder-picker route.
fn emit_open_folder_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    action: BoundAction,
) {
    let label = tr("menubar-open");
    writer.begin_container(node, context.styles.shell.controls.menu_item);
    writer.on_click(action);
    writer.a11y(SemanticRole::MenuItem, &label);
    writer.icon_source(
        node.child(1),
        crate::icons::KodeIcon::FolderOpen.source(),
        context.styles.text.muted,
    );
    writer.text_styled(node.child(2), context.styles.text.body, &label);
    writer.end();
}

/// Emits a colored project badge, bold name, and left-truncated full path.
fn emit_workspace_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    display_name: &str,
    path: &str,
    current: bool,
    action: Option<BoundAction>,
) {
    let badge = kode_core::derive_project_badge(display_name);
    let badge_styles = context.styles.shell.project_badges[usize::from(badge.color_slot)];
    writer.begin_container(row, context.styles.shell.controls.project_row);
    if let Some(action) = action {
        writer.on_click(action);
    }
    writer.a11y(SemanticRole::ListItem, display_name);
    writer.begin_container(row.child(1), badge_styles.container);
    writer.text_styled(row.child(2), badge_styles.text, &badge.initials);
    writer.end();

    let text_column = row.child(3);
    writer.begin_container(text_column, context.styles.shell.controls.project_text);
    let name = truncate_display_name(display_name, MAX_PROJECT_NAME_CHARS);
    let name_style = if current {
        context.styles.text.title
    } else {
        context.styles.text.body
    };
    writer.text_styled(text_column.child(1), name_style, &name);
    let dimmed_path = truncate_path_from_left(path, MAX_PROJECT_PATH_CHARS);
    writer.text_styled(text_column.child(2), context.styles.text.dim, &dimmed_path);
    writer.end();
    writer.end();
}

/// Emits the shared one-pixel divider used between Project Switcher sections.
fn emit_separator(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.shell.controls.menu_separator);
    writer.end();
}

/// Compares normalized path spellings so the active workspace is excluded from Recent Projects.
fn is_active_workspace(path: &str, active_root: &str) -> bool {
    path.trim_end_matches(['/', '\\'])
        .eq_ignore_ascii_case(active_root.trim_end_matches(['/', '\\']))
}

/// Truncates a long project name at a Unicode scalar boundary.
fn truncate_display_name(name: &str, max_chars: usize) -> String {
    let mut chars = name.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

/// Truncates a long project path after stripping any Windows verbatim prefix for display only.
fn truncate_path_from_left(path: &str, max_chars: usize) -> String {
    let display_path = strip_windows_verbatim_prefix(path);
    let path = display_path.as_ref();
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= max_chars {
        return path.to_owned();
    }
    let suffix: String = chars
        .iter()
        .skip(chars.len().saturating_sub(max_chars.saturating_sub(1)))
        .copied()
        .collect();
    format!("…{suffix}")
}

/// Removes Windows verbatim path syntax without changing the stored or opened path.
fn strip_windows_verbatim_prefix(path: &str) -> Cow<'_, str> {
    if let Some(rest) = strip_ascii_prefix(path, r"\\?\UNC\") {
        return Cow::Owned(format!(r"\\{rest}"));
    }
    if let Some(rest) = strip_ascii_prefix(path, "//?/UNC/") {
        return Cow::Owned(format!("//{rest}"));
    }
    if let Some(rest) = path.strip_prefix(r"\\?\") {
        return Cow::Borrowed(rest);
    }
    if let Some(rest) = path.strip_prefix("//?/") {
        return Cow::Borrowed(rest);
    }
    Cow::Borrowed(path)
}

/// Matches an ASCII prefix without treating UNC casing as significant.
fn strip_ascii_prefix<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    let head = path.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        path.get(prefix.len()..)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::strip_windows_verbatim_prefix;

    /// Keeps display paths readable while leaving ordinary and UNC roots intact.
    #[test]
    fn strips_windows_verbatim_prefix_for_display() {
        assert_eq!(strip_windows_verbatim_prefix(r"\\?\C:\repo"), r"C:\repo");
        assert_eq!(strip_windows_verbatim_prefix("//?/C:/repo"), "C:/repo");
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\UNC\server\share"),
            r"\\server\share"
        );
    }
}
