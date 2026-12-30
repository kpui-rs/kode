// @author kongweiguang
#![deny(unsafe_code)]

//! Centered `Ctrl+F12` Quick File Structure popup matching Recent Files overlay polish.

mod state;

pub(crate) use self::state::{
    FILE_STRUCTURE_HEIGHT_PX, FILE_STRUCTURE_WIDTH_PX, FileStructureAction, FileStructureEntry,
    FileStructureState, MAX_VISIBLE_SYMBOL_ROWS, entries_from_outline_symbols, flatten_lsp_entries,
};

use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};
use kpui::types::{LayoutOverride, LayoutOverrideFlags};

use super::super::common::{RenderContext, command_action, spacer};
use super::super::project::outline::{symbol_kind_icon, symbol_kind_style};
use crate::icons::KodeIcon;
use crate::theme::metrics::TREE_INDENT;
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
const HEADER_HEIGHT_PX: f32 = 26.0;
const FILTER_HEIGHT_PX: f32 = 28.0;
const ROW_HEIGHT_PX: f32 = 26.0;
const BODY_HEIGHT_PX: f32 = ROW_HEIGHT_PX * MAX_VISIBLE_SYMBOL_ROWS as f32;

/// Stable semantic node keys for the File Structure overlay scrim and dialog card.
pub(crate) const FILE_STRUCTURE_SCRIM_KEY: NodeKey = NodeKey::from_str("kode/file_structure/scrim");
pub(crate) const FILE_STRUCTURE_CARD_KEY: NodeKey = NodeKey::from_str("kode/file_structure/card");

/// Binds one typed `FileStructureAction` onto `context.routes.quick_open_accept`.
fn bind_action(context: &RenderContext<'_>, action: FileStructureAction) -> BoundAction {
    context.routes.quick_open_accept.bind(action.encode())
}

/// Computes clamped centered geometry for the File Structure dialog card.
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
    let width = FILE_STRUCTURE_WIDTH_PX.min((vw - 32.0).max(320.0));
    let height = FILE_STRUCTURE_HEIGHT_PX.min((vh - 32.0).max(240.0));
    let x = ((vw - width) * 0.5 - SCRIM_PAD_PX).max(0.0);
    let y = ((vh - height) * 0.5 - SCRIM_PAD_PX).max(0.0);
    (x, y, width, height)
}

/// Emits the centered `File Structure` popup when `state.open` is true.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let state = &context.shell.w6.file_structure;
    if !state.open {
        return;
    }
    let (x, y, width, height) = dialog_geometry(context.viewport.width.0, context.viewport.height.0);
    let inner_w = (width - DIALOG_INNER_PAD_PX).max(260.0);

    writer.begin_container(FILE_STRUCTURE_SCRIM_KEY, context.styles.shell.controls.scrim);
    super::mark_scrim_a11y(writer);
    let _ = kpui::kit::Anchored::apply_box(
        writer,
        0.0,
        0.0,
        context.viewport.width.0.max(1.0),
        context.viewport.height.0.max(1.0),
    );
    writer.on_click(bind_action(context, FileStructureAction::Dismiss));

    writer.begin_container(
        FILE_STRUCTURE_CARD_KEY,
        context.styles.shell.controls.quick_open_dialog,
    );
    writer.a11y(SemanticRole::Dialog, "File Structure");
    let _ = kpui::kit::Anchored::apply_box(writer, x, y, width, height);
    writer.on_click(command_action(context, Command::Noop));

    emit_header(writer, context, FILE_STRUCTURE_CARD_KEY.child(1), state, inner_w);
    emit_filter_bar(writer, context, FILE_STRUCTURE_CARD_KEY.child(2), state, inner_w);
    emit_symbol_list(writer, context, FILE_STRUCTURE_CARD_KEY.child(3), state, inner_w);
    emit_footer(writer, context, FILE_STRUCTURE_CARD_KEY.child(4));

    writer.end();
    writer.end();
}

/// Emits the header showing active filename, symbol count, source badge, and A-Z sort toggle.
fn emit_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FileStructureState,
    inner_w: f32,
) {
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    apply_fixed_size(writer, inner_w, HEADER_HEIGHT_PX);
    let total = state.entries.len();
    let unit = if total == 1 { "symbol" } else { "symbols" };
    let heading = format!("{} · {total} {unit}", truncate_end(&state.file_name, 30));
    writer.text_styled(node.child(1), context.styles.text.title, &heading);
    spacer(writer, context, node.child(2));
    if !state.source_badge.is_empty() {
        writer.text_static(node.child(3), context.styles.text.dim, state.source_badge);
    }
    let sort_btn = node.child(4);
    let sort_fg = if state.sort_alpha {
        context.styles.text.accent
    } else {
        context.styles.text.muted
    };
    writer.begin_container(sort_btn, context.styles.shell.controls.header_icon_button);
    writer.a11y(SemanticRole::ToggleButton, "Sort Alphabetically");
    writer.a11y_value(if state.sort_alpha { "checked" } else { "unchecked" });
    writer.on_click(bind_action(context, FileStructureAction::ToggleSort));
    writer.text_static(sort_btn.child(1), sort_fg, "A-Z");
    writer.end();
    writer.end();
}

/// Emits the inline type-to-filter input bar.
fn emit_filter_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FileStructureState,
    inner_w: f32,
) {
    writer.begin_container(node, context.styles.shell.dock.input);
    apply_fixed_size(writer, inner_w, FILTER_HEIGHT_PX);
    writer.a11y(SemanticRole::TextBox, "Filter symbols");
    writer.a11y_value(&state.query);
    writer.icon_source(
        node.child(1),
        KodeIcon::Search.source(),
        context.styles.text.muted,
    );
    if state.query.is_empty() {
        let placeholder = tr_or("file-structure-filter-hint", "Filter symbols…");
        writer.text_styled(node.child(2), context.styles.text.dim, &placeholder);
    } else {
        let display = truncate_end(&state.query, 48);
        writer.text_styled(node.child(2), context.styles.text.body, &display);
        spacer(writer, context, node.child(3));
        let clear = node.child(4);
        writer.begin_container(clear, context.styles.shell.controls.header_icon_button);
        writer.a11y(SemanticRole::Button, "Clear filter");
        writer.on_click(bind_action(context, FileStructureAction::ClearQuery));
        writer.icon_source(clear.child(1), KodeIcon::Close.source(), context.styles.text.muted);
        writer.end();
    }
    writer.end();
}

/// Emits the vertical scrollable symbol list using explicit `FlexCol` (`dock.body`).
fn emit_symbol_list(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FileStructureState,
    inner_w: f32,
) {
    let filtered = state.filtered_entries();
    // `dock.body` is a transparent clipped `FlexCol` with `AlignItems::Stretch` so symbol rows
    // always stack vertically without collapsing horizontally.
    writer.begin_container(node, context.styles.shell.dock.body);
    apply_fixed_size(writer, inner_w, BODY_HEIGHT_PX);

    if filtered.is_empty() {
        let msg = if state.entries.is_empty() {
            tr_or("explorer-outline-empty", "No symbols in current file")
        } else {
            tr_or("file-structure-no-match", "No matching symbols")
        };
        writer.begin_container(node.child(1), context.styles.shell.frame.fit_row);
        apply_fixed_size(writer, inner_w, ROW_HEIGHT_PX);
        writer.text_styled(node.child(1).child(1), context.styles.text.dim, &msg);
        writer.end();
        writer.end();
        return;
    }

    let sel = state.selected.min(filtered.len() - 1);
    let max_offset = filtered.len().saturating_sub(MAX_VISIBLE_SYMBOL_ROWS);
    let start = state.scroll.min(max_offset);
    let end = start.saturating_add(MAX_VISIBLE_SYMBOL_ROWS).min(filtered.len());
    for (slot, entry) in filtered[start..end].iter().enumerate() {
        let vis_idx = start + slot;
        emit_symbol_row(
            writer,
            context,
            node.child(10 + slot as u64),
            entry,
            vis_idx,
            vis_idx == sel,
            inner_w,
        );
    }
    writer.end();
}

/// Emits one symbol row with indentation, colored kind icon, name, and muted `:line` suffix.
fn emit_symbol_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    entry: &FileStructureEntry,
    vis_idx: usize,
    is_selected: bool,
    inner_w: f32,
) {
    let (row_style, icon_fg, name_fg, line_fg) = if is_selected {
        (
            context.styles.shell.controls.menu_item_active,
            context.styles.text.white,
            context.styles.text.white,
            context.styles.text.white,
        )
    } else {
        (
            context.styles.shell.controls.menu_item,
            symbol_kind_style(context, &entry.kind),
            context.styles.text.body,
            context.styles.text.dim,
        )
    };
    writer.begin_container(row, row_style);
    apply_fixed_size(writer, inner_w, ROW_HEIGHT_PX);
    let a11y_label = format!("{} {}:{}", entry.kind, entry.name, entry.line);
    writer.a11y(SemanticRole::ListItem, &a11y_label);
    writer.on_click(bind_action(context, FileStructureAction::SelectRow(vis_idx)));

    if entry.depth > 0 {
        let indent_w = (entry.depth as f32 * TREE_INDENT).min((inner_w * 0.35).max(TREE_INDENT));
        writer.begin_container(row.child(1), context.styles.shell.frame.fit_row);
        apply_fixed_size(writer, indent_w, 1.0);
        writer.end();
    }
    writer.icon_source(
        row.child(2),
        symbol_kind_icon(&entry.kind).source(),
        icon_fg,
    );
    let name = truncate_end(&entry.name, 42);
    writer.text_styled(row.child(3), name_fg, &name);
    spacer(writer, context, row.child(4));
    let line_label = format!(":{}", entry.line);
    writer.text_styled(row.child(5), line_fg, &line_label);
    writer.end();
}

/// Emits the concise keyboard hint strip at the bottom of the dialog.
fn emit_footer(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let hints = tr_or(
        "file-structure-footer-hints",
        "↑↓ Navigate · Enter Jump · Esc Close",
    );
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

fn truncate_end(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}
