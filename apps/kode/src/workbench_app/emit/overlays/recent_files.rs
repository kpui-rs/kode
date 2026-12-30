// @author kongweiguang
#![deny(unsafe_code)]

//! Centered two-column `Ctrl+E` Recent Files popup with Tool Windows, MRU files, and live filter.

mod state;

pub(crate) use self::state::{
    MAX_VISIBLE_FILE_ROWS, RECENT_FILES_HEIGHT_PX, RECENT_FILES_WIDTH_PX,
    RecentFileEntry, RecentFilesAction, RecentFilesColumn, RecentFilesState,
    TOOL_WINDOWS_COL_WIDTH_PX, assemble_recent_entries,
};
#[cfg(test)]
pub(crate) use self::state::TOOL_WINDOWS;

use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};
use kpui::types::{LayoutOverride, LayoutOverrideFlags};

use super::super::common::{RenderContext, command_action, key, spacer};
use crate::icons::KodeIcon;
use crate::icons::file_icons::EntryKind;
use crate::workbench_app::chrome::tokens::SCRIM_PAD_PX;
use crate::workbench_app::messages::Command;

/// Resolves a localized FTL string when registered, falling back to `en_fallback`.
fn tr_or(ftl_key: &str, en_fallback: &str) -> String {
    let val = crate::workbench_app::i18n::tr(ftl_key);
    if val == ftl_key {
        en_fallback.to_owned()
    } else {
        val
    }
}

/// Horizontal inner padding total inside `controls.quick_open_dialog` (`18px * 2`).
const DIALOG_INNER_PAD_PX: f32 = 36.0;
/// Row height used for both Tool Windows and MRU file entries.
const ROW_HEIGHT_PX: f32 = 26.0;
/// Header, filter pill, and two-column body heights sized to fit cleanly inside the 380px modal card.
const HEADER_HEIGHT_PX: f32 = 26.0;
const FILTER_HEIGHT_PX: f32 = 28.0;
const COLUMN_HEADER_HEIGHT_PX: f32 = 20.0;
const COLUMN_GAP_PX: f32 = 6.0;
const COLUMN_HEADER_INSET_PX: f32 = 10.0;
const DIVIDER_WIDTH_PX: f32 = 1.0;
const BODY_HEIGHT_PX: f32 = 232.0;

/// Stable semantic node keys for the Recent Files overlay scrim and dialog card.
pub(crate) const RECENT_FILES_SCRIM_KEY: NodeKey = NodeKey::from_str("kode/recent_files/scrim");
pub(crate) const RECENT_FILES_CARD_KEY: NodeKey = NodeKey::from_str("kode/recent_files/card");

/// Binds one typed `RecentFilesAction` onto `context.routes.quick_open_accept`.
fn bind_action(context: &RenderContext<'_>, action: RecentFilesAction) -> BoundAction {
    context.routes.quick_open_accept.bind(action.encode())
}

/// Computes clamped centered geometry for the Recent Files dialog card.
#[must_use]
pub(crate) fn dialog_geometry(viewport_w: f32, viewport_h: f32) -> (f32, f32, f32, f32) {
    let vw = if viewport_w.is_finite() && viewport_w > 0.0 {
        viewport_w
    } else {
        1280.0
    };
    let vh = if viewport_h.is_finite() && viewport_h > 0.0 {
        viewport_h
    } else {
        820.0
    };
    let width = RECENT_FILES_WIDTH_PX.min((vw - 32.0).max(400.0));
    let height = RECENT_FILES_HEIGHT_PX.min((vh - 32.0).max(260.0));
    let x = ((vw - width) * 0.5 - SCRIM_PAD_PX).max(0.0);
    let y = ((vh - height) * 0.5 - SCRIM_PAD_PX).max(0.0);
    (x, y, width, height)
}

/// Emits the centered two-column `Recent Files` popup when `state.open` is true.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let state = &context.shell.w6.recent_files;
    if !state.open {
        return;
    }
    let (x, y, width, height) = dialog_geometry(context.viewport.width.0, context.viewport.height.0);
    let inner_w = (width - DIALOG_INNER_PAD_PX).max(320.0);

    writer.begin_container(RECENT_FILES_SCRIM_KEY, context.styles.shell.controls.scrim);
    super::mark_scrim_a11y(writer);
    let _ = kpui::kit::Anchored::apply_box(
        writer,
        0.0,
        0.0,
        context.viewport.width.0.max(1.0),
        context.viewport.height.0.max(1.0),
    );
    writer.on_click(bind_action(context, RecentFilesAction::Dismiss));

    writer.begin_container(
        RECENT_FILES_CARD_KEY,
        context.styles.shell.controls.quick_open_dialog,
    );
    writer.a11y(SemanticRole::Dialog, "Recent Files");
    let _ = kpui::kit::Anchored::apply_box(writer, x, y, width, height);
    writer.on_click(command_action(context, Command::Noop));

    emit_header(writer, context, RECENT_FILES_CARD_KEY.child(1), state, inner_w);
    emit_filter_bar(writer, context, RECENT_FILES_CARD_KEY.child(2), state, inner_w);
    emit_two_columns(writer, context, RECENT_FILES_CARD_KEY.child(3), state, inner_w);
    emit_footer(writer, context, RECENT_FILES_CARD_KEY.child(4));

    writer.end();
    writer.end();
}

/// Emits the title bar with right-aligned `Show edited files only` checkbox toggle.
fn emit_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &RecentFilesState,
    inner_w: f32,
) {
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    apply_fixed_size(writer, inner_w, HEADER_HEIGHT_PX);
    let title = tr_or("km-act-recent-files", "Recent Files");
    writer.text_styled(node.child(1), context.styles.text.title, &title);
    spacer(writer, context, node.child(2));

    let form = &context.styles.shell.settings.form;
    let toggle = node.child(3);
    let toggle_label = tr_or("recent-files-edited-only", "Show edited files only");
    writer.begin_container(toggle, form.checkbox_row);
    writer.a11y(SemanticRole::CheckBox, &toggle_label);
    writer.a11y_value(if state.edited_only { "checked" } else { "unchecked" });
    writer.on_click(bind_action(context, RecentFilesAction::ToggleEditedOnly));
    writer.container(
        toggle.child(1),
        if state.edited_only {
            form.checkbox_box_on
        } else {
            form.checkbox_box_off
        },
        |writer| {
            if state.edited_only {
                writer.icon_source(
                    toggle.child(1).child(1),
                    KodeIcon::Check.source(),
                    context.styles.text.white,
                );
            }
        },
    );
    let text_fg = if state.edited_only {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    writer.text_styled(toggle.child(2), text_fg, &toggle_label);
    writer.end();
    writer.end();
}

/// Emits the inline type-to-filter pill at the top of the dialog.
fn emit_filter_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &RecentFilesState,
    inner_w: f32,
) {
    writer.begin_container(node, context.styles.shell.dock.input);
    apply_fixed_size(writer, inner_w, FILTER_HEIGHT_PX);
    writer.a11y(SemanticRole::TextBox, "Filter recent files");
    writer.a11y_value(&state.query);
    writer.icon_source(
        node.child(1),
        KodeIcon::Search.source(),
        context.styles.text.muted,
    );
    if state.query.is_empty() {
        let placeholder = tr_or("recent-files-filter-hint", "Type to filter tool windows and files...");
        writer.text_styled(node.child(2), context.styles.text.dim, &placeholder);
    } else {
        let display = truncate_end(&state.query, 64);
        writer.text_styled(node.child(2), context.styles.text.body, &display);
        spacer(writer, context, node.child(3));
        let clear = node.child(4);
        writer.begin_container(clear, context.styles.shell.controls.header_icon_button);
        writer.a11y(SemanticRole::Button, "Clear filter");
        writer.on_click(bind_action(context, RecentFilesAction::ClearQuery));
        writer.icon_source(clear.child(1), KodeIcon::Close.source(), context.styles.text.muted);
        writer.end();
    }
    writer.end();
}

/// Emits the left `Tool Windows` column, vertical divider, and right `Files` column.
fn emit_two_columns(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &RecentFilesState,
    inner_w: f32,
) {
    let left_w = TOOL_WINDOWS_COL_WIDTH_PX.min(inner_w * 0.42);
    let right_w = (inner_w - left_w - DIVIDER_WIDTH_PX - COLUMN_GAP_PX * 2.0).max(160.0);

    // `settings.grid_row` provides a transparent clipped horizontal row with `6px` gaps.
    writer.begin_container(node, context.styles.shell.settings.grid_row);
    apply_fixed_size(writer, inner_w, BODY_HEIGHT_PX);

    emit_tool_windows_column(writer, context, node.child(1), state, left_w);

    // Use `settings.pane_divider` so the 1px line paints `colors.divider` directly instead of
    // inheriting bright foreground ink from the parent row.
    writer.begin_container(node.child(2), context.styles.shell.settings.pane_divider);
    apply_fixed_size(writer, DIVIDER_WIDTH_PX, BODY_HEIGHT_PX);
    writer.end();

    // Keep child key 4 for the Files column so existing node-key expectations stay stable.
    emit_files_column(writer, context, node.child(4), state, right_w);
    writer.end();
}

/// Emits the left `Tool Windows` navigation list with vector icons and shortcut hints.
fn emit_tool_windows_column(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &RecentFilesState,
    col_w: f32,
) {
    let tools = state.filtered_tools();
    let focused = state.active_column == RecentFilesColumn::ToolWindows;
    // `dock.body` is a transparent clipped vertical column (`FlexCol`, `AlignItems::Stretch`),
    // avoiding the horizontal `frame.body` layout that collapsed both columns onto one row.
    writer.begin_container(node, context.styles.shell.dock.body);
    apply_fixed_size(writer, col_w, BODY_HEIGHT_PX);

    let header = tr_or("recent-files-tool-windows", "Tool Windows");
    emit_column_header(writer, context, node.child(1), col_w, &header, None);

    if tools.is_empty() {
        let empty = tr_or("recent-files-no-tools", "No matching tool windows");
        emit_column_empty(writer, context, node.child(2), col_w, &empty);
        writer.end();
        return;
    }

    let sel = state.selected_tool.min(tools.len().saturating_sub(1));
    for (vis_idx, (_, entry)) in tools.iter().enumerate() {
        let row = node.child(10 + vis_idx as u64);
        let is_selected = vis_idx == sel;
        let (row_style, fg, hint_fg) = if is_selected && focused {
            (
                context.styles.shell.controls.menu_item_active,
                context.styles.text.white,
                context.styles.text.white,
            )
        } else if is_selected {
            (
                context.styles.shell.editor.mru_row_selected,
                context.styles.text.body,
                context.styles.text.dim,
            )
        } else {
            (
                context.styles.shell.controls.menu_item,
                context.styles.text.body,
                context.styles.text.dim,
            )
        };
        writer.begin_container(row, row_style);
        apply_fixed_height(writer, ROW_HEIGHT_PX);
        writer.a11y(SemanticRole::ListItem, entry.label);
        writer.on_click(bind_action(context, RecentFilesAction::SelectTool(vis_idx)));
        writer.icon_source(row.child(1), entry.icon.source(), fg);
        writer.text_styled(row.child(2), fg, entry.label);
        spacer(writer, context, row.child(3));
        writer.text_styled(row.child(4), hint_fg, entry.shortcut);
        writer.end();
    }
    writer.end();
}

/// Emits the right MRU `Files` column with colored file-type icons and muted parent paths.
fn emit_files_column(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &RecentFilesState,
    col_w: f32,
) {
    let files = state.filtered_files();
    let focused = state.active_column == RecentFilesColumn::Files;
    writer.begin_container(node, context.styles.shell.dock.body);
    apply_fixed_height(writer, BODY_HEIGHT_PX);

    let title = tr_or("recent-files-files", "Files");
    let count_text = if state.edited_only {
        format!("{} edited", files.len())
    } else {
        files.len().to_string()
    };
    emit_column_header(writer, context, node.child(1), col_w, &title, Some(&count_text));

    if files.is_empty() {
        let empty = if state.edited_only {
            tr_or("recent-files-no-edited", "No edited files")
        } else {
            tr_or("recent-files-no-files", "No recent files")
        };
        emit_column_empty(writer, context, node.child(2), col_w, &empty);
        writer.end();
        return;
    }

    let sel = state.selected_file.min(files.len().saturating_sub(1));
    let max_offset = files.len().saturating_sub(MAX_VISIBLE_FILE_ROWS);
    let start = state.file_scroll.min(max_offset);
    let end = start.saturating_add(MAX_VISIBLE_FILE_ROWS).min(files.len());
    for (slot, (vis_idx, entry)) in files[start..end].iter().enumerate() {
        let vis_pos = start + slot;
        let is_selected = vis_pos == sel;
        emit_file_row(
            writer,
            context,
            node.child(10 + slot as u64),
            entry,
            vis_pos,
            *vis_idx,
            [is_selected, focused],
        );
    }
    writer.end();
}

/// Emits a muted column section header aligned with the horizontal row inset.
fn emit_column_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    col_w: f32,
    title: &str,
    count_text: Option<&str>,
) {
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    apply_fixed_size(writer, col_w, COLUMN_HEADER_HEIGHT_PX);
    emit_inset_pad(writer, context, node.child(4));
    writer.text_styled(node.child(1), context.styles.text.dim, title);
    if let Some(count) = count_text {
        spacer(writer, context, node.child(2));
        writer.text_styled(node.child(3), context.styles.text.dim, count);
        emit_inset_pad(writer, context, node.child(5));
    }
    writer.end();
}

/// Emits a muted empty-state hint aligned with the column row inset.
fn emit_column_empty(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    col_w: f32,
    message: &str,
) {
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    apply_fixed_size(writer, col_w, ROW_HEIGHT_PX);
    emit_inset_pad(writer, context, node.child(1));
    writer.text_styled(node.child(2), context.styles.text.dim, message);
    writer.end();
}

/// Emits a fixed horizontal spacer matching `menu_item` left/right padding (`10px`).
fn emit_inset_pad(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    apply_fixed_size(writer, COLUMN_HEADER_INSET_PX, 1.0);
    writer.end();
}

/// Emits one MRU file entry row with file-type icon, filename, parent dir, and dirty dot.
#[allow(clippy::too_many_arguments, reason = "Flat single-row emitter passing pre-resolved indices and focus flags")]
fn emit_file_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    entry: &RecentFileEntry,
    vis_pos: usize,
    _raw_idx: usize,
    selection_flags: [bool; 2],
) {
    let [is_selected, focused] = selection_flags;
    let (row_style, name_fg, dir_fg) = if is_selected && focused {
        (
            context.styles.shell.controls.menu_item_active,
            context.styles.text.white,
            context.styles.text.white,
        )
    } else if is_selected {
        (
            context.styles.shell.editor.mru_row_selected,
            context.styles.text.body,
            context.styles.text.dim,
        )
    } else {
        (
            context.styles.shell.controls.menu_item,
            context.styles.text.body,
            context.styles.text.dim,
        )
    };
    writer.begin_container(row, row_style);
    apply_fixed_height(writer, ROW_HEIGHT_PX);
    writer.a11y(SemanticRole::ListItem, &entry.path);
    writer.on_click(bind_action(context, RecentFilesAction::SelectFile(vis_pos)));
    let (icon_src, icon_style) = crate::icons::theme::resolve_entry_icon(
        context.shell.settings.v5.icon_theme.as_str(),
        context.styles,
        &entry.path,
        EntryKind::File,
    );
    writer.icon_source(row.child(1), icon_src, icon_style);
    let name = truncate_end(&entry.file_name, 26);
    writer.text_styled(row.child(2), name_fg, &name);
    if entry.dirty {
        writer.begin_container(row.child(5), context.styles.shell.editor.tab_dirty_dot);
        writer.end();
    }
    spacer(writer, context, row.child(4));
    if !entry.parent_dir.is_empty() {
        let dir = truncate_middle(&entry.parent_dir, 24);
        writer.text_styled(row.child(3), dir_fg, &dir);
    }
    writer.end();
}

/// Emits the concise keyboard shortcut legend at the bottom of the dialog.
fn emit_footer(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let hints = tr_or(
        "recent-files-footer-hints",
        "←→ Column · ↑↓ Navigate · Enter Open · Del Remove · Esc Close",
    );
    let _ = key("kode/recent_files/footer");
    writer.text_styled(node, context.styles.text.dim, &hints);
}

fn apply_fixed_size(writer: &mut SlotWriter, width: f32, height: f32) {
    if let Ok(ov) = LayoutOverride::new_checked(
        width,
        height,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
}

fn apply_fixed_height(writer: &mut SlotWriter, height: f32) {
    if let Ok(ov) =
        LayoutOverride::new_checked(0.0, height, 0.0, 0.0, LayoutOverrideFlags::FIXED_H)
    {
        writer.set_layout_override(ov);
    }
}

fn truncate_end(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

fn truncate_middle(text: &str, max_chars: usize) -> String {
    let total = text.chars().count();
    if total <= max_chars || max_chars <= 3 {
        return truncate_end(text, max_chars);
    }
    let keep_head = (max_chars - 1) / 2;
    let keep_tail = max_chars - 1 - keep_head;
    let head: String = text.chars().take(keep_head).collect();
    let tail: String = text.chars().skip(total - keep_tail).collect();
    format!("{head}…{tail}")
}
