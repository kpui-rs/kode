// @author kongweiguang
#![deny(unsafe_code)]

//! IDEA-style Project Switcher backed by recent workspaces and the native folder picker.

use std::borrow::Cow;

use kode_core::recent_workspaces::RecentWorkspaceEntry;
use kpui::platform::PlatformCommand;
use kpui::prelude::{
    BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter, WindowId,
};

use super::super::common::RenderContext;
use crate::workbench_app::emit::scrollbar;
use crate::workbench_app::font_metrics::ui_char_width_px;
use super::terminal_menu::tr_or;
use crate::workbench_app::i18n::tr;

/// Fixed inner width of the recent-project list so the overlay scrollbar anchors deterministically.
pub(crate) const PROJECT_LIST_WIDTH_PX: f32 = 330.0;
const PROJECT_ROW_HEIGHT_PX: f32 = 48.0;
const PROJECT_ROW_GAP_PX: f32 = 2.0;
const PROJECT_ANCHOR_TOP_PX: f32 = 42.0;
const PROJECT_BOTTOM_MARGIN_PX: f32 = 12.0;
const PROJECT_CHROME_PX: f32 = 196.0;
/// Pixel budget available to the project name and path inside one two-line row.
const PROJECT_LABEL_BUDGET_PX: f32 = 272.0;
const PROJECT_NAME_FONT_PX: f32 = 13.0;
const PROJECT_PATH_FONT_PX: f32 = 12.0;

/// Required host bindings keep every visible Project Switcher action connected to a live route.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ProjectSwitcherRoutes {
    pub(crate) select_recent: kpui::prelude::Route<u64>,
    pub(crate) new_project: BoundAction,
    pub(crate) open_folder: BoundAction,
    pub(crate) clone_repo: BoundAction,
}

/// Builds the native asynchronous folder picker command for the Project Switcher.
#[must_use]
pub(crate) const fn open_folder_dialog_command(
    window: WindowId,
    request_id: u64,
) -> PlatformCommand {
    PlatformCommand::OpenFolderDialog { window, request_id }
}

/// Returns how many recent project rows fit inside the current viewport without clipping.
#[must_use]
pub(crate) fn project_visible_rows(viewport_height: f32) -> usize {
    if !viewport_height.is_finite() || viewport_height <= 0.0 {
        return 1;
    }
    let available =
        (viewport_height - PROJECT_ANCHOR_TOP_PX - PROJECT_BOTTOM_MARGIN_PX - PROJECT_CHROME_PX)
            .max(0.0);
    let pitch = PROJECT_ROW_HEIGHT_PX + PROJECT_ROW_GAP_PX;
    (((available + PROJECT_ROW_GAP_PX) / pitch).floor() as usize).max(1)
}

/// Returns the exact laid-out height of `rows` recent-project rows.
#[must_use]
pub(crate) fn project_list_height(rows: usize) -> f32 {
    if rows == 0 {
        return 0.0;
    }
    let count = rows as f32;
    count * PROJECT_ROW_HEIGHT_PX + (count - 1.0) * PROJECT_ROW_GAP_PX
}

/// Clamps the persisted project scroll row against the number of overflowing recent rows.
#[must_use]
pub(crate) fn clamp_project_popup_scroll(
    total: usize,
    visible_rows: usize,
    scroll: usize,
) -> usize {
    scroll.min(total.saturating_sub(visible_rows.max(1)))
}

/// Returns the bounded recent-project slice `[start..end)` for the current scroll offset.
#[must_use]
pub(crate) fn project_virtual_slice(
    total: usize,
    scroll_offset: usize,
    visible_rows: usize,
) -> std::ops::Range<usize> {
    let start = scroll_offset.min(total);
    let end = start.saturating_add(visible_rows.max(1)).min(total);
    start..end
}

/// Applies a fixed width (and optional fixed height) override to the last emitted node.
fn apply_list_bounds(writer: &mut SlotWriter, width_px: f32, height_px: Option<f32>) {
    let flags = if height_px.is_some() {
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H
    } else {
        LayoutOverrideFlags::FIXED_W
    };
    let height = height_px.unwrap_or(0.0);
    if let Ok(over) = LayoutOverride::new_checked(width_px, height, 0.0, 0.0, flags) {
        writer.set_layout_override(over);
    }
}

/// Applies the shared recent-project row height so virtual row pitch stays exact.
fn apply_row_height(writer: &mut SlotWriter) {
    if let Ok(over) = LayoutOverride::new_checked(
        0.0,
        PROJECT_ROW_HEIGHT_PX,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(over);
    }
}

/// Emits New Project, Open, Clone Repository, Current Project, and deduplicated Recent Projects.
pub(crate) fn emit_contents(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    menu: NodeKey,
    entries: &[RecentWorkspaceEntry],
    active_root: &str,
    routes: ProjectSwitcherRoutes,
) {
    let new_label = tr_or("explorer-project-new", "New Project…", "新建项目…");
    let open_label = tr("menubar-open");
    let clone_label = tr_or("explorer-project-clone", "Clone Repository…", "克隆仓库…");
    emit_header_action_row(
        writer,
        context,
        menu.child(10),
        crate::icons::KodeIcon::Plus,
        &new_label,
        routes.new_project,
    );
    emit_header_action_row(
        writer,
        context,
        menu.child(1),
        crate::icons::KodeIcon::FolderOpen,
        &open_label,
        routes.open_folder,
    );
    emit_header_action_row(
        writer,
        context,
        menu.child(11),
        crate::icons::KodeIcon::GitBranch,
        &clone_label,
        routes.clone_repo,
    );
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
    let recent: Vec<&RecentWorkspaceEntry> = entries
        .iter()
        .filter(|entry| !is_active_workspace(&entry.path, active_root))
        .collect();
    let total = recent.len();
    if total == 0 {
        let empty = tr("explorer-project-empty");
        writer.text_styled(menu.child(7), context.styles.text.dim, &empty);
        return;
    }
    emit_recent_list(writer, context, menu, &recent, routes);
}

/// Emits the viewport-bounded recent list plus its slim proportional overlay scrollbar.
fn emit_recent_list(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    menu: NodeKey,
    recent: &[&RecentWorkspaceEntry],
    routes: ProjectSwitcherRoutes,
) {
    let total = recent.len();
    let visible_rows = project_visible_rows(context.viewport.height.0);
    let offset =
        clamp_project_popup_scroll(total, visible_rows, context.shell.w6.project_popup_scroll);
    let window = project_virtual_slice(total, offset, visible_rows);
    let overflow = total > visible_rows;
    let list_node = menu.child(20);
    writer.begin_container(list_node, context.styles.shell.controls.project_text);
    apply_list_bounds(
        writer,
        PROJECT_LIST_WIDTH_PX,
        overflow.then(|| project_list_height(visible_rows)),
    );
    for absolute_index in window {
        let entry = recent[absolute_index];
        emit_workspace_row(
            writer,
            context,
            list_node.child(100 + absolute_index as u64),
            &entry.display_name,
            &entry.path,
            false,
            Some(routes.select_recent.bind(context.intern(&entry.path))),
        );
    }
    if overflow {
        let track_height = project_list_height(visible_rows);
        if let Some(thumb) = scrollbar::compute_thumb(offset, visible_rows, total, track_height) {
            let track_x = (PROJECT_LIST_WIDTH_PX - scrollbar::SCROLLBAR_TRACK_WIDTH_PX).max(0.0);
            scrollbar::emit_overlay_scrollbar(
                writer,
                &context.styles.scrollbar,
                list_node.child(900_000),
                thumb,
                track_x,
                track_height,
            );
        }
    }
    writer.end();
}

/// Emits one header action row (New Project / Open / Clone Repository) matching IDEA layout.
fn emit_header_action_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    icon: crate::icons::KodeIcon,
    label: &str,
    action: BoundAction,
) {
    writer.begin_container(node, context.styles.shell.controls.menu_item);
    writer.on_click(action);
    writer.a11y(SemanticRole::MenuItem, label);
    writer.icon_source(node.child(1), icon.source(), context.styles.text.muted);
    writer.text_styled(node.child(2), context.styles.text.body, label);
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
    apply_row_height(writer);
    if let Some(action) = action {
        writer.on_click(action);
    }
    writer.a11y(SemanticRole::ListItem, display_name);
    writer.begin_container(row.child(1), badge_styles.container);
    writer.text_styled(row.child(2), badge_styles.text, &badge.initials);
    writer.end();

    let text_column = row.child(3);
    writer.begin_container(text_column, context.styles.shell.controls.project_text);
    let name = truncate_to_px(
        display_name,
        PROJECT_LABEL_BUDGET_PX,
        PROJECT_NAME_FONT_PX,
        false,
    );
    let missing = !current && path_missing(path);
    let name_style = if current {
        context.styles.text.title
    } else if missing {
        // A stale recent path is dimmed (never deleted) so it reads as unavailable at a glance.
        context.styles.text.dim
    } else {
        context.styles.text.body
    };
    writer.text_styled(text_column.child(1), name_style, &name);
    let dimmed_path = truncate_path_from_left(path, PROJECT_LABEL_BUDGET_PX, PROJECT_PATH_FONT_PX);
    writer.text_styled(text_column.child(2), context.styles.text.dim, &dimmed_path);
    writer.end();
    writer.end();
}

/// Emits the shared one-pixel divider used between Project Switcher sections.
fn emit_separator(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.shell.controls.menu_separator);
    writer.end();
}

/// Normalizes separators, verbatim prefixes, and trailing slashes for workspace deduplication.
fn normalize_workspace_key(path: &str) -> String {
    let stripped = strip_windows_verbatim_prefix(path);
    let mut normalized = String::with_capacity(stripped.len());
    let mut prev_slash = false;
    for ch in stripped.chars() {
        let out = if ch == '\\' { '/' } else { ch };
        if out == '/' {
            if !prev_slash {
                normalized.push('/');
            }
            prev_slash = true;
        } else {
            normalized.push(out);
            prev_slash = false;
        }
    }
    normalized.trim_end_matches('/').to_owned()
}

/// Compares normalized path spellings (and canonical paths when distinct) to deduplicate Current.
fn is_active_workspace(path: &str, active_root: &str) -> bool {
    let candidate = normalize_workspace_key(path);
    let active = normalize_workspace_key(active_root);
    if candidate.eq_ignore_ascii_case(&active) {
        return true;
    }
    if candidate.is_empty() || active.is_empty() {
        return false;
    }
    match (
        std::fs::canonicalize(strip_windows_verbatim_prefix(path).as_ref()),
        std::fs::canonicalize(strip_windows_verbatim_prefix(active_root).as_ref()),
    ) {
        (Ok(left), Ok(right)) => normalize_workspace_key(&left.to_string_lossy())
            .eq_ignore_ascii_case(&normalize_workspace_key(&right.to_string_lossy())),
        _ => false,
    }
}

/// Reports whether a recent project's stored path is no longer present on disk.
///
/// Only a read-only `exists()` probe is performed; a stale entry is dimmed, never deleted.
fn path_missing(path: &str) -> bool {
    let display = strip_windows_verbatim_prefix(path);
    !std::path::Path::new(display.as_ref()).exists()
}

/// Truncates text by measured UI advances so neither ASCII nor CJK labels clip inside a row.
fn truncate_to_px(text: &str, max_px: f32, font_px: f32, keep_left: bool) -> String {
    let total: f32 = text
        .chars()
        .map(|ch| ui_char_width_px(font_px, ch.is_ascii()))
        .sum();
    if total <= max_px || !total.is_finite() || max_px <= 0.0 {
        return text.to_owned();
    }
    let ellipsis_width = ui_char_width_px(font_px, false);
    let budget = (max_px - ellipsis_width).max(0.0);
    if budget <= f32::EPSILON {
        return "…".to_owned();
    }
    let mut used = 0.0_f32;
    if keep_left {
        let mut tail: Vec<char> = Vec::new();
        for ch in text.chars().rev() {
            let width = ui_char_width_px(font_px, ch.is_ascii());
            if used + width > budget {
                break;
            }
            used += width;
            tail.push(ch);
        }
        tail.reverse();
        format!("…{}", tail.into_iter().collect::<String>())
    } else {
        let mut head = String::new();
        for ch in text.chars() {
            let width = ui_char_width_px(font_px, ch.is_ascii());
            if used + width > budget {
                break;
            }
            used += width;
            head.push(ch);
        }
        format!("{head}…")
    }
}

/// Truncates a long project path from the left after stripping any Windows verbatim prefix.
fn truncate_path_from_left(path: &str, max_px: f32, font_px: f32) -> String {
    let display_path = strip_windows_verbatim_prefix(path);
    truncate_to_px(display_path.as_ref(), max_px, font_px, true)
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
    use super::{
        clamp_project_popup_scroll, is_active_workspace, path_missing, project_list_height,
        project_virtual_slice, project_visible_rows, strip_windows_verbatim_prefix,
        truncate_path_from_left,
    };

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

    /// Recent projects scroll through a bounded window instead of clipping at the popup edge.
    #[test]
    fn project_switcher_slices_cleanly_by_scroll_and_strips_verbatim_paths() {
        assert!(project_visible_rows(820.0) >= 10);
        assert_eq!(project_visible_rows(200.0), 1);
        let visible = 12;
        assert_eq!(clamp_project_popup_scroll(40, visible, 30), 28);
        assert_eq!(project_virtual_slice(40, 7, visible), 7..19);
        assert_eq!(project_list_height(2), 98.0);
        assert!(is_active_workspace(r"\\?\C:\Repo\", r"C:\repo"));
        let display = truncate_path_from_left(r"\\?\C:\kong\projects\repo", 300.0, 12.0);
        assert!(!display.contains("\\\\?\\"));
        assert_eq!(display, r"C:\kong\projects\repo");
        assert!(crate::workbench_app::i18n::tr("menubar-open").ends_with('…'));
    }

    /// Deduplicates Current Project even when recent entries differ in slash style or casing.
    #[test]
    fn is_active_workspace_deduplicates_mixed_slashes_and_verbatim_prefixes() {
        assert!(is_active_workspace(
            r"C:\Users\dev\AppData\Local\Temp\kode-visual-sample",
            "C:/Users/dev/AppData/Local/Temp/kode-visual-sample/",
        ));
        assert!(is_active_workspace(
            r"\\?\C:\Users\dev\proj\",
            "c:/users/dev//proj",
        ));
        assert!(!is_active_workspace(r"C:\repo-a", r"C:\repo-b"));
    }

    /// Stale recent-project paths are detected (for dimming) without removing them from disk.
    #[test]
    fn detects_missing_recent_paths_for_dimming() {
        let missing = std::env::temp_dir().join(format!(
            "kode-b10-definitely-missing-{}",
            std::process::id()
        ));
        assert!(path_missing(&missing.to_string_lossy()));
        assert!(!path_missing(env!("CARGO_MANIFEST_DIR")));
    }
}
