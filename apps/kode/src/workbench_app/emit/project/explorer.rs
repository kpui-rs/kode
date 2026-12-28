// @author kongweiguang

//! Real Explorer tree rows with compact dirs, 1px indent guides, file-type tints, and Git status.

use crate::icons::KodeIcon;
use kode_core::workspace::GitFileStatus;
use kpui::prelude::{BoundAction, Route, SemanticExpandState, SemanticRole, SlotWriter, StyleId};
use kpui::types::{LayoutOverride, LayoutOverrideFlags};

use super::super::common::{RenderContext, git_style, key};
use crate::explorer::is_dirty_status;

use crate::theme::metrics::{LEFT_DOCK, TREE_INDENT, TREE_ROW as ROW_HEIGHT_PX};
use crate::workbench_app::chrome::tokens::{CONTROL_GAP, FILE_ICON_GRID_PX, font_scale, spacing};
use crate::workbench_app::font_metrics::{text_width_px, truncate_prefix_with_ellipsis};

mod label;
use label::{emit_indent_guides, fitted_row_label};

/// Emits the viewport-bounded Explorer slice without secondary-click context routing.
#[allow(
    dead_code,
    reason = "Convenience wrapper kept for tests and embedded views"
)]
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    emit_with_context_menu(writer, context, None);
}

/// Emits the Explorer tree with an optional secondary-click route for context menus.
///
/// Integration Owner can pass `Some(context.routes.explorer_context_menu)` once the route is
/// registered in `messages.rs`.
pub(crate) fn emit_with_context_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    secondary_route: Option<Route<u64>>,
) {
    let node = key("kode/project/tree");
    let rows = &context.view.explorer_rows;
    let filter_open = context.shell.w6.explorer_filter_open;
    let filter_query = context.shell.w6.explorer_filter_query.as_str();
    let visible_rows = crate::explorer::viewport::visible_rows(
        context.view.pane_heights, context.viewport.height.0, context.drawer,
        context.diff_toolbar, filter_open,
    );
    let track_height_px = (visible_rows as f32 * ROW_HEIGHT_PX).max(0.0);
    let mut overlay_thumb = crate::workbench_app::emit::scrollbar::compute_thumb(
        context.view.explorer_scroll_offset,
        visible_rows,
        context.view.explorer_total_rows,
        track_height_px,
    );
    if let Some(thumb) = overlay_thumb.as_mut() {
        let fraction = context.view.explorer_intra_row_offset_px / ROW_HEIGHT_PX;
        thumb.top_px = ((context.view.explorer_scroll_offset as f32 + fraction)
            / thumb.max_offset.max(1) as f32 * thumb.max_travel_px)
            .clamp(0.0, thumb.max_travel_px);
    }

    writer.begin_container(node, context.styles.shell.dock.body);
    let tree_a11y = crate::workbench_app::i18n::tr("explorer-tree-a11y");
    writer.a11y(SemanticRole::Tree, &tree_a11y);
    {
        if filter_open {
            emit_inline_filter_bar(writer, context, node.child(20), filter_query, context.view.explorer_total_rows);
        }
        if rows.is_empty() {
            let empty_key = if filter_open && !filter_query.trim().is_empty() {
                "explorer-filter-empty"
            } else {
                "explorer-tree-empty"
            };
            let empty = crate::workbench_app::i18n::tr(empty_key);
            writer.text_styled(node.child(1), context.styles.text.dim, &empty);
        }
        for (index, row) in rows.iter().enumerate() {
            let intra = context.view.explorer_intra_row_offset_px;
            let overlay_y = (intra > 0.0).then(|| {
                crate::explorer::viewport::filter_height_px(filter_open)
                    + index as f32 * ROW_HEIGHT_PX - intra
            });
            emit_row(writer, context, row, secondary_route, overlay_y);
        }
        if let Some(thumb) = overlay_thumb {
            let live_left_w = left_dock_width_px(context);
            let track_x = (live_left_w
                - crate::workbench_app::emit::scrollbar::SCROLLBAR_TRACK_WIDTH_PX)
                .max(0.0);
            crate::workbench_app::emit::scrollbar::emit_overlay_scrollbar(
                writer,
                &context.styles.scrollbar,
                node.child(999),
                thumb,
                track_x,
                track_height_px,
            );
        }
    }
    writer.end();
}

/// Mirrors the live left-dock width used by Explorer rows and overlay scrollbars.
fn left_dock_width_px(context: &RenderContext<'_>) -> f32 {
    context.w10.map_or(LEFT_DOCK, |w10| {
        let vis = crate::workbench_app::shell_state::SideDockVisibility {
            left: context.left_visible,
            right: context.right_visible,
        };
        w10.layout_prefs
            .effective_left_width(context.viewport.width.0, vis)
    })
}

/// Emits the inline Explorer file filter bar (`FT-09`) with focus, match count, and clear button.
fn emit_inline_filter_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    bar_node: kpui::prelude::NodeKey,
    query: &str,
    match_count: usize,
) {
    use crate::workbench_app::messages::explorer_drag::{encode_filter_clear, encode_filter_focus};
    let placeholder = crate::workbench_app::i18n::tr("explorer-filter-placeholder");
    let clear_label = crate::workbench_app::i18n::tr("explorer-filter-clear");
    writer.container(bar_node, context.styles.shell.editor.rename_input, |writer| {
        writer.on_click(context.routes.explorer_drag.bind(encode_filter_focus()));
        writer.a11y(SemanticRole::TextBox, &placeholder);
        writer.a11y_value(query);
        if query.is_empty() {
            writer.text_styled(bar_node.child(1), context.styles.text.dim, &placeholder);
        } else {
            writer.text_styled(bar_node.child(1), context.styles.text.body, query);
        }
        super::super::common::spacer(writer, context, bar_node.child(2));
        if !query.trim().is_empty() {
            let count_text = match_count.to_string();
            writer.text_styled(bar_node.child(3), context.styles.text.dim, &count_text);
        }
        super::super::common::icon_button_a11y(
            writer,
            bar_node.child(4),
            context.styles.shell.controls.header_icon_button,
            KodeIcon::Close,
            context.styles.text.muted,
            context.routes.explorer_drag.bind(encode_filter_clear()),
            (SemanticRole::Button, &clear_label),
        );
    });
}

/// Emits one compacted Explorer tree row with indent guides, icon tint, and Git indicator.
#[allow(
    clippy::too_many_lines,
    reason = "Row emission keeps label fit, guides, icon, and badge in one place"
)]
fn emit_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: &crate::explorer::ExplorerRow,
    secondary_route: Option<Route<u64>>,
    overlay_y: Option<f32>,
) {
    let row_node = kpui::prelude::NodeKey::from_row(row.key);
    let directory = row.has_children;
    let path_id = context.intern(&row.path);
    let action = context.routes.explorer_drag.bind(
        crate::workbench_app::messages::explorer_drag::encode_row_click(path_id, directory),
    );
    let secondary = secondary_route.map(|route| route.bind(path_id));
    let is_drop_hover = directory
        && context.shell.w6.explorer_drag_hover.as_deref() == Some(row.path.as_str());
    let style = if row.selected || is_drop_hover {
        context.styles.shell.dock.tree_row_selected
    } else {
        context.styles.shell.dock.tree_row
    };
    let label_style = file_label_style(context, &row.label, row.status);
    let entry_kind = if !directory {
        crate::icons::file_icons::EntryKind::File
    } else if row.expanded {
        crate::icons::file_icons::EntryKind::FolderExpanded
    } else {
        crate::icons::file_icons::EntryKind::FolderCollapsed
    };
    let (entry_icon_src, entry_icon_style) = crate::icons::theme::resolve_entry_icon(
        context.shell.settings.v5.icon_theme.as_str(),
        context.styles,
        &row.label,
        entry_kind,
    );
    let expand_state = if !directory {
        SemanticExpandState::Leaf
    } else if row.expanded {
        SemanticExpandState::Expanded
    } else {
        SemanticExpandState::Collapsed
    };
    let (label_text, label_full) = fitted_row_label(context, row);
    let a11y_name = if label_full.is_empty() {
        row.label.as_str()
    } else {
        label_full.as_str()
    };
    writer.row(row.key, style, |writer| {
        if let Some(y) = overlay_y
            && let Ok(geometry) = LayoutOverride::new_checked(
                0.0, 0.0, 0.0, y, LayoutOverrideFlags::OVERLAY_OFFSET,
            )
        {
            writer.set_layout_override(geometry);
        }
        writer.on_click(action);
        bind_row_drag_events(writer, context, path_id, directory);
        bind_row_secondary_click(writer, secondary);
        writer.a11y(SemanticRole::TreeItem, a11y_name);
        writer.a11y_expand_state(expand_state);
        emit_indent_guides(writer, context, row_node, row.depth, row.selected);
        if directory {
            let chevron = if row.expanded {
                KodeIcon::ChevronDown
            } else {
                KodeIcon::ChevronRight
            };
            let node = row_node.child(2);
            writer.begin_container(node, context.styles.shell.controls.header_icon_button);
            if let Ok(geometry) = LayoutOverride::new_checked(
                TREE_INDENT, ROW_HEIGHT_PX, 0.0, 0.0,
                LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
            ) {
                writer.set_layout_override(geometry);
            }
            writer.on_click(context.routes.toggle_dir.bind(path_id));
            writer.a11y(SemanticRole::Button, &row.label);
            writer.icon_source(node.child(1), chevron.source(), context.styles.text.dim);
            writer.end();
        }
        writer.icon_source(row_node.child(3), entry_icon_src, entry_icon_style);
        writer.text_styled(row_node.child(4), label_style, &label_text);
        if let Some(path) = root_row_display_path(context, row) {
            writer.text_styled(row_node.child(7), context.styles.text.dim, &path);
        }
        super::super::common::spacer(writer, context, row_node.child(6));
        emit_row_git_indicator(writer, context, row_node, row);
    });
}

/// Attaches pointer capture drag-begin, release, and directory hover hooks on one row.
fn bind_row_drag_events(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    path_id: u64,
    directory: bool,
) {
    use crate::workbench_app::messages::explorer_drag::{
        encode_drag_begin, encode_drag_hover, encode_drag_hover_clear, encode_drag_release,
    };
    let route = context.routes.explorer_drag;
    writer.on_pointer_down(route.bind(encode_drag_begin(path_id)));
    writer.on_pointer_up(route.bind(encode_drag_release()));
    if directory {
        writer.on_pointer_enter(route.bind(encode_drag_hover(path_id)));
        writer.on_pointer_leave(route.bind(encode_drag_hover_clear(path_id)));
    }
}

/// Attaches a secondary-click context-menu binding when a route action is supplied.
pub(crate) fn bind_row_secondary_click(
    writer: &mut SlotWriter,
    secondary_action: Option<BoundAction>,
) {
    if let Some(action) = secondary_action {
        writer.on_secondary_click(action);
    }
}

/// Returns the cleaned, dimmed workspace path rendered beside a depth-0 root folder row.
fn root_row_display_path(context: &RenderContext<'_>, row: &crate::explorer::ExplorerRow) -> Option<String> {
    let path = root_row_display_path_parts(row.depth, &row.path, context.workspace_root)?;
    let budget = root_path_budget_px(context, &row.label);
    Some(truncate_prefix_with_ellipsis(
        &path,
        budget,
        font_scale().sm().0,
    ))
}

/// Reserves chevron, icon, label, row padding, and trailing indicator widths before the path.
fn root_path_budget_px(context: &RenderContext<'_>, label: &str) -> f32 {
    let sp = spacing();
    let label_w = text_width_px(label, font_scale().base().0);
    let fixed = sp.s6().0 * 2.0
        + TREE_INDENT
        + FILE_ICON_GRID_PX
        + CONTROL_GAP.0 * 3.0
        + 16.0
        + 4.0;
    (left_dock_width_px(context) - fixed - label_w).max(0.0)
}

/// Resolves a root-row display path without exposing Windows verbatim prefixes to the UI.
fn root_row_display_path_parts(depth: u16, row_path: &str, workspace_root: &str) -> Option<String> {
    if depth != 0 {
        return None;
    }
    let raw = if row_path.is_empty() { workspace_root } else { row_path };
    let cleaned = strip_windows_verbatim_prefix(raw);
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Removes `\\?\` / `//?/` verbatim prefixes from a display-only workspace path.
fn strip_windows_verbatim_prefix(path: &str) -> String {
    if let Some(rest) = strip_ascii_prefix(path, r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = strip_ascii_prefix(path, "//?/UNC/") {
        return format!("//{rest}");
    }
    if let Some(rest) = path.strip_prefix(r"\\?\") {
        return rest.to_owned();
    }
    if let Some(rest) = path.strip_prefix("//?/") {
        return rest.to_owned();
    }
    path.to_owned()
}

/// Matches an ASCII path prefix without treating UNC casing as significant.
fn strip_ascii_prefix<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    let head = path.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| path.get(prefix.len()..))
        .flatten()
}

/// Emits a file badge or upward-propagated parent directory dirty blue dot `•`.
fn emit_row_git_indicator(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: kpui::prelude::NodeKey,
    row: &crate::explorer::ExplorerRow,
) {
    if let Some(text) = row.badge {
        writer.text_static(parent.child(5), git_style(context, row.status), text);
    } else if row.has_children
        && (row.dirty_descendant
            || is_dirty_status(row.status)
            || has_dirty_git_descendant(context, &row.path))
    {
        writer.text_static(parent.child(5), context.styles.text.accent, "•");
    }
}

/// Checks live Git status entries so collapsed parent folders (e.g. `src`) show a dirty dot.
fn has_dirty_git_descendant(context: &RenderContext<'_>, dir_path: &str) -> bool {
    dir_has_dirty_git_entry(
        &context.view.commit_folders,
        &context.view.commit_entries,
        dir_path,
    )
}

/// Pure helper checking whether any uncommitted Git change sits under `dir_path`.
pub(crate) fn dir_has_dirty_git_entry(
    commit_folders: &std::collections::BTreeMap<String, kode_git::FolderStateSummary>,
    commit_entries: &[kode_git::ChangeTreeEntry],
    dir_path: &str,
) -> bool {
    let normalized = dir_path.replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    if trimmed.is_empty() {
        return !commit_entries.is_empty();
    }
    if commit_folders.contains_key(trimmed) {
        return true;
    }
    commit_entries.iter().any(|entry| {
        let p = entry.path().replace('\\', "/");
        p.starts_with(trimmed) && p.as_bytes().get(trimmed.len()) == Some(&b'/')
    })
}

/// Returns whether a filename should render dimmed regardless of Git status.
fn is_dimmed_filename(label: &str) -> bool {
    label.eq_ignore_ascii_case(".gitignore")
}

/// Applies dimmed styling for `.gitignore` / ignored files and Git status tints for changes.
fn file_label_style(context: &RenderContext<'_>, label: &str, status: GitFileStatus) -> StyleId {
    if is_dimmed_filename(label) || status == GitFileStatus::Ignored {
        return context.styles.text.dim;
    }
    match status {
        GitFileStatus::Clean => context.styles.text.body,
        _ => git_style(context, status),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_explorer_file_extensions_consistently() {
        use crate::icons::file_icons::{EntryKind, FileIconKind, classify_entry_icon};
        assert_eq!(classify_entry_icon("main.rs", EntryKind::File), FileIconKind::Rust);
        assert_eq!(classify_entry_icon("Cargo.toml", EntryKind::File), FileIconKind::Cargo);
        assert_eq!(classify_entry_icon("settings.json", EntryKind::File), FileIconKind::Json);
        assert_eq!(classify_entry_icon("ci.yaml", EntryKind::File), FileIconKind::Yaml);
        assert_eq!(classify_entry_icon("README.md", EntryKind::File), FileIconKind::Markdown);
        assert_eq!(classify_entry_icon("app.tsx", EntryKind::File), FileIconKind::TypeScriptReact);
        assert_eq!(classify_entry_icon("index.js", EntryKind::File), FileIconKind::JavaScript);
        assert_eq!(classify_entry_icon("App.java", EntryKind::File), FileIconKind::Jvm);
        assert_eq!(classify_entry_icon("Main.kt", EntryKind::File), FileIconKind::Jvm);
        assert_eq!(classify_entry_icon("pom.xml", EntryKind::File), FileIconKind::Html);
        assert_eq!(classify_entry_icon(".gitignore", EntryKind::File), FileIconKind::Git);
        assert_eq!(classify_entry_icon("LICENSE", EntryKind::File), FileIconKind::License);
    }

    #[test]
    fn explorer_root_rows_show_cleaned_workspace_path_only_at_depth_zero() {
        assert_eq!(
            root_row_display_path_parts(0, "", r"\\?\C:\kong\kode"),
            Some(r"C:\kong\kode".to_owned())
        );
        assert_eq!(
            root_row_display_path_parts(0, "//?/C:/kong/kode", r"C:\primary"),
            Some("C:/kong/kode".to_owned())
        );
        assert_eq!(root_row_display_path_parts(1, "src", r"C:\kong\kode"), None);
        assert!(!strip_windows_verbatim_prefix(r"\\?\C:\kong\kode").contains(r"\\?\"));
    }

    #[test]
    fn explorer_rows_use_idea_22px_compact_metrics() {
        assert!((ROW_HEIGHT_PX - 22.0).abs() < f32::EPSILON);
        assert!((TREE_INDENT - 16.0).abs() < f32::EPSILON);
    }

    #[test]
    fn marks_gitignore_as_dimmed_filename() {
        assert!(is_dimmed_filename(".gitignore"));
        assert!(is_dimmed_filename(".GITIGNORE"));
        assert!(!is_dimmed_filename("main.rs"));
    }

    #[test]
    fn indent_guide_override_dimensions_are_valid() {
        let flags = LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H;
        let rail = LayoutOverride::new_checked(
            crate::workbench_app::chrome::tokens::INDENT_RAIL_WIDTH_PX,
            ROW_HEIGHT_PX,
            0.0,
            0.0,
            flags,
        )
        .unwrap_or_else(|e| panic!("rail override invalid: {e}"));
        assert!((rail.width_px() - 1.0).abs() < f32::EPSILON);
        assert!((rail.height_px() - ROW_HEIGHT_PX).abs() < f32::EPSILON);
    }

    #[test]
    fn overlay_scrollbar_anchors_to_right_edge_of_explorer_viewport() {
        let track_w = crate::workbench_app::emit::scrollbar::SCROLLBAR_TRACK_WIDTH_PX;
        let thumb_w = crate::workbench_app::emit::scrollbar::SCROLLBAR_THUMB_WIDTH_PX;
        assert!((track_w - 12.0).abs() < f32::EPSILON);
        assert!((thumb_w - 6.0).abs() < f32::EPSILON);
        let track_x = LEFT_DOCK - track_w;
        assert!((track_x + track_w - LEFT_DOCK).abs() < f32::EPSILON);
        let thumb = crate::workbench_app::emit::scrollbar::compute_thumb(0, 20, 200, 520.0)
            .unwrap_or_else(|| panic!("expected overflow thumb"));
        assert!(thumb.height_px >= 24.0);
    }

    #[test]
    fn explorer_indent_guides_use_dedicated_guide_style_only() {
        let source = include_str!("explorer/label.rs");
        let thumb = concat!("scrollbar", "_thumb");
        let track = concat!("scrollbar", "_track");
        assert!(
            !source.contains(thumb),
            "indent guides must never reuse the scrollbar thumb style"
        );
        assert!(
            !source.contains(track),
            "indent guides must never reuse the scrollbar track style"
        );
        assert!(
            source.contains("editor.indent_guide"),
            "indent guides must use the dedicated editor indent-guide color"
        );
    }

    #[test]
    fn explorer_rows_select_with_rectangular_not_rounded_backgrounds() {
        // B1/B5: list rows are sharp full-width rectangles, never rounded pills.
        assert!((crate::workbench_app::chrome::tokens::RADIUS_LIST_ROW).abs() < f32::EPSILON);
    }
}
