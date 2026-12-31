// @author kongweiguang
#![deny(unsafe_code)]

//! Rich structured Markdown projection with `H1..H6` hierarchy, inline spans, real tables,
//! Mermaid cards, ordered list numbering, sync anchors, and CRLF-safe task toggles.

use super::inline::{RichInline, TableColumnAlign, parse_inline, slice_rich_inline};
use super::mermaid::{MermaidDiagram, parse_mermaid};
use super::rich_blocks::{
    MAX_RICH_TEXT_CHUNK_BYTES, parse_inline_image, push_heading, push_list, push_table,
    split_utf8_chunks, strip_blockquote_prefix,
};
use super::{MarkdownBlockKind, MarkdownPreview};

/// Piecewise-linear scroll sync anchor pairing a 1-based source line with preview Y pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewSyncAnchor {
    /// One-based physical line in the Markdown source buffer.
    pub source_line: u64,
    /// Cumulative logical Y offset in the rendered Markdown preview column.
    pub preview_y: f32,
}

/// One outline entry in the Markdown Table of Contents rail (`H1..H3`).
#[derive(Clone, Debug, PartialEq)]
pub struct TocItem {
    /// Heading level (`1..=3`).
    pub level: u8,
    /// Plain heading label text.
    pub title: String,
    /// Stable GitHub-style anchor slug for `#slug` navigation.
    pub slug: String,
    /// One-based source line for click-to-scroll and sync highlighting.
    pub source_line: u64,
    /// Logical Y coordinate inside the rendered preview document.
    pub preview_y: f32,
}

/// One structured GFM block ready for native rich rendering (no discarded HTML string).
#[derive(Clone, Debug, PartialEq)]
pub enum RichMarkdownBlock {
    /// ATX/Setext heading with exact level (`1..=6`), inline spans, and anchor slug.
    Heading {
        level: u8,
        text: String,
        inline: RichInline,
        slug: String,
        source_line: u64,
        y: f32,
    },
    /// Paragraph retaining structured inline formatting and clickable links.
    Paragraph {
        text: String,
        inline: RichInline,
        source_line: u64,
        y: f32,
    },
    /// Ordered, bullet, or interactive GFM task-list item with real numbering.
    ListItem {
        ordered: bool,
        order_index: u64,
        depth: u8,
        text: String,
        inline: RichInline,
        task: Option<bool>,
        source_line: u64,
        y: f32,
    },
    /// Blockquote with left accent bar styling and inline spans.
    Blockquote {
        text: String,
        inline: RichInline,
        source_line: u64,
        y: f32,
    },
    /// Syntax-highlighted fenced code block retaining exact copy payload.
    CodeBlock {
        language: String,
        code: String,
        source_line: u64,
        y: f32,
    },
    /// Structured Mermaid diagram block parsed into nodes, edges, and raw fallback code.
    Mermaid {
        raw: String,
        diagram: MermaidDiagram,
        source_line: u64,
        y: f32,
    },
    /// GFM table with separated headers, column alignments, and inline-formatted cells.
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
        alignments: Vec<TableColumnAlign>,
        header_inlines: Vec<RichInline>,
        row_inlines: Vec<Vec<RichInline>>,
        source_line: u64,
        y: f32,
    },
    /// Standalone image reference (`![alt](src)`).
    Image {
        alt: String,
        src: String,
        source_line: u64,
        y: f32,
    },
    /// Thematic break horizontal rule (`---`, `***`, or `___`).
    HorizontalRule {
        source_line: u64,
        y: f32,
    },
}

/// Complete structured Markdown preview document with TOC and bidirectional sync anchors.
#[derive(Clone, Debug, PartialEq)]
pub struct RichMarkdownDoc {
    /// Ordered rich blocks covering the entire document (no 128-row cap).
    pub blocks: Vec<RichMarkdownBlock>,
    /// Extracted `H1..H3` Table of Contents items.
    pub toc: Vec<TocItem>,
    /// Monotonic `(source_line, preview_y)` anchors for bidirectional scroll sync.
    pub anchors: Vec<PreviewSyncAnchor>,
    /// Total estimated height in logical pixels.
    pub total_height_px: f32,
}

impl RichMarkdownDoc {
    /// Resolves a `#heading-anchor` fragment against all `H1..H6` headings in the document.
    #[must_use]
    pub fn heading_line_for_anchor(&self, raw_anchor: &str) -> Option<u64> {
        let trimmed = raw_anchor.trim().trim_start_matches('#');
        if trimmed.is_empty() {
            return None;
        }
        let normalized = super::inline::heading_slug(trimmed);
        let lower = trimmed.to_lowercase();
        let mut fallback = None;
        for block in &self.blocks {
            if let RichMarkdownBlock::Heading {
                slug, source_line, ..
            } = block
            {
                if *slug == lower || (!normalized.is_empty() && *slug == normalized) {
                    return Some(*source_line);
                }
                if fallback.is_none() && slug.to_lowercase() == lower {
                    fallback = Some(*source_line);
                }
            }
        }
        fallback
    }
}

/// Builds a full [`RichMarkdownDoc`] from a parsed [`MarkdownPreview`] with zero row truncation.
#[must_use]
pub fn build_rich_markdown(preview: &MarkdownPreview) -> RichMarkdownDoc {
    let mut blocks = Vec::new();
    let mut toc = Vec::new();
    let mut anchors = Vec::new();
    let mut y = 16.0_f32;
    for block in preview.blocks() {
        anchors.push(PreviewSyncAnchor {
            source_line: block.source_lines().start,
            preview_y: y,
        });
        y = push_rich_block(block, y, &mut blocks, &mut toc);
    }
    RichMarkdownDoc {
        blocks,
        toc,
        anchors,
        total_height_px: y,
    }
}

/// Returns the active TOC heading index at `scroll_y` (last heading above or near viewport top).
#[must_use]
pub fn active_toc_index(toc: &[TocItem], scroll_y: f32) -> Option<usize> {
    if toc.is_empty() {
        return None;
    }
    let threshold = if scroll_y.is_finite() {
        scroll_y.max(0.0) + 28.0
    } else {
        0.0
    };
    let mut active = 0_usize;
    for (idx, item) in toc.iter().enumerate() {
        if item.preview_y <= threshold {
            active = idx;
        } else {
            break;
        }
    }
    Some(active)
}

fn push_rich_block(
    block: &super::MarkdownBlock,
    y: f32,
    blocks: &mut Vec<RichMarkdownBlock>,
    toc: &mut Vec<TocItem>,
) -> f32 {
    let start_line = block.source_lines().start;
    match block.kind() {
        MarkdownBlockKind::Heading { level } => {
            push_heading(block, *level, start_line, y, blocks, toc)
        }
        MarkdownBlockKind::FencedCode { language } => {
            let code = block
                .lines()
                .iter()
                .map(|l| l.text())
                .collect::<Vec<_>>()
                .join("\n");
            if language.trim().eq_ignore_ascii_case("mermaid") {
                let diagram = parse_mermaid(&code);
                let extra_h = (diagram.nodes.len().max(1) as f32 * 24.0).clamp(96.0, 260.0);
                blocks.push(RichMarkdownBlock::Mermaid {
                    raw: code,
                    diagram,
                    source_line: start_line,
                    y,
                });
                return y + 48.0 + extra_h;
            }
            let line_count = block.lines().len().max(1) as f32;
            blocks.push(RichMarkdownBlock::CodeBlock {
                language: language.clone(),
                code,
                source_line: start_line,
                y,
            });
            y + 28.0 + line_count * 24.0
        }
        MarkdownBlockKind::Table => push_table(block, start_line, y, blocks),
        MarkdownBlockKind::List { ordered } => push_list(block, *ordered, y, blocks),
        MarkdownBlockKind::Blockquote => push_blockquote(block, start_line, y, blocks),
        MarkdownBlockKind::Paragraph => push_paragraph(block, y, blocks),
        MarkdownBlockKind::HorizontalRule => {
            blocks.push(RichMarkdownBlock::HorizontalRule {
                source_line: start_line,
                y,
            });
            y + 20.0
        }
    }
}

fn push_blockquote(
    block: &super::MarkdownBlock,
    start_line: u64,
    y: f32,
    blocks: &mut Vec<RichMarkdownBlock>,
) -> f32 {
    let raw = block
        .lines()
        .iter()
        .map(|l| strip_blockquote_prefix(l.text()))
        .collect::<Vec<_>>()
        .join("\n");
    let full_inline = parse_inline(&raw);
    let chunks = split_utf8_chunks(&full_inline.text, MAX_RICH_TEXT_CHUNK_BYTES);
    let chunk_count = chunks.len().max(1) as f32;
    let mut cursor = 0_usize;
    for (idx, chunk) in chunks.into_iter().enumerate() {
        let start = full_inline.text[cursor..]
            .find(chunk)
            .map_or(cursor, |rel| cursor + rel);
        let end = start + chunk.len();
        cursor = end;
        let inline = slice_rich_inline(&full_inline, start, end);
        blocks.push(RichMarkdownBlock::Blockquote {
            text: chunk.to_owned(),
            inline,
            source_line: start_line,
            y: y + idx as f32 * 22.0,
        });
    }
    y + 12.0 + chunk_count * 22.0
}

fn push_paragraph(block: &super::MarkdownBlock, mut y: f32, blocks: &mut Vec<RichMarkdownBlock>) -> f32 {
    for line in block.lines() {
        if let Some((alt, src)) = parse_inline_image(line.text()) {
            blocks.push(RichMarkdownBlock::Image {
                alt,
                src,
                source_line: line.source_line(),
                y,
            });
            y += 180.0;
        } else {
            let full_inline = parse_inline(line.text());
            let mut cursor = 0_usize;
            for chunk in split_utf8_chunks(&full_inline.text, MAX_RICH_TEXT_CHUNK_BYTES) {
                let start = full_inline.text[cursor..]
                    .find(chunk)
                    .map_or(cursor, |rel| cursor + rel);
                let end = start + chunk.len();
                cursor = end;
                let inline = slice_rich_inline(&full_inline, start, end);
                blocks.push(RichMarkdownBlock::Paragraph {
                    text: chunk.to_owned(),
                    inline,
                    source_line: line.source_line(),
                    y,
                });
                y += 24.0;
            }
        }
    }
    y + 8.0
}

/// Piecewise-linear interpolation mapping a 1-based source line to preview Y pixels.
#[must_use]
pub fn interpolate_preview_y(anchors: &[PreviewSyncAnchor], source_line: u64) -> f32 {
    let Some(first) = anchors.first() else {
        return 0.0;
    };
    if source_line <= first.source_line || anchors.len() == 1 {
        return first.preview_y;
    }
    for pair in anchors.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if source_line <= b.source_line {
            let span = b.source_line.saturating_sub(a.source_line).max(1) as f32;
            let t = source_line.saturating_sub(a.source_line) as f32 / span;
            return a.preview_y + (b.preview_y - a.preview_y) * t.clamp(0.0, 1.0);
        }
    }
    anchors.last().map_or(0.0, |a| a.preview_y)
}

/// Piecewise-linear interpolation mapping preview Y pixels back to a 1-based source line.
#[must_use]
pub fn interpolate_source_line(anchors: &[PreviewSyncAnchor], preview_y: f32) -> u64 {
    let Some(first) = anchors.first() else {
        return 1;
    };
    if !preview_y.is_finite() || preview_y <= first.preview_y || anchors.len() == 1 {
        return first.source_line;
    }
    for pair in anchors.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if preview_y <= b.preview_y {
            let span = (b.preview_y - a.preview_y).max(0.001);
            let t = ((preview_y - a.preview_y) / span).clamp(0.0, 1.0);
            let delta = b.source_line.saturating_sub(a.source_line) as f32 * t;
            return a.source_line.saturating_add(delta.round() as u64);
        }
    }
    anchors.last().map_or(1, |a| a.source_line)
}

/// Toggles a GFM task-list checkbox (`[ ]` <-> `[x]`) on the given 1-based source line while
/// preserving existing LF or CRLF line endings.
#[must_use]
pub fn toggle_task_checkbox_line(source: &str, source_line: u64) -> Option<String> {
    if source_line == 0 {
        return None;
    }
    let target = usize::try_from(source_line - 1).ok()?;
    let mut line_start = 0_usize;
    for (current, chunk) in source.split_inclusive('\n').enumerate() {
        if current == target {
            let rel = chunk
                .find("[ ]")
                .or_else(|| chunk.find("[x]"))
                .or_else(|| chunk.find("[X]"))?;
            let replacement = if &chunk[rel..rel + 3] == "[ ]" {
                "[x]"
            } else {
                "[ ]"
            };
            let mut updated = String::with_capacity(source.len());
            updated.push_str(&source[..line_start + rel]);
            updated.push_str(replacement);
            updated.push_str(&source[line_start + rel + 3..]);
            return Some(updated);
        }
        line_start += chunk.len();
    }
    None
}
