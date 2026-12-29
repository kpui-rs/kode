// @author kongweiguang
#![deny(unsafe_code)]

//! Syntax-highlighted multi-line context preview pane for the floating Find in Files modal.

use kode_core::search::SearchHit;
use kpui::prelude::{NodeKey, SlotWriter, TextHighlight, TextHighlightKind};

use crate::search_panel::modal_state::{ModalPreviewContext, PreviewTokenKind};
use crate::workbench_app::emit::common::RenderContext;

use super::inputs::apply_fixed_h;

/// Emits the bottom context preview pane using cached syntax tokens (zero UI disk I/O).
pub(super) fn emit_preview_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    selected: Option<&SearchHit>,
    preview_ctx: Option<&ModalPreviewContext>,
    preview_h: f32,
) {
    writer.begin_container(node.child(20), context.styles.shell.dock.body);
    apply_fixed_h(writer, preview_h);
    let Some(hit) = selected else {
        writer.container(node.child(21), context.styles.shell.dock.tree_row, |pw| {
            let empty = crate::workbench_app::i18n::tr("common-find-no-selection");
            pw.text_styled(node.child(22), context.styles.text.dim, &empty);
        });
        writer.end();
        return;
    };

    let header = format!("{}:{}", hit.path, hit.line);
    writer.container(node.child(21), context.styles.shell.dock.header, |hw| {
        hw.text_styled(node.child(22), context.styles.text.title, &header);
    });

    if let Some(ctx) = preview_ctx
        && ctx.path == hit.path
        && !ctx.lines.is_empty()
    {
        let max_lines = ((preview_h - 30.0) / 18.0).floor().max(1.0) as usize;
        for (slot, line) in ctx.lines.iter().take(max_lines).enumerate() {
            let row_node = node.child(200 + slot as u64);
            let row_style = if line.is_target {
                context.styles.shell.dock.tree_row_selected
            } else {
                context.styles.shell.dock.tree_row
            };
            writer.begin_container(row_node, row_style);
            let ln = format!("{:>4} ", line.line_number);
            writer.text_styled(row_node.child(1), context.styles.text.dim, &ln);

            let dominant_style = line
                .tokens
                .first()
                .map_or(context.styles.text.body, |tok| token_style(context, tok.kind));
            writer.text_styled(row_node.child(2), dominant_style, &line.text);
            if line.is_target
                && let Some((ms, me)) = line.match_bytes
                && me <= line.text.len()
                && line.text.is_char_boundary(ms)
                && line.text.is_char_boundary(me)
                && let (Ok(s), Ok(e)) = (u32::try_from(ms), u32::try_from(me))
                && let Ok(hl) = TextHighlight::new_checked(
                    s,
                    e,
                    context.styles.search_panel.match_highlight_bg,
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
        writer.container(node.child(23), context.styles.shell.dock.tree_row, |bw| {
            bw.text_styled(node.child(24), context.styles.text.body, body);
        });
    }
    writer.end();
}

/// Maps preview token kinds to active theme text styles.
fn token_style(
    context: &RenderContext<'_>,
    kind: PreviewTokenKind,
) -> kpui::prelude::StyleId {
    match kind {
        PreviewTokenKind::Keyword => context.styles.text.accent,
        PreviewTokenKind::StringLit => context.styles.text.muted,
        PreviewTokenKind::Comment => context.styles.text.dim,
        PreviewTokenKind::Number => context.styles.text.warn,
        PreviewTokenKind::TypeName | PreviewTokenKind::Function => context.styles.text.title,
    }
}
