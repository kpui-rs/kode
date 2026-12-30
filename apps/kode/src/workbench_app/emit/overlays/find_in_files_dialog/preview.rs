// @author kongweiguang
#![deny(unsafe_code)]

//! Thin file context strip and multi-color syntax-highlighted code preview pane for Find/Replace.

use kode_core::search::SearchHit;
use kpui::prelude::{
    NodeKey, SlotWriter, StyleId, TextHighlight, TextHighlightKind, TextPaintSpan,
};

use crate::search_panel::modal_state::{ModalPreviewContext, PreviewTokenKind};
use crate::workbench_app::emit::common::{RenderContext, spacer};

use super::inputs::apply_fixed_h;

/// Thin `24px` file context bar separating the match list from the code preview.
const CONTEXT_STRIP_H_PX: f32 = 24.0;
/// Line height inside the code preview matching monospace readability.
const PREVIEW_LINE_H_PX: f32 = 18.0;

/// Emits Row 6: thin `24px` file context strip (`filename` + muted parent path) and syntax preview.
pub(super) fn emit_preview_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    selected: Option<&SearchHit>,
    preview_ctx: Option<&ModalPreviewContext>,
    preview_h: f32,
) {
    writer.begin_container(node.child(20), context.styles.shell.editor.surface);
    apply_fixed_h(writer, preview_h);
    let Some(hit) = selected else {
        writer.container(node.child(21), context.styles.shell.dock.tree_row, |pw| {
            let empty = crate::workbench_app::i18n::tr("common-find-no-selection");
            pw.text_styled(node.child(22), context.styles.text.dim, &empty);
        });
        writer.end();
        return;
    };

    let (filename, parent_dir) = split_filename_and_parent(&hit.path);
    writer.begin_container(node.child(21), context.styles.shell.dock.header);
    apply_fixed_h(writer, CONTEXT_STRIP_H_PX);
    writer.container(node.child(22), context.styles.shell.frame.fit_row, |hw| {
        hw.text_styled(node.child(25), context.styles.text.title, filename);
        if !parent_dir.is_empty() {
            hw.text_styled(node.child(26), context.styles.text.dim, parent_dir);
        }
    });
    spacer(writer, context, node.child(27));
    writer.end();

    if let Some(ctx) = preview_ctx
        && ctx.path == hit.path
        && !ctx.lines.is_empty()
    {
        let max_lines = ((preview_h - CONTEXT_STRIP_H_PX - 6.0) / PREVIEW_LINE_H_PX)
            .floor()
            .max(1.0) as usize;
        for (slot, line) in ctx.lines.iter().take(max_lines).enumerate() {
            let row_node = node.child(200 + slot as u64);
            let row_style = if line.is_target {
                context.styles.shell.editor.row_active
            } else {
                context.styles.shell.editor.row
            };
            writer.begin_container(row_node, row_style);
            apply_fixed_h(writer, PREVIEW_LINE_H_PX);
            let ln = format!("{:>4}  ", line.line_number);
            writer.text_styled(row_node.child(1), context.styles.text.gutter_dim, &ln);

            let spans = build_syntax_paint_spans(context, &line.text, &line.tokens);
            if spans.is_empty() {
                writer.text_styled(row_node.child(2), context.styles.syntax.body, &line.text);
            } else {
                writer.text_spans(row_node.child(2), &line.text, &spans, context.styles.syntax.body);
            }
            if line.is_target
                && let Some((ms, me)) = line.match_bytes
                && me <= line.text.len()
                && line.text.is_char_boundary(ms)
                && line.text.is_char_boundary(me)
                && let (Ok(s), Ok(e)) = (u32::try_from(ms), u32::try_from(me))
                && let Ok(hl) = TextHighlight::new_checked(
                    s,
                    e,
                    context.styles.editor_highlights.find_active_bg,
                    TextHighlightKind::Background,
                )
            {
                writer.text_highlights(&[hl]);
            }
            writer.end();
        }
    } else {
        let body = if hit.snippet.is_empty() {
            hit.matched_text.as_str()
        } else {
            hit.snippet.as_ref()
        };
        writer.container(node.child(23), context.styles.shell.editor.row, |bw| {
            bw.text_styled(node.child(24), context.styles.syntax.body, body);
        });
    }
    writer.end();
}

/// Splits a workspace-relative path into `(filename, parent_dir)`.
fn split_filename_and_parent(path: &str) -> (&str, &str) {
    if let Some((parent, name)) = path.rsplit_once(['/', '\\']) {
        (name, parent)
    } else {
        (path, "")
    }
}

/// Converts preview tokens into validated non-overlapping `TextPaintSpan` entries.
fn build_syntax_paint_spans(
    context: &RenderContext<'_>,
    text: &str,
    tokens: &[crate::search_panel::modal_state::ModalPreviewToken],
) -> Vec<TextPaintSpan> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut cursor = 0_usize;
    for tok in tokens {
        if tok.start_byte < cursor
            || tok.start_byte >= tok.end_byte
            || tok.end_byte > text.len()
            || !text.is_char_boundary(tok.start_byte)
            || !text.is_char_boundary(tok.end_byte)
        {
            continue;
        }
        if let (Ok(s), Ok(e)) = (u32::try_from(tok.start_byte), u32::try_from(tok.end_byte)) {
            out.push(TextPaintSpan::new(s, e, token_style(context, tok.kind)));
            cursor = tok.end_byte;
        }
    }
    out
}

/// Maps preview token kinds directly to active theme monospace syntax styles.
fn token_style(context: &RenderContext<'_>, kind: PreviewTokenKind) -> StyleId {
    match kind {
        PreviewTokenKind::Keyword => context.styles.syntax.keyword,
        PreviewTokenKind::StringLit => context.styles.syntax.string,
        PreviewTokenKind::Comment => context.styles.syntax.comment,
        PreviewTokenKind::Number => context.styles.syntax.number,
        PreviewTokenKind::TypeName => context.styles.syntax.type_,
        PreviewTokenKind::Function => context.styles.syntax.function,
    }
}
