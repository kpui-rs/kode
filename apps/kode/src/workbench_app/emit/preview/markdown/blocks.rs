// @author kongweiguang
#![deny(unsafe_code)]

//! Structured GFM table grid, Mermaid diagram card, local image/SVG, and syntax code emitters.

use std::collections::BTreeMap;

use kode_editor::LexerState;
use kode_preview::{MermaidDiagram, RichInline, SvgValidation, TableColumnAlign};
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};
use kpui::types::{ImageKey, LayoutOverride, LayoutOverrideFlags, TextPaintSpan};
use kpui::types::text_span::compute_grapheme_boundaries;

use super::inline_emit::emit_rich_inline;
use crate::workbench_app::chrome::text::SyntaxStyles;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::syntax::syntax_line;

/// Maximum body rows rendered per visible GFM table card.
const MAX_TABLE_ROWS: usize = 64;
/// Maximum Mermaid node chips drawn in the structured preview row.
const MAX_MERMAID_CHIPS: usize = 12;
/// Maximum Mermaid edges listed beneath the diagram chips.
const MAX_MERMAID_EDGE_ROWS: usize = 12;

/// Emits a real GFM grid table with header background, zebra rows, column alignment, and inline spans.
pub(super) fn emit_grid_table(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    alignments: &[TableColumnAlign],
    header_inlines: &[RichInline],
    row_inlines: &[Vec<RichInline>],
) {
    let ps = &context.styles.shell.preview;
    let col_count = header_inlines
        .len()
        .max(row_inlines.iter().map(Vec::len).max().unwrap_or(0));
    if col_count == 0 {
        return;
    }
    writer.container(node, ps.table_card, |writer| {
        if !header_inlines.is_empty() {
            let h_node = node.child(1);
            writer.container(h_node, ps.table_header_row, |writer| {
                for col in 0..col_count {
                    let cell_style = table_cell_style(ps, alignments.get(col).copied());
                    let cell_node = h_node.child(1 + col as u64);
                    writer.container(cell_node, cell_style, |writer| {
                        let content = header_inlines
                            .get(col)
                            .cloned()
                            .unwrap_or_default();
                        emit_rich_inline(
                            writer,
                            cell_node.child(1),
                            &content,
                            ps.inline_bold,
                            ps,
                        );
                    });
                }
            });
        }
        for (r_idx, row_cells) in row_inlines.iter().take(MAX_TABLE_ROWS).enumerate() {
            let r_node = node.child(10 + r_idx as u64);
            let row_style = if r_idx % 2 == 0 {
                ps.table_row_even
            } else {
                ps.table_row_odd
            };
            writer.container(r_node, row_style, |writer| {
                for col in 0..col_count {
                    let cell_style = table_cell_style(ps, alignments.get(col).copied());
                    let cell_node = r_node.child(1 + col as u64);
                    writer.container(cell_node, cell_style, |writer| {
                        let content = row_cells.get(col).cloned().unwrap_or_default();
                        emit_rich_inline(
                            writer,
                            cell_node.child(1),
                            &content,
                            ps.paragraph,
                            ps,
                        );
                    });
                }
            });
        }
    });
}

const fn table_cell_style(
    ps: &crate::workbench_app::chrome::layout::PreviewStyles,
    align: Option<TableColumnAlign>,
) -> kpui::prelude::StyleId {
    match align {
        Some(TableColumnAlign::Center) => ps.table_cell_center,
        Some(TableColumnAlign::Right) => ps.table_cell_right,
        _ => ps.table_cell_left,
    }
}

/// Emits a structured Mermaid diagram card with badge, direction, node chips, and edge list.
pub(super) fn emit_mermaid_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    raw: &str,
    diagram: &MermaidDiagram,
) {
    let ps = &context.styles.shell.preview;
    writer.container(node, ps.mermaid_card, |writer| {
        let header = node.child(1);
        writer.container(header, ps.mermaid_header, |writer| {
            let title = match diagram.direction.as_deref() {
                Some(dir) => format!("{} · {dir}", diagram.kind.label()),
                None => diagram.kind.label().to_owned(),
            };
            writer.text_styled(header.child(1), context.styles.text.accent, &title);
            let counts = format!("{} nodes · {} edges", diagram.nodes.len(), diagram.edges.len());
            writer.text_styled(header.child(2), context.styles.text.dim, &counts);
        });
        if !diagram.nodes.is_empty() {
            let nodes_row = node.child(2);
            writer.container(nodes_row, ps.mermaid_node_row, |writer| {
                for (idx, item) in diagram.nodes.iter().take(MAX_MERMAID_CHIPS).enumerate() {
                    let chip = nodes_row.child(1 + idx as u64);
                    writer.container(chip, ps.mermaid_node, |writer| {
                        writer.text_styled(chip.child(1), context.styles.text.body, &item.label);
                    });
                }
            });
            for (idx, edge) in diagram.edges.iter().take(MAX_MERMAID_EDGE_ROWS).enumerate() {
                let arrow = match edge.label.as_deref() {
                    Some(lbl) => format!("  {} ── {lbl} ──▶ {}", edge.from, edge.to),
                    None => format!("  {} ──────▶ {}", edge.from, edge.to),
                };
                writer.text_styled(node.child(20 + idx as u64), context.styles.text.muted, &arrow);
            }
        } else {
            // Unrecognized or structural Mermaid syntax falls back cleanly to syntax-colored card.
            writer.container(node.child(3), ps.code_body, |writer| {
                emit_highlighted_code_block(
                    writer,
                    node.child(3),
                    "text",
                    raw,
                    &context.styles.syntax,
                );
            });
        }
    });
}

/// Emits a resolved local raster sprite, validated SVG card, or clean alt/path fallback.
pub(super) fn emit_markdown_image(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    alt: &str,
    src: &str,
    local_images: &BTreeMap<String, ImageKey>,
    local_svgs: &BTreeMap<String, SvgValidation>,
) {
    let ps = &context.styles.shell.preview;
    if let Some(&image_key) = local_images.get(src) {
        writer.container(node, ps.image_card, |writer| {
            writer.image_sprite(node.child(1), image_key, context.styles.shell.editor.surface);
            if let Ok(spec) = LayoutOverride::new_checked(
                280.0,
                160.0,
                0.0,
                0.0,
                LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
            ) {
                writer.set_layout_override(spec);
            }
            if !alt.is_empty() {
                writer.text_styled(node.child(2), context.styles.text.dim, alt);
            }
        });
        return;
    }
    if let Some(svg) = local_svgs.get(src) {
        writer.container(node, ps.image_card, |writer| {
            let label = format!("SVG · {alt} ({} nodes, {} paths)", svg.nodes, svg.paths);
            writer.text_styled(node.child(1), context.styles.text.accent, &label);
            writer.text_styled(node.child(2), context.styles.text.dim, src);
        });
        return;
    }
    let label = crate::workbench_app::i18n::tr_args(
        "editor-preview-image-alt",
        &[
            ("alt", kode_core::i18n::ArgValue::Str(alt)),
            ("src", kode_core::i18n::ArgValue::Str(src)),
        ],
    );
    writer.text_styled(node, context.styles.text.accent, &label);
}

/// Emits a fenced Markdown code block with stateful `FastLexer` syntax highlighting.
pub(super) fn emit_highlighted_code_block(
    writer: &mut SlotWriter,
    node: NodeKey,
    language: &str,
    code: &str,
    styles: &SyntaxStyles,
) {
    let lower = language.trim().to_ascii_lowercase();
    let ext = match lower.as_str() {
        "rust" | "rs" => "rs",
        "typescript" | "ts" | "tsx" => "ts",
        "javascript" | "js" | "jsx" => "js",
        "python" | "py" => "py",
        "json" | "jsonc" => "json",
        "toml" => "toml",
        "markdown" | "md" => "md",
        "yaml" | "yml" => "yaml",
        "html" => "html",
        "css" => "css",
        "sh" | "bash" | "shell" | "ps1" | "pwsh" => "sh",
        other if !other.is_empty() && other.bytes().all(|b| b.is_ascii_alphanumeric()) => other,
        _ => "",
    };
    if ext.is_empty() {
        writer.text_styled(node, styles.body, code);
        return;
    }
    let pseudo_path = format!("fence.{ext}");
    let mut lexer_state = LexerState::INITIAL;
    for (idx, line) in code.lines().take(256).enumerate() {
        let row_node = node.child(idx as u64);
        if line.is_empty() {
            writer.text_static(row_node, styles.body, "");
            continue;
        }
        let spans_opt = syntax_line(&pseudo_path, line, &mut lexer_state)
            .ok()
            .and_then(|raw| {
                if raw.is_empty() {
                    return None;
                }
                let mapped: Vec<TextPaintSpan> = raw
                    .iter()
                    .map(|s| TextPaintSpan::new(s.start_byte, s.end_byte, styles.get(s.kind)))
                    .collect();
                let bounds = compute_grapheme_boundaries(line);
                kpui::prelude::validate_text_paint_spans(line, &mapped, &bounds)
                    .ok()
                    .map(|()| mapped)
            });
        if let Some(spans) = spans_opt {
            writer.text_spans(row_node, line, &spans, styles.body);
        } else {
            writer.text_styled(row_node, styles.body, line);
        }
    }
}

/// Emits a working code Copy badge bound to `PreviewAction` clipboard copy.
pub(super) fn emit_code_copy_chip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    block_idx: usize,
    copy_active: bool,
) {
    let label = if copy_active { "Copied" } else { "Copy" };
    writer.begin_container(node, context.styles.shell.git_diff.log_chip);
    writer.a11y(SemanticRole::Button, label);
    writer.on_click(context.routes.preview_action.bind(crate::workbench_app::messages::preview_actions::encode_copy_code(block_idx)));
    writer.text_styled(node.child(1), context.styles.text.inherit_sm, label);
    writer.end();
}
