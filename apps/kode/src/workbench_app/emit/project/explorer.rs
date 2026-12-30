// @author kongweiguang

//! Real Explorer tree rows with compact dirs, 1px indent guides, file-type tints, and Git status.

use crate::icons::KodeIcon;
use kpui::prelude::{BoundAction, Route, SemanticExpandState, SemanticRole, SlotWriter};
use kpui::types::{LayoutOverride, LayoutOverrideFlags};

use super::super::common::{RenderContext, key};
use crate::theme::metrics::{LEFT_DOCK, TREE_INDENT, TREE_ROW as ROW_HEIGHT_PX};
use crate::workbench_app::chrome::tokens::{FILE_ICON_GRID_PX, UI_FONT};

mod git_dir_status;
mod inline_widgets;
mod label;
pub(crate) mod new_popup;
mod row_helpers;
pub(crate) mod view_options;

pub(crate) use self::inline_widgets::{
    InlineNameMirror, drag_impact_hash, set_cut_paths_mirror, set_drag_active_mirror,
    set_drag_copy_mirror, set_drag_hover_invalid_mirror, set_inline_name_mirror,
    set_speed_search_badge_mirror,
};
#[cfg(test)]
pub(crate) use self::inline_widgets::{
    drop_target_colors, has_cut_path_mirror_for_test, has_inline_name_mirror_for_test,
};
use self::inline_widgets::{
    emit_drag_copy_badge, emit_drop_target_highlight, emit_inline_name_input,
    emit_speed_search_badge, is_cut_row, is_drag_active, is_drag_copy_active,
    is_drag_hover_invalid, snapshot_inline_name, snapshot_speed_search_badge,
    split_inline_rename_preview,
};

pub(crate) use self::label::explorer_row_tooltip_for_width;
use self::label::{ROW_PILL_INSET_X_PX, emit_indent_guides, emit_row_label, fitted_row_label};
#[cfg(test)]
pub(crate) use self::row_helpers::dir_has_dirty_git_entry;
use self::row_helpers::{emit_row_git_indicator, is_active_editor_file, root_row_display_path};
#[cfg(test)]
use self::row_helpers::{is_dimmed_filename, root_row_display_path_parts};
#[cfg(test)]
use crate::workbench_app::chrome::layout::docks::{
    DARK_EXPLORER_SELECTED_BG, explorer_selected_row_bg,
};

/// Returns the uniform square pixel box for every Explorer folder and file icon.
///
/// Scales cleanly with `ui_font_size` (`12..=16px`) and resolves to `16.0px` at the default
/// `13px` UI font so folder and file icons never drift in size based on foreground style fonts.
fn explorer_entry_icon_px(ui_font_size: u8) -> f32 {
    let clamped = f32::from(ui_font_size.clamp(12, 16));
    (FILE_ICON_GRID_PX * clamped / UI_FONT).round().max(14.0)
}

/// Computes the inset pill geometry `(x, y, w, h)` for one visible Explorer row (`22px` tall).
fn explorer_row_pill_geometry(dock_width_px: f32, row_top_y: f32) -> (f32, f32, f32, f32) {
    let w = (dock_width_px - ROW_PILL_INSET_X_PX * 2.0).max(24.0);
    let h = (ROW_HEIGHT_PX - 2.0).max(16.0);
    (ROW_PILL_INSET_X_PX, row_top_y + 1.0, w, h)
}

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
        let speed_badge = snapshot_speed_search_badge();
        let badge_h = if speed_badge.is_some() { 22.0 } else { 0.0 };
        if let Some((ref q, idx, total)) = speed_badge {
            emit_speed_search_badge(writer, context, node.child(21), q, idx, total);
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
        let dock_w = left_dock_width_px(context);
        let filter_h = crate::explorer::viewport::filter_height_px(filter_open);
        emit_tree_rows(writer, context, node, secondary_route, dock_w, filter_h + badge_h);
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

/// Emits visible Explorer rows along with any active inline creation row beneath its target directory.
fn emit_tree_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
    secondary_route: Option<Route<u64>>,
    dock_w: f32,
    top_y: f32,
) {
    let rows = &context.view.explorer_rows;
    let intra = context.view.explorer_intra_row_offset_px;
    let inline_create = new_popup::snapshot_inline_create();
    let mut create_emitted = false;
    let anchor_visible = inline_create
        .as_ref()
        .is_some_and(|draft| rows.iter().any(|row| row.path == draft.base_dir));
    let mut row_shift = 0.0_f32;
    if let Some(ref draft) = inline_create
        && !anchor_visible
    {
        let pill = explorer_row_pill_geometry(dock_w, top_y - intra);
        new_popup::emit_inline_create_row(writer, context, node.child(22), draft, pill);
        create_emitted = true;
        row_shift = ROW_HEIGHT_PX;
    }
    for (index, row) in rows.iter().enumerate() {
        let row_top_y = top_y + row_shift + index as f32 * ROW_HEIGHT_PX - intra;
        let pill = explorer_row_pill_geometry(dock_w, row_top_y);
        emit_row(writer, context, row, secondary_route, pill);
        if let Some(ref draft) = inline_create
            && !create_emitted
            && row.path == draft.base_dir
        {
            let create_pill = explorer_row_pill_geometry(dock_w, row_top_y + ROW_HEIGHT_PX);
            new_popup::emit_inline_create_row(writer, context, node.child(22), draft, create_pill);
            create_emitted = true;
            row_shift = ROW_HEIGHT_PX;
        }
    }
}

/// Mirrors the live left-dock width used by Explorer rows and overlay scrollbars.
pub(crate) fn left_dock_width_px(context: &RenderContext<'_>) -> f32 {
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
    pill: (f32, f32, f32, f32),
) {
    let (pill_x, pill_y, pill_w, pill_h) = pill;
    let row_node = kpui::prelude::NodeKey::from_row(row.key);
    let directory = row.has_children;
    let path_id = context.intern(&row.path);
    let action = context.routes.explorer_drag.bind(
        crate::workbench_app::messages::explorer_drag::encode_row_click(path_id, directory),
    );
    let secondary = secondary_route.map(|route| route.bind(path_id));
    let is_drop_hover = directory
        && context.shell.w6.explorer_drag_hover.as_deref() == Some(row.path.as_str());
    let is_drop_valid = is_drop_hover && !is_drag_hover_invalid();
    let is_selected = row.selected;
    let is_current = !is_selected
        && is_active_editor_file(&context.view.active_path, &row.path, directory);
    let style = if is_selected {
        context.styles.shell.dock.explorer_row_selected
    } else if is_current {
        context.styles.shell.dock.explorer_row_current
    } else {
        context.styles.shell.dock.tree_row
    };
    let effective_status = if directory && row.depth > 0 {
        let (propagated, _) = git_dir_status::lookup_dir_git_status(context, &row.path);
        git_dir_status::merge_dir_status(row.status, propagated)
    } else {
        row.status
    };
    let label_kind = if directory {
        git_dir_status::RowLabelKind::Directory
    } else {
        git_dir_status::RowLabelKind::File
    };
    let label_style = git_dir_status::row_label_git_style(
        context,
        &row.label,
        effective_status,
        label_kind,
        is_selected,
    );
    let entry_kind = if !directory {
        crate::icons::file_icons::EntryKind::File
    } else if row.expanded {
        crate::icons::file_icons::EntryKind::FolderExpanded
    } else {
        crate::icons::file_icons::EntryKind::FolderCollapsed
    };
    let is_cut = is_cut_row(context, &row.path);
    let (entry_icon_src, entry_icon_style) = if is_cut {
        // Switch cut entries to monochrome outline so polychrome sets also dim visibly.
        let kind = crate::icons::file_icons::classify_entry_icon(&row.label, entry_kind);
        (
            crate::icons::theme::IconThemeId::Minimal.icon_source(kind),
            context.styles.text.explorer_git_ignored,
        )
    } else {
        crate::icons::theme::resolve_entry_icon(
            context.shell.settings.v5.icon_theme.as_str(),
            context.styles,
            &row.label,
            entry_kind,
        )
    };
    let icon_px = explorer_entry_icon_px(context.shell.settings.v5.ui_font_size);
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
        if let Ok(geometry) = LayoutOverride::new_checked(
            pill_w,
            pill_h,
            pill_x,
            pill_y,
            LayoutOverrideFlags::FIXED_W
                | LayoutOverrideFlags::FIXED_H
                | LayoutOverrideFlags::LOCAL_OFFSET,
        ) {
            writer.set_layout_override(geometry);
        }
        writer.on_click(action);
        bind_row_drag_events(writer, context, path_id, directory);
        bind_row_secondary_click(writer, secondary);
        writer.a11y(SemanticRole::TreeItem, a11y_name);
        writer.a11y_expand_state(expand_state);
        if is_drop_hover {
            emit_drop_target_highlight(writer, context, row_node.child(9), pill_w, pill_h, is_drop_valid);
        }
        emit_indent_guides(writer, context, row_node, row.depth, row.selected);
        let selected_dark =
            is_selected && context.shell.theme == crate::workbench_app::theme::UiTheme::Dark;
        if directory {
            let chevron = if row.expanded {
                KodeIcon::ChevronDown
            } else {
                KodeIcon::ChevronRight
            };
            let chevron_style = if is_cut {
                context.styles.text.explorer_git_ignored
            } else if selected_dark {
                context.styles.text.white
            } else if is_selected {
                context.styles.text.body
            } else {
                context.styles.text.dim
            };
            let node = row_node.child(2);
            // Visual chevron slot only: folder expand/collapse binds to the whole row so clicking
            // chevron, icon, label, or trailing padding toggles cleanly without split targets.
            writer.begin_container(node, context.styles.shell.controls.header_icon_button);
            if let Ok(geometry) = LayoutOverride::new_checked(
                TREE_INDENT, pill_h, 0.0, 0.0,
                LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
            ) {
                writer.set_layout_override(geometry);
            }
            writer.icon_source(node.child(1), chevron.source(), chevron_style);
            if let Ok(ov) = LayoutOverride::new_checked(
                12.0,
                12.0,
                0.0,
                0.0,
                LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
            ) {
                writer.set_layout_override(ov);
            }
            writer.end();
        }
        writer.icon_source(row_node.child(3), entry_icon_src, entry_icon_style);
        // Force uniform pixel bounds across folders and files regardless of icon style font size.
        if let Ok(ov) = LayoutOverride::new_checked(
            icon_px,
            icon_px,
            0.0,
            0.0,
            LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
        ) {
            writer.set_layout_override(ov);
        }
        let inline_active = context.shell.w6.explorer_rename_prompt.is_some()
            || context.shell.new_entry_prompt.is_some();
        let mut inline_emitted = false;
        if inline_active
            && let Some(mirror) = snapshot_inline_name(&row.path)
        {
            inline_emitted = true;
            emit_inline_name_input(
                writer,
                context,
                row_node.child(4),
                &mirror.before,
                &mirror.selected,
                &mirror.after,
                mirror.error.as_deref(),
            );
        } else if let Some((_, draft)) = context
            .shell
            .w6
            .explorer_rename_prompt
            .as_ref()
            .filter(|(target, _)| target == &row.path)
        {
            inline_emitted = true;
            let (before, selected, after) = split_inline_rename_preview(draft, directory);
            emit_inline_name_input(
                writer,
                context,
                row_node.child(4),
                before,
                selected,
                after,
                None,
            );
        } else {
            let row_label_style = if is_cut_row(context, &row.path) {
                context.styles.text.explorer_git_ignored
            } else if selected_dark {
                // Dark blue selection fill uses bright white text for crisp WCAG AAA contrast.
                context.styles.text.white
            } else {
                label_style
            };
            emit_row_label(
                writer,
                context,
                row_node.child(4),
                &label_text,
                row_label_style,
                selected_dark && !is_cut_row(context, &row.path),
            );
        }
        if let Some(path) = root_row_display_path(context, row) {
            let root_path_style = if selected_dark {
                context.styles.text.white
            } else {
                context.styles.text.dim
            };
            writer.text_styled(row_node.child(7), root_path_style, &path);
        }
        if !inline_emitted { super::super::common::spacer(writer, context, row_node.child(6)); }
        if is_drop_valid && is_drag_copy_active() {
            emit_drag_copy_badge(writer, context, row_node.child(8));
        }
        emit_row_git_indicator(writer, context, row_node, row, is_selected);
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
    if directory && (is_drag_active() || context.shell.w6.explorer_drag_hover.is_some()) {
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

#[cfg(test)]
mod tests;

#[cfg(test)]
mod w33_tests;
#[cfg(test)]
mod w35_tests;
#[cfg(test)]
mod w39_reveal_tests;
