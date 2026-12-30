// @author kongweiguang
#![deny(unsafe_code)]

//! Centered unified Quick Open / Go-to-Line / Command Palette / Symbols modal emitter.

use crate::icons::KodeIcon;
use kpui::prelude::{
    BoundAction, NodeKey, Route, SemanticRole, SlotWriter, StyleId, TextHighlight,
    TextHighlightKind,
};

use super::super::common::{
    RenderContext, command_action, icon_button_a11y, key, spacer, text_button,
};
use crate::workbench_app::chrome::tokens::SCRIM_PAD_PX;
use crate::workbench_app::input::splitters::layout_override_fixed_w;
use crate::workbench_app::messages::Command;
use crate::workbench_app::quick_open::{
    QuickOpenItem, QuickOpenItemKind, QuickOpenMode, QuickOpenState,
};

/// Preferred modal width for Quick Open / Command Palette, clamped for narrow windows.
const QUICK_OPEN_WIDTH_PX: f32 = 620.0;
/// Inner horizontal padding on both sides of `controls.quick_open_dialog` (`padding(18.0)`).
const DIALOG_INNER_PAD_TOTAL_PX: f32 = 36.0;
/// Unified search input height sitting flush beneath the scope tab row.
const QUICK_OPEN_INPUT_HEIGHT_PX: f32 = 32.0;

/// Computes the clamped Quick Open modal width for a given viewport width.
pub(crate) fn quick_open_width_for(viewport_width: f32) -> f32 {
    if !viewport_width.is_finite() {
        return QUICK_OPEN_WIDTH_PX;
    }
    QUICK_OPEN_WIDTH_PX.min((viewport_width - 32.0).max(320.0))
}

/// Computes the scrim-relative X offset so Quick Open centers dead-on inside the viewport.
///
/// `controls.scrim` applies `SCRIM_PAD_PX` (`12.0`) on all sides, and KPUI adds `padding.left`
/// to `OVERLAY_OFFSET`, so we subtract `SCRIM_PAD_PX` to keep the card center at `vw / 2`.
pub(crate) fn quick_open_offset_x_for(viewport_width: f32, width: f32) -> f32 {
    ((viewport_width - width) * 0.5 - SCRIM_PAD_PX).max(0.0)
}

/// Optional route bindings enabling mouse clicks on rows, mode pills, and scrim dismissal.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct QuickOpenActions {
    /// Dismisses the Quick Open modal when the user clicks outside the card.
    pub(crate) dismiss: Option<BoundAction>,
    /// Switches Quick Open mode when clicking one of the 4 mode badge pills.
    pub(crate) mode_pills: [Option<BoundAction>; 4],
    /// Accepts the visible row at the given `0..items.len()` absolute index.
    pub(crate) accept_row: Option<Route<u64>>,
    /// Optional toggle binding pinning Quick Open open across multiple accepts (`QO-04`).
    pub(crate) keep_open_toggle: Option<BoundAction>,
    /// Optional dedicated `StyleId` for matched-character background highlights.
    pub(crate) match_highlight_style: Option<StyleId>,
}

/// Emits the centered Quick Open modal when `state.open` is `true`.
pub(crate) fn emit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &QuickOpenState,
    actions: QuickOpenActions,
) {
    if !state.open {
        return;
    }
    let scrim = key("kode/quick_open/scrim");
    let card = key("kode/quick_open/card");
    let dismiss = actions
        .dismiss
        .unwrap_or_else(|| command_action(context, Command::CloseOverlays));

    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::mark_scrim_a11y(writer);
    let _ = kpui::kit::Anchored::apply_box(
        writer,
        0.0,
        0.0,
        context.viewport.width.0.max(1.0),
        context.viewport.height.0.max(1.0),
    );
    writer.on_click(dismiss);
    writer.begin_container(card, context.styles.shell.controls.quick_open_dialog);
    let width = quick_open_width_for(context.viewport.width.0);
    let offset_x = quick_open_offset_x_for(context.viewport.width.0, width);
    let _ = kpui::kit::Anchored::apply_fixed_width(
        writer,
        offset_x,
        crate::workbench_app::picker::PICKER_TOP_OFFSET_PX,
        width,
    );
    writer.on_click(command_action(context, Command::Noop));

    let inner_width_px = (width - DIALOG_INNER_PAD_TOTAL_PX).max(200.0);
    emit_mode_pills(
        writer,
        context,
        card.child(1),
        state,
        &actions,
        inner_width_px,
    );
    emit_search_input(writer, context, card.child(2), state, inner_width_px);
    emit_body(writer, context, card.child(3), state, &actions);
    emit_footer(writer, context, card.child(4), state);

    writer.end();
    writer.end();
}

/// Emits compact underline mode tabs plus a right-aligned pin icon toggle.
fn emit_mode_pills(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &QuickOpenState,
    actions: &QuickOpenActions,
    inner_width_px: f32,
) {
    let active_mode = state.mode();
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    if let Some(ov) = layout_override_fixed_w(inner_width_px) {
        writer.set_layout_override(ov);
    }
    for (idx, mode) in QuickOpenMode::CYCLE.into_iter().enumerate() {
        let active = mode == active_mode;
        let fg = if active {
            context.styles.text.body
        } else {
            context.styles.text.muted
        };
        let tab_node = node.child(idx as u64);
        let label = mode.label();
        let style = if active {
            context.styles.shell.dock.tool_tab_active
        } else {
            context.styles.shell.dock.tool_tab
        };
        let pill_action = match idx {
            1..=4 => actions.mode_pills[idx - 1],
            _ => None,
        };
        if let Some(bound) = pill_action {
            text_button(writer, tab_node, style, &label, fg, bound);
        } else {
            writer.container(tab_node, style, |writer| {
                writer.text_styled(tab_node.child(1), fg, &label);
            });
        }
    }
    if let Some(keep_open_action) = actions.keep_open_toggle {
        spacer(writer, context, node.child(9));
        let keep_lbl = crate::workbench_app::i18n::tr("common-qo-keep-open");
        let pin_ink = if state.keep_open {
            context.styles.text.accent
        } else {
            context.styles.text.muted
        };
        icon_button_a11y(
            writer,
            node.child(10),
            context.styles.shell.controls.icon_button,
            KodeIcon::Pin,
            pin_ink,
            keep_open_action,
            (SemanticRole::ToggleButton, &keep_lbl),
        );
    }
    writer.end();
}

/// Emits the flush-left search input row directly beneath the scope tab strip.
fn emit_search_input(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &QuickOpenState,
    inner_width_px: f32,
) {
    let mode = state.mode();
    let inner = QuickOpenMode::strip_prefix(&state.query);
    let a11y_label = mode.label();
    writer.begin_container(node, context.styles.shell.dock.input);
    if let Ok(ov) = kpui::types::LayoutOverride::new_checked(
        inner_width_px,
        QUICK_OPEN_INPUT_HEIGHT_PX,
        0.0,
        0.0,
        kpui::types::LayoutOverrideFlags::FIXED_W | kpui::types::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.a11y(SemanticRole::TextBox, &a11y_label);
    writer.a11y_value(inner);
    writer.icon_source(
        node.child(1),
        KodeIcon::Search.source(),
        context.styles.text.muted,
    );
    let prefix = mode.prefix();
    if !prefix.is_empty() {
        writer.text_static(node.child(2), context.styles.text.accent, prefix);
    }
    if inner.is_empty() {
        let ph = mode.placeholder();
        writer.text_styled(node.child(3), context.styles.text.dim, &ph);
    } else {
        let display = truncate_end(inner, 96);
        writer.text_styled(node.child(3), context.styles.text.body, &display);
    }
    writer.end();
}

/// Emits either the Go-to-Line live preview banner or the bounded result list.
fn emit_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &QuickOpenState,
    actions: &QuickOpenActions,
) {
    let mode = state.mode();
    if mode == QuickOpenMode::GoToLine {
        emit_go_to_line_preview(writer, context, node, state);
        return;
    }

    if state.loading && state.items.is_empty() && matches!(mode, QuickOpenMode::All | QuickOpenMode::Files) {
        let msg = crate::workbench_app::i18n::tr("cmd-qo-indexing");
        writer.text_styled(node.child(1), context.styles.text.dim, &msg);
        return;
    }
    if let Some(error) = &state.error {
        writer.text_styled(node.child(1), context.styles.text.error, error);
        return;
    }
    if state.items.is_empty() {
        let msg = crate::workbench_app::i18n::tr("cmd-qo-empty");
        writer.text_styled(node.child(1), context.styles.text.dim, &msg);
        return;
    }

    let idle_highlight_style = actions
        .match_highlight_style
        .unwrap_or(context.styles.shell.editor.selection_bg);
    let (scroll_offset, visible) = state.visible_window();
    for (slot, item) in visible.iter().enumerate() {
        let abs_index = scroll_offset + slot;
        let selected = abs_index == state.selected;
        let (highlight_style, highlight_kind) = if selected {
            // Avoid blending amber background pills over the solid accent fill; a crisp white
            // underline keeps matched prefixes sharp and WCAG AA compliant across all 12 themes.
            (context.styles.text.white, TextHighlightKind::Underline)
        } else {
            (idle_highlight_style, TextHighlightKind::Background)
        };
        emit_result_row(
            writer,
            context,
            node.child(10 + slot as u64),
            item,
            selected,
            (highlight_style, highlight_kind),
            actions.accept_row.map(|route| route.bind(abs_index as u64)),
        );
    }
}

/// Emits the live `:line[:col]` preview or validation error inside Go-to-Line mode.
fn emit_go_to_line_preview(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &QuickOpenState,
) {
    match &state.go_to_line {
        Ok(preview) => {
            let fg = if preview.clamped {
                context.styles.text.warn
            } else {
                context.styles.text.accent
            };
            writer.text_styled(node.child(1), fg, &preview.message);
        }
        Err(err) => {
            let fg = match err {
                crate::workbench_app::quick_open::GoToLineError::Empty => context.styles.text.dim,
                crate::workbench_app::quick_open::GoToLineError::InvalidSyntax => {
                    context.styles.text.error
                }
            };
            let msg = err.message();
            writer.text_styled(node.child(1), fg, &msg);
        }
    }
}

/// Emits one ranked result row with icon, matched-character highlights, subtitle, and badge.
fn emit_result_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    item: &QuickOpenItem,
    selected: bool,
    highlight: (StyleId, TextHighlightKind),
    action: Option<BoundAction>,
) {
    let (highlight_style, highlight_kind) = highlight;
    let (row_style, title_fg, subtitle_fg, badge_fg) = if selected {
        (
            context.styles.shell.controls.menu_item_active,
            context.styles.text.white,
            context.styles.text.white,
            context.styles.text.white,
        )
    } else {
        (
            context.styles.shell.controls.menu_item,
            context.styles.text.body,
            context.styles.text.dim,
            context.styles.text.dim,
        )
    };

    writer.begin_container(row, row_style);
    if let Some(bound) = action {
        writer.on_click(bound);
    }
    let (icon_source, icon_style) = match &item.kind {
        QuickOpenItemKind::File { .. } => crate::icons::theme::resolve_entry_icon(
            context.shell.settings.v5.icon_theme.as_str(),
            context.styles,
            &item.title,
            crate::icons::file_icons::EntryKind::File,
        ),
        _ => (item.icon, title_fg),
    };
    writer.icon_source(row.child(1), icon_source, icon_style);

    let (title_display, highlights) = build_truncated_highlights(
        &item.title,
        &item.match_positions,
        42,
        highlight_style,
        highlight_kind,
    );
    writer.text_styled(row.child(2), title_fg, &title_display);
    if !highlights.is_empty() {
        writer.text_highlights(&highlights);
    }

    if !item.subtitle.is_empty() {
        let subtitle = truncate_middle(&item.subtitle, 32);
        writer.text_styled(row.child(3), subtitle_fg, &subtitle);
    }

    if !item.badge.is_empty() {
        spacer(writer, context, row.child(4));
        writer.text_styled(row.child(5), badge_fg, &item.badge);
    }
    writer.end();
}

/// Emits the compact bottom status strip showing truncation warning and keyboard hints.
fn emit_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &QuickOpenState,
) {
    writer.container(node, context.styles.shell.dock.header, |writer| {
        if matches!(state.mode(), QuickOpenMode::All | QuickOpenMode::Files) && state.index.is_truncated() {
            let truncated = crate::workbench_app::i18n::tr("cmd-qo-truncated");
            writer.text_styled(node.child(1), context.styles.text.warn, &truncated);
        } else if state.mode() != QuickOpenMode::GoToLine && !state.items.is_empty() {
            let count_text = format!("{}/{}", state.selected + 1, state.items.len());
            writer.text_styled(node.child(1), context.styles.text.dim, &count_text);
        }
        spacer(writer, context, node.child(2));
        let hints = crate::workbench_app::i18n::tr("cmd-qo-footer-hints");
        writer.text_styled(node.child(3), context.styles.text.dim, &hints);
    });
}

/// Truncates `text` cleanly at Unicode scalar boundaries and returns valid `TextHighlight` spans.
fn build_truncated_highlights(
    text: &str,
    match_positions: &[usize],
    max_chars: usize,
    style: StyleId,
    kind: TextHighlightKind,
) -> (String, Vec<TextHighlight>) {
    let (display, was_truncated) = truncate_end_with_flag(text, max_chars);
    let truncated_len = if was_truncated {
        display.strip_suffix('…').map_or(display.len(), str::len)
    } else {
        display.len()
    };
    let mut highlights = Vec::new();
    for &byte_start in match_positions {
        if byte_start >= truncated_len || !display.is_char_boundary(byte_start) {
            continue;
        }
        let Some(ch) = display[byte_start..].chars().next() else {
            continue;
        };
        let byte_end = byte_start + ch.len_utf8();
        if byte_end > truncated_len || !display.is_char_boundary(byte_end) {
            continue;
        }
        let (Ok(start), Ok(end)) = (u32::try_from(byte_start), u32::try_from(byte_end)) else {
            continue;
        };
        if let Ok(hl) = TextHighlight::new_checked(start, end, style, kind) {
            highlights.push(hl);
        }
    }
    (display, highlights)
}

/// Safely truncates long strings from the end on Unicode character boundaries.
fn truncate_end(text: &str, max_chars: usize) -> String {
    truncate_end_with_flag(text, max_chars).0
}

/// Truncates `text` at `max_chars` and reports whether an ellipsis replaced trailing text.
fn truncate_end_with_flag(text: &str, max_chars: usize) -> (String, bool) {
    if text.chars().count() <= max_chars {
        return (text.to_owned(), false);
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    (out, true)
}

/// Safely truncates long directory paths in the middle to preserve tail context.
fn truncate_middle(text: &str, max_chars: usize) -> String {
    let total = text.chars().count();
    if total <= max_chars {
        return text.to_owned();
    }
    if max_chars <= 3 {
        return truncate_end(text, max_chars);
    }
    let keep_head = (max_chars - 1) / 2;
    let keep_tail = max_chars - 1 - keep_head;
    let head: String = text.chars().take(keep_head).collect();
    let tail: String = text.chars().skip(total - keep_tail).collect();
    format!("{head}…{tail}")
}

#[cfg(test)]
#[path = "quick_open/tests.rs"]
mod tests;
