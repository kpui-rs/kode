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
use crate::workbench_app::input::splitters::layout_override_fixed_w;
use crate::workbench_app::messages::Command;
use crate::workbench_app::quick_open::{QuickOpenItem, QuickOpenMode, QuickOpenState};

/// Preferred modal width for Quick Open / Command Palette, clamped for narrow windows.
const QUICK_OPEN_WIDTH_PX: f32 = 620.0;
/// Inner horizontal padding on both sides of `controls.dialog` (`padding(18.0)`).
const DIALOG_INNER_PAD_TOTAL_PX: f32 = 36.0;

/// Computes the clamped Quick Open modal width for a given viewport width.
pub(crate) fn quick_open_width_for(viewport_width: f32) -> f32 {
    if !viewport_width.is_finite() {
        return QUICK_OPEN_WIDTH_PX;
    }
    QUICK_OPEN_WIDTH_PX.min((viewport_width - 32.0).max(320.0))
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
    let _ = kpui::kit::Anchored::apply_box(
        writer,
        0.0,
        0.0,
        context.viewport.width.0.max(1.0),
        context.viewport.height.0.max(1.0),
    );
    writer.on_click(dismiss);
    writer.begin_container(card, context.styles.shell.controls.dialog);
    let width = quick_open_width_for(context.viewport.width.0);
    let offset_x = ((context.viewport.width.0 - width) * 0.5).max(8.0);
    let _ = kpui::kit::Anchored::apply_fixed_width(
        writer,
        offset_x,
        crate::workbench_app::picker::PICKER_TOP_OFFSET_PX,
        width,
    );
    writer.on_click(command_action(context, Command::Noop));

    emit_mode_pills(
        writer,
        context,
        card.child(1),
        state,
        &actions,
        (width - DIALOG_INNER_PAD_TOTAL_PX).max(200.0),
    );
    emit_search_input(writer, context, card.child(2), state);
    emit_body(writer, context, card.child(3), state, &actions);
    emit_footer(writer, context, card.child(4), state);

    writer.end();
    writer.end();
}

/// Emits compact IDEA-style underline mode tabs plus a right-aligned pin icon toggle.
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
    for (idx, mode) in QuickOpenMode::ALL.into_iter().enumerate() {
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
        if let Some(bound) = actions.mode_pills[idx] {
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
            KodeIcon::Tag,
            pin_ink,
            keep_open_action,
            (SemanticRole::ToggleButton, &keep_lbl),
        );
    }
    writer.end();
}

/// Emits the search input row with icon, active mode prefix badge, and live query/placeholder.
fn emit_search_input(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &QuickOpenState,
) {
    let mode = state.mode();
    let inner = QuickOpenMode::strip_prefix(&state.query);
    writer.container(node, context.styles.shell.dock.input, |writer| {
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
    });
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

    if state.loading && state.items.is_empty() && mode == QuickOpenMode::Files {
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

    let highlight_style = actions
        .match_highlight_style
        .unwrap_or(context.styles.shell.editor.selection_bg);
    let (scroll_offset, visible) = state.visible_window();
    for (slot, item) in visible.iter().enumerate() {
        let abs_index = scroll_offset + slot;
        let selected = abs_index == state.selected;
        emit_result_row(
            writer,
            context,
            node.child(10 + slot as u64),
            item,
            selected,
            highlight_style,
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
    highlight_style: StyleId,
    action: Option<BoundAction>,
) {
    let row_style = if selected {
        context.styles.shell.dock.tree_row_selected
    } else {
        context.styles.shell.controls.menu_item
    };
    let title_fg = context.styles.text.body;
    let subtitle_fg = if selected {
        context.styles.text.muted
    } else {
        context.styles.text.dim
    };

    writer.begin_container(row, row_style);
    if let Some(bound) = action {
        writer.on_click(bound);
    }
    writer.icon_source(row.child(1), item.icon, title_fg);

    let (title_display, highlights) =
        build_truncated_highlights(&item.title, &item.match_positions, 42, highlight_style);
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
        writer.text_styled(row.child(5), context.styles.text.dim, &item.badge);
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
        if state.mode() == QuickOpenMode::Files && state.index.is_truncated() {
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
        if let Ok(hl) = TextHighlight::new_checked(start, end, style, TextHighlightKind::Background)
        {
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
mod tests {
    use super::*;

    #[test]
    fn unicode_truncation_never_splits_multibyte_chars() {
        let cjk = "crates/核心模块/文件索引/超级长的目录名称.rs";
        let end = truncate_end(cjk, 12);
        assert!(end.ends_with('…'));
        assert!(end.chars().count() <= 12);

        let mid = truncate_middle(cjk, 14);
        assert!(mid.contains('…'));
        assert!(mid.chars().count() <= 14);
    }

    #[test]
    fn truncated_highlights_stay_within_valid_utf8_boundaries() {
        let title = "保存当前文件到磁盘非常长标题";
        let positions = vec![0_usize, 6, 30];
        let (display, highlights) = build_truncated_highlights(title, &positions, 8, StyleId(42));
        for hl in &highlights {
            let start = hl.start_byte() as usize;
            let end = hl.end_byte() as usize;
            assert!(start < end);
            assert!(end <= display.len());
            assert!(display.is_char_boundary(start));
            assert!(display.is_char_boundary(end));
            assert_eq!(hl.kind(), TextHighlightKind::Background);
        }
        assert_eq!(highlights.len(), 2);
    }

    #[test]
    fn quick_open_width_clamps_for_narrow_and_wide_viewports() {
        assert_eq!(quick_open_width_for(1280.0), 620.0);
        assert_eq!(quick_open_width_for(500.0), 468.0);
        assert_eq!(quick_open_width_for(300.0), 320.0);
        assert_eq!(quick_open_width_for(f32::NAN), 620.0);
    }
}
