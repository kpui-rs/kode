// @author kongweiguang
#![deny(unsafe_code)]

//! Rich structured Markdown projection with `H1..H3` TOC, sync anchors, and task toggles.

use super::{MarkdownBlockKind, MarkdownPreview};

/// Piecewise-linear scroll sync anchor pairing a 1-based source line with preview Y pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewSyncAnchor {
    /// One-based physical line in the Markdown source buffer.
    pub source_line: u64,
    /// Cumulative logical Y offset in the rendered Markdown preview column.
    pub preview_y: f32,
}

/// One outline entry in the `220px` Markdown Table of Contents rail (`H1..H3`).
#[derive(Clone, Debug, PartialEq)]
pub struct TocItem {
    /// Heading level (`1..=3`).
    pub level: u8,
    /// Plain heading label text.
    pub title: String,
    /// One-based source line for click-to-scroll and sync highlighting.
    pub source_line: u64,
    /// Logical Y coordinate inside the rendered preview document.
    pub preview_y: f32,
}

/// One structured GFM block ready for native rich rendering (no discarded HTML string).
#[derive(Clone, Debug, PartialEq)]
pub enum RichMarkdownBlock {
    /// ATX/Setext heading with exact level (`1..=6`).
    Heading {
        level: u8,
        text: String,
        source_line: u64,
        y: f32,
    },
    /// Plain or inline-formatted paragraph.
    Paragraph {
        text: String,
        source_line: u64,
        y: f32,
    },
    /// Ordered, bullet, or interactive GFM task-list item.
    ListItem {
        ordered: bool,
        text: String,
        task: Option<bool>,
        source_line: u64,
        y: f32,
    },
    /// Blockquote with left accent bar styling.
    Blockquote {
        text: String,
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
    /// GFM table with separated headers and body rows.
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
        source_line: u64,
        y: f32,
    },
    /// Inline image reference (`![alt](src)`).
    Image {
        alt: String,
        src: String,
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

/// Maximum UTF-8 bytes per emitted Markdown text block so prefixes (`"│ "`, `"• "`) stay `<= 512 B`.
const MAX_RICH_TEXT_CHUNK_BYTES: usize = 480;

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

fn push_rich_block(
    block: &super::MarkdownBlock,
    mut y: f32,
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
        MarkdownBlockKind::List { ordered } => {
            for line in block.lines() {
                for chunk in split_utf8_chunks(line.text(), MAX_RICH_TEXT_CHUNK_BYTES) {
                    blocks.push(RichMarkdownBlock::ListItem {
                        ordered: *ordered,
                        text: chunk.to_owned(),
                        task: line.task_state(),
                        source_line: line.source_line(),
                        y,
                    });
                    y += 24.0;
                }
            }
            y + 6.0
        }
        MarkdownBlockKind::Blockquote => {
            let text = block
                .lines()
                .iter()
                .map(|l| l.text())
                .collect::<Vec<_>>()
                .join("\n");
            let chunks = split_utf8_chunks(&text, MAX_RICH_TEXT_CHUNK_BYTES);
            let chunk_count = chunks.len().max(1) as f32;
            for (idx, chunk) in chunks.into_iter().enumerate() {
                blocks.push(RichMarkdownBlock::Blockquote {
                    text: chunk.to_owned(),
                    source_line: start_line,
                    y: y + idx as f32 * 22.0,
                });
            }
            y + 12.0 + chunk_count * 22.0
        }
        MarkdownBlockKind::Paragraph => {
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
                    for chunk in split_utf8_chunks(line.text(), MAX_RICH_TEXT_CHUNK_BYTES) {
                        blocks.push(RichMarkdownBlock::Paragraph {
                            text: chunk.to_owned(),
                            source_line: line.source_line(),
                            y,
                        });
                        y += 24.0;
                    }
                }
            }
            y + 8.0
        }
    }
}

fn push_heading(
    block: &super::MarkdownBlock,
    level: u8,
    start_line: u64,
    y: f32,
    blocks: &mut Vec<RichMarkdownBlock>,
    toc: &mut Vec<TocItem>,
) -> f32 {
    let raw = block
        .lines()
        .iter()
        .map(|l| l.text())
        .collect::<Vec<_>>()
        .join(" ");
    let text = raw.trim_start_matches('#').trim().to_owned();
    let lvl = level.clamp(1, 6);
    if lvl <= 3 {
        toc.push(TocItem {
            level: lvl,
            title: text.clone(),
            source_line: start_line,
            preview_y: y,
        });
    }
    let h = match lvl {
        1 => 42.0,
        2 => 36.0,
        3 => 30.0,
        _ => 26.0,
    };
    blocks.push(RichMarkdownBlock::Heading {
        level: lvl,
        text,
        source_line: start_line,
        y,
    });
    y + h
}

fn push_table(
    block: &super::MarkdownBlock,
    start_line: u64,
    y: f32,
    blocks: &mut Vec<RichMarkdownBlock>,
) -> f32 {
    let mut rows_iter = block.lines().iter().map(|l| split_table_row(l.text()));
    let headers = rows_iter.next().unwrap_or_default();
    let rows: Vec<Vec<String>> = rows_iter
        .filter(|row| !is_table_separator_row(row))
        .collect();
    let row_count = rows.len() as f32;
    blocks.push(RichMarkdownBlock::Table {
        headers,
        rows,
        source_line: start_line,
        y,
    });
    y + 32.0 + row_count * 26.0
}

fn is_table_separator_row(cells: &[String]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let trimmed = cell.trim();
            !trimmed.is_empty()
                && trimmed.bytes().any(|b| b == b'-')
                && trimmed.bytes().all(|b| matches!(b, b'-' | b':' | b' '))
        })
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

/// Toggles a GFM task-list checkbox (`- [ ]` <-> `- [x]`) on the given 1-based source line.
#[must_use]
pub fn toggle_task_checkbox_line(source: &str, source_line: u64) -> Option<String> {
    if source_line == 0 {
        return None;
    }
    let target = usize::try_from(source_line - 1).ok()?;
    let mut lines: Vec<String> = source.split('\n').map(str::to_owned).collect();
    let line = lines.get_mut(target)?;
    if let Some(pos) = line.find("[ ]") {
        line.replace_range(pos..pos + 3, "[x]");
    } else if let Some(pos) = line.find("[x]").or_else(|| line.find("[X]")) {
        line.replace_range(pos..pos + 3, "[ ]");
    } else {
        return None;
    }
    Some(lines.join("\n"))
}

fn split_table_row(raw: &str) -> Vec<String> {
    raw.trim()
        .trim_matches('|')
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect()
}

fn parse_inline_image(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    let rest = trimmed.strip_prefix("![")?;
    let (alt, after_alt) = rest.split_once("](")?;
    let src = after_alt.strip_suffix(')')?;
    Some((alt.to_owned(), src.to_owned()))
}

/// Splits UTF-8 text into bounded chunks preferring newline, punctuation, or word boundaries.
fn split_utf8_chunks(text: &str, max_bytes: usize) -> Vec<&str> {
    if text.len() <= max_bytes || max_bytes < 4 {
        return vec![text];
    }
    let mut chunks = Vec::new();
    let mut rest = text;
    while rest.len() > max_bytes {
        let mut limit = max_bytes;
        while limit > 0 && !rest.is_char_boundary(limit) {
            limit -= 1;
        }
        if limit == 0 {
            let step = rest.chars().next().map_or(1, char::len_utf8);
            chunks.push(&rest[..step]);
            rest = &rest[step..];
            continue;
        }
        let window = &rest[..limit];
        let split_at = window
            .rfind('\n')
            .map(|idx| idx + 1)
            .or_else(|| {
                window
                    .char_indices()
                    .rev()
                    .find(|&(_, ch)| {
                        ch.is_whitespace()
                            || matches!(ch, '。' | '；' | '，' | '、' | '：' | ';' | ',')
                    })
                    .map(|(idx, ch)| idx + ch.len_utf8())
            })
            .filter(|&idx| idx > 0)
            .unwrap_or(limit);
        let chunk = rest[..split_at].trim_end_matches('\n');
        if !chunk.is_empty() {
            chunks.push(chunk);
        }
        rest = rest[split_at..].trim_start_matches('\n');
    }
    if !rest.is_empty() {
        chunks.push(rest);
    }
    chunks
}
