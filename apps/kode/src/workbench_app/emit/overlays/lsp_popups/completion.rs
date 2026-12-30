// @author kongweiguang
#![deny(unsafe_code)]

//! Scrollable completion popup with Kind badges, deprecated styling, and lazy doc preview pane.

use kode_lsp::CompletionPopupState;
use kpui::kit::Anchored;
use kpui::prelude::{BoundAction, Point, Px, Rect, Route, Size, SlotWriter};

use super::super::super::common::{RenderContext, command_action, key};
use super::super::context_menu::solve_anchor_point;
use super::LspPopupStyles;
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::lsp_bridge::completion_edit::{COMPLETION_VISIBLE_ROWS, sliding_window};
use crate::workbench_app::messages::Command;

/// Maximum preview lines shown inside the lazy completion documentation pane.
const MAX_DOC_PREVIEW_LINES: usize = 8;

/// Emits the edge-clamped scrollable completion popup list with kind icons, detail, deprecated
/// marker, and lazy documentation preview pane for the selected item.
pub(crate) fn emit_completion_popup(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    popup: &CompletionPopupState,
    anchor: Point<Px>,
    accept_route: Route<u64>,
    dismiss: BoundAction,
) {
    if !popup.is_open() {
        return;
    }
    let clamped = solve_anchor_point(
        Rect {
            origin: anchor,
            size: Size::new(Px(1.0), tokens::LSP_CARD_TRIGGER_H),
        },
        Size::new(tokens::LSP_COMPLETION_MAX_W, tokens::LSP_COMPLETION_MAX_H),
        context.viewport,
        context.shell.scale_factor,
    );
    let scrim = key("kode/lsp/completion/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    super::super::mark_scrim_a11y(writer);
    writer.on_click(dismiss);
    let list = key("kode/lsp/completion/list");
    let visible = popup.visible_items();
    let total = visible.len();
    let selected = popup.selected_index();
    let window = sliding_window(total, selected, COMPLETION_VISIBLE_ROWS);

    writer.begin_container(list, styles.completion_list);
    writer.on_click(command_action(context, Command::Noop));
    Anchored::apply_offset(writer, clamped.x.0, clamped.y.0);
    for (slot_idx, item_idx) in window.enumerate() {
        let Some(item) = visible.get(item_idx) else {
            continue;
        };
        let row = list.child(1 + slot_idx as u64);
        let row_style = if item_idx == selected {
            styles.completion_row_selected
        } else {
            styles.completion_row
        };
        writer.begin_container(row, row_style);
        writer.on_click(accept_route.bind(item_idx as u64));
        let kind_badge = completion_kind_badge(item.kind);
        writer.text_styled(row.child(1), context.styles.text.accent, kind_badge);
        let label_style = if item.deprecated {
            context.styles.text.dim
        } else {
            styles.row_ink
        };
        let display_label = if item.deprecated {
            format!("{} (deprecated)", item.label)
        } else {
            item.label.clone()
        };
        writer.text_styled(row.child(2), label_style, &display_label);
        if let Some(detail) = item.detail.as_deref() {
            let short = truncate_chars(detail, 28);
            writer.text_styled(row.child(3), context.styles.text.dim, &short);
        }
        writer.end();
    }
    if total > COMPLETION_VISIBLE_ROWS {
        let status = format!("{}/{}", selected.saturating_add(1), total);
        writer.text_styled(list.child(900), context.styles.text.dim, &status);
    }
    writer.end();

    if let Some(doc) = context
        .lsp_bridge
        .and_then(|bridge| bridge.selected_completion_doc())
    {
        emit_doc_preview_pane(writer, context, styles, clamped, doc.value());
    }
    writer.end();
}

/// Emits the side documentation preview pane alongside the completion popup list.
fn emit_doc_preview_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    list_origin: Point<Px>,
    doc_text: &str,
) {
    let trimmed = doc_text.trim();
    if trimmed.is_empty() {
        return;
    }
    let gap = 6.0_f32;
    let right_x = list_origin.x.0 + tokens::LSP_COMPLETION_MAX_W.0 + gap;
    let pane_w = 300.0_f32;
    let preview_x = if right_x + pane_w <= context.viewport.width.0 - 8.0 {
        right_x
    } else {
        (list_origin.x.0 - pane_w - gap).max(8.0)
    };
    let pane = key("kode/lsp/completion/doc");
    writer.begin_container(pane, styles.card);
    Anchored::apply_offset(writer, preview_x, list_origin.y.0);
    for (idx, line) in trimmed.lines().take(MAX_DOC_PREVIEW_LINES).enumerate() {
        let short = truncate_chars(line, 64);
        writer.text_styled(
            pane.child(1 + idx as u64),
            context.styles.text.muted,
            &short,
        );
    }
    writer.end();
}

/// Maps LSP `CompletionItemKind` integers (`1..=25`) onto concise icon tags.
#[must_use]
pub(crate) fn completion_kind_badge(kind: Option<u32>) -> &'static str {
    match kind {
        Some(1) => "tx",
        Some(2) => "m",
        Some(3) => "fn",
        Some(4) => "ct",
        Some(5) => "fl",
        Some(6) => "v",
        Some(7) => "cl",
        Some(8) => "if",
        Some(9) => "md",
        Some(10) => "pr",
        Some(12) => "vl",
        Some(13) => "en",
        Some(14) => "kw",
        Some(15) => "sn",
        Some(21) => "co",
        Some(22) => "st",
        Some(25) => "ty",
        _ => "·",
    }
}

/// Truncates a string on UTF-8 scalar boundaries with an ellipsis when exceeding `max_chars`.
fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}
