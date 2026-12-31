// @author kongweiguang
#![deny(unsafe_code)]

//! Shared terminal row-content emitter used by both single and split leaf panes.
//!
//! Centralizes OSC-133 command-block gutter emission, ANSI/selection/find/link overlay
//! projection, cursor rendering, and IME preedit splicing so single and split panes never
//! drift apart in behavior or hit-test node keys (`row.child(1)` code layer, `row.child(2)` text,
//! `row.child(10)` gutter).

use kpui::prelude::{NodeKey, SlotWriter, StyleId, TextHighlight, TextPaintSpan};

use super::TerminalEmitExtras;
use super::chrome::emit_command_block_gutter;
use super::projection::{
    RowOverlays, format_line_with_cursor, project_row_decorations_with_overlays,
};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::emit::editor::ime_preedit::{ImePreeditStyles, splice_terminal_preedit};
use crate::workbench_app::shell_state::ActiveInput;
use crate::workbench_app::terminal::find::TerminalFindMatch;
use crate::workbench_app::terminal::layout_state::CommandBlockRowView;
use crate::workbench_app::terminal::links::HoveredTerminalLink;
use crate::workbench_app::terminal::{AnsiStyleRun, TerminalSelection};

/// Per-row emission inputs shared across single-pane and split-pane terminal grids.
pub(super) struct TerminalRowSpec<'a> {
    pub(super) line: &'a str,
    pub(super) runs: &'a [AnsiStyleRun],
    pub(super) abs_row: usize,
    pub(super) cursor_col: Option<usize>,
    pub(super) cursor_style: StyleId,
    pub(super) base_style: StyleId,
    pub(super) block: Option<&'a CommandBlockRowView>,
    pub(super) selection: Option<&'a TerminalSelection>,
    pub(super) find_matches: &'a [(TerminalFindMatch, bool)],
    pub(super) hovered_link: Option<HoveredTerminalLink>,
    pub(super) allow_ime_preedit: bool,
}

/// Emits one fixed-height monospace terminal row with gutter, ANSI spans, cursor, and IME preedit.
pub(super) fn emit_terminal_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: TerminalRowSpec<'_>,
    extras: &TerminalEmitExtras<'_>,
    node: NodeKey,
) {
    let hovered_range = row
        .hovered_link
        .filter(|h| h.abs_row == row.abs_row && h.start_byte < h.end_byte && h.end_byte <= row.line.len())
        .map(|h| h.start_byte..h.end_byte);
    let link_ranges = match hovered_range {
        Some(ref range) => std::slice::from_ref(range),
        None => &[],
    };
    let find_styles = extras.palette.and_then(|p| p.find_styles());
    let overlays = RowOverlays {
        find_matches: row.find_matches,
        link_ranges,
        find_active_bg: Some(
            find_styles.map_or(context.styles.editor_highlights.find_active_bg, |s| s.active_bg),
        ),
        find_active_fg: find_styles.map(|s| s.active_fg),
        find_match_bg: Some(
            find_styles.map_or(context.styles.editor_highlights.find_all_bg, |s| s.passive_bg),
        ),
    };
    writer.container(node, context.styles.shell.editor.row, |writer| {
        if let Some(block) = row.block {
            emit_command_block_gutter(writer, context, block, node.child(10));
        }
        writer.container(
            node.child(1),
            context.styles.shell.editor.code_layer,
            |writer| {
                if let Some(col) = row.cursor_col {
                    emit_cursor_row(writer, context, &row, col, overlays, extras, node);
                } else if row.line.is_empty() {
                    writer.text_static(node.child(2), row.base_style, "");
                } else {
                    let (spans, highlights) = project_row_decorations_with_overlays(
                        row.line,
                        row.runs,
                        row.abs_row,
                        None,
                        extras.palette,
                        row.selection,
                        overlays,
                    );
                    emit_styled_text(
                        writer,
                        node.child(2),
                        row.line,
                        row.base_style,
                        &spans,
                        &highlights,
                    );
                }
            },
        );
    });
}

/// Emits the cursor-bearing terminal row, splicing live IME preedit when authorized.
fn emit_cursor_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: &TerminalRowSpec<'_>,
    col: usize,
    overlays: RowOverlays<'_>,
    extras: &TerminalEmitExtras<'_>,
    node: NodeKey,
) {
    let (rendered, cursor_range) = format_line_with_cursor(row.line, col);
    let (spans, highlights) = project_row_decorations_with_overlays(
        &rendered,
        row.runs,
        row.abs_row,
        Some((cursor_range, row.cursor_style)),
        extras.palette,
        row.selection,
        overlays,
    );
    if row.allow_ime_preedit
        && context.shell.active_input == ActiveInput::Terminal
        && let Some(ime) = context.ime_composition.filter(|c| !c.is_empty())
    {
        let styles = ImePreeditStyles::from_context(context, &context.styles.editor_highlights);
        let (display, shifted, merged) = splice_terminal_preedit(
            &rendered,
            &spans,
            &highlights,
            cursor_range.0,
            ime,
            styles,
        );
        emit_styled_text(
            writer,
            node.child(2),
            &display,
            row.base_style,
            &shifted,
            &merged,
        );
    } else {
        emit_styled_text(
            writer,
            node.child(2),
            &rendered,
            row.base_style,
            &spans,
            &highlights,
        );
    }
}

/// Emits text with validated foreground spans and optional background highlights.
pub(super) fn emit_styled_text(
    writer: &mut SlotWriter,
    node: NodeKey,
    text: &str,
    base_style: StyleId,
    spans: &[TextPaintSpan],
    highlights: &[TextHighlight],
) {
    if !spans.is_empty() {
        writer.text_spans(node, text, spans, base_style);
    } else {
        writer.text_styled(node, base_style, text);
    }
    if !highlights.is_empty() {
        writer.text_highlights(highlights);
    }
}
