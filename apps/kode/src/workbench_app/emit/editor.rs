// @author kongweiguang

//! Center editor card with real registry tabs, top-edge accent, and syntax paint spans.

use kpui::prelude::{IconId, SlotWriter, TextPaintSpan, validate_text_paint_spans};
use kpui::types::text_span::compute_grapheme_boundaries;

use super::common::{RenderContext, command_action, icon_button, key};
use crate::workbench_app::chrome::text::SyntaxStyles;
use crate::workbench_app::messages::Command;
use crate::workbench_app::model::{EditorLineView, TabView};

/// Emits the flexible center editor island and its independent 34px tab bar.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    writer.container(
        key("kode/editor/card"),
        context.styles.shell.editor.card,
        |writer| {
            emit_tabbar(writer, context);
            emit_code(writer, context);
        },
    );
}

/// Emits unique real tabs and only Markdown preview, new-tab, and split actions.
fn emit_tabbar(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/editor/tabbar");
    writer.container(node, context.styles.shell.editor.tabbar, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.editor.tabs_scroll,
            |writer| {
                for tab in &context.view.tabs {
                    emit_tab(writer, context, tab, node.child(1));
                }
            },
        );
        writer.container(
            node.child(2),
            context.styles.shell.editor.tab_actions,
            |writer| {
                if context
                    .view
                    .tabs
                    .iter()
                    .any(|tab| tab.active && tab.markdown)
                {
                    icon_button(
                        writer,
                        node.child(3),
                        context.styles.shell.controls.icon_button,
                        IconId::Preview,
                        context.styles.text.muted,
                        command_action(context, Command::TogglePreview),
                    );
                }
                icon_button(
                    writer,
                    node.child(4),
                    context.styles.shell.controls.icon_button,
                    IconId::Plus,
                    context.styles.text.muted,
                    command_action(context, Command::NewTab),
                );
                icon_button(
                    writer,
                    node.child(5),
                    context.styles.shell.controls.icon_button,
                    IconId::DiffSideBySide,
                    context.styles.text.muted,
                    command_action(context, Command::SplitEditor),
                );
            },
        );
    });
}

/// Emits one tab with a 2px top-edge active marker and an independent close target.
fn emit_tab(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    tab: &TabView,
    parent: kpui::prelude::NodeKey,
) {
    let node = parent.child(tab.view_id.raw());
    let style = if tab.active {
        context.styles.shell.editor.tab_active
    } else {
        context.styles.shell.editor.tab
    };
    writer.begin_container(node, style);
    writer.on_click(context.routes.activate_tab.bind(tab.view_id.raw()));
    let accent = if tab.active {
        context.styles.shell.editor.tab_accent
    } else {
        context.styles.shell.editor.tab_accent_idle
    };
    writer.begin_container(node.child(1), accent);
    writer.end();
    writer.container(
        node.child(2),
        context.styles.shell.frame.topbar_group,
        |writer| {
            writer.icon(node.child(3), IconId::File, context.styles.text.muted);
            writer.text_styled(
                node.child(4),
                if tab.active {
                    context.styles.text.body
                } else {
                    context.styles.text.muted
                },
                &tab.label,
            );
            icon_button(
                writer,
                node.child(5),
                context.styles.shell.controls.icon_button,
                IconId::Close,
                context.styles.text.dim,
                context.routes.close_tab.bind(tab.view_id.raw()),
            );
        },
    );
    writer.end();
}

/// Emits only the controller-provided visible line slice and its right-aligned gutter.
fn emit_code(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/editor/surface");
    writer.container(node, context.styles.shell.editor.surface, |writer| {
        if !context.view.has_active_document {
            writer.text_static(
                node.child(1),
                context.styles.text.dim,
                "Open a file to begin.",
            );
            return;
        }
        if let Some(error) = &context.view.editor_error {
            writer.text_styled(node.child(2), context.styles.text.error, error);
            return;
        }
        if context.view.editor_lines.is_empty() {
            writer.text_static(node.child(3), context.styles.text.dim, "Empty file");
            return;
        }
        for line in &context.view.editor_lines {
            emit_line(writer, context, line, node);
        }
    });
}

/// Emits one 22px editor row with active-line background and validated syntax spans.
fn emit_line(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    line: &EditorLineView,
    parent: kpui::prelude::NodeKey,
) {
    let active = line.number == context.view.cursor_line;
    let node = parent.child(100 + line.number);
    let row_style = if active {
        context.styles.shell.editor.row_active
    } else {
        context.styles.shell.editor.row
    };
    writer.begin_container(node, row_style);
    writer.container(
        node.child(1),
        context.styles.shell.editor.gutter,
        |writer| {
            let number = line.number.to_string();
            writer.text_styled(
                node.child(2),
                if active {
                    context.styles.text.gutter_active
                } else {
                    context.styles.text.gutter_dim
                },
                &number,
            );
        },
    );
    writer.container(
        node.child(3),
        context.styles.shell.editor.code_layer,
        |writer| {
            if line.text.is_empty() {
                writer.text_static(node.child(4), context.styles.syntax.body, "");
            } else if let Some(spans) = paint_spans(line, &context.styles.syntax) {
                writer.text_spans(
                    node.child(4),
                    &line.text,
                    &spans,
                    context.styles.syntax.body,
                );
            } else {
                writer.text_styled(node.child(4), context.styles.syntax.body, &line.text);
            }
        },
    );
    writer.end();
}

/// Converts semantic ranges to the 12B ABI and independently validates every cluster edge.
fn paint_spans(line: &EditorLineView, styles: &SyntaxStyles) -> Option<Vec<TextPaintSpan>> {
    let spans: Vec<TextPaintSpan> = line
        .spans
        .iter()
        .map(|span| TextPaintSpan::new(span.start_byte, span.end_byte, styles.get(span.kind)))
        .collect();
    let boundaries = compute_grapheme_boundaries(&line.text);
    validate_text_paint_spans(&line.text, &spans, &boundaries)
        .ok()
        .map(|()| spans)
}
