// @author kongweiguang
#![deny(unsafe_code)]

//! List, table, heading, and UTF-8 chunk helpers backing [`super::rich`].

use super::MarkdownBlock;
use super::inline::{
    RichInline, TableColumnAlign, heading_slug, parse_inline, parse_table_alignment,
    slice_rich_inline,
};
use super::rich::{RichMarkdownBlock, TocItem};

/// Maximum UTF-8 bytes per emitted Markdown text block so prefixes stay `<= 512 B`.
pub(super) const MAX_RICH_TEXT_CHUNK_BYTES: usize = 480;

/// Emits heading blocks (`H1..H6`) and records `H1..H3` entries into the TOC rail.
pub(super) fn push_heading(
    block: &MarkdownBlock,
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
    let stripped = raw.trim_start_matches('#').trim();
    let inline = parse_inline(stripped);
    let text = inline.text.clone();
    let slug = heading_slug(&text);
    let lvl = level.clamp(1, 6);
    if lvl <= 3 {
        toc.push(TocItem {
            level: lvl,
            title: text.clone(),
            slug: slug.clone(),
            source_line: start_line,
            preview_y: y,
        });
    }
    let h = match lvl {
        1 => 44.0,
        2 => 38.0,
        3 => 32.0,
        4 => 28.0,
        5 => 26.0,
        _ => 24.0,
    };
    blocks.push(RichMarkdownBlock::Heading {
        level: lvl,
        text,
        inline,
        slug,
        source_line: start_line,
        y,
    });
    y + h
}

/// Emits ordered/bullet/task list items retaining explicit start numbers and nesting depth.
pub(super) fn push_list(
    block: &MarkdownBlock,
    block_ordered: bool,
    mut y: f32,
    blocks: &mut Vec<RichMarkdownBlock>,
) -> f32 {
    let mut fallback_counter = 1_u64;
    for line in block.lines() {
        let raw = line.text();
        let (depth, ordered, parsed_num, stripped) = parse_list_line(raw, block_ordered);
        let order_index = if ordered {
            let n = parsed_num.unwrap_or(fallback_counter);
            fallback_counter = n.saturating_add(1);
            n
        } else {
            0
        };
        let is_task = line.task_state().is_some();
        let content_raw = if is_task {
            strip_task_prefix(stripped)
        } else {
            stripped
        };
        let full_inline = parse_inline(content_raw);
        if full_inline.text.is_empty() && !is_task {
            continue;
        }
        let mut cursor = 0_usize;
        for (chunk_idx, chunk) in
            split_utf8_chunks(&full_inline.text, MAX_RICH_TEXT_CHUNK_BYTES)
                .into_iter()
                .enumerate()
        {
            let start = full_inline.text[cursor..]
                .find(chunk)
                .map_or(cursor, |rel| cursor + rel);
            let end = start + chunk.len();
            cursor = end;
            let inline = slice_rich_inline(&full_inline, start, end);
            if chunk_idx == 0 {
                blocks.push(RichMarkdownBlock::ListItem {
                    ordered,
                    order_index,
                    depth,
                    text: raw.to_owned(),
                    inline,
                    task: line.task_state(),
                    source_line: line.source_line(),
                    y,
                });
            } else {
                // Keep long wrapped list items visually continuous without repeating `1.` / `•`.
                blocks.push(RichMarkdownBlock::Paragraph {
                    text: chunk.to_owned(),
                    inline,
                    source_line: line.source_line(),
                    y,
                });
            }
            y += 24.0;
        }
    }
    y + 6.0
}

/// Emits a GFM pipe table preserving per-column alignment and inline-formatted cell spans.
pub(super) fn push_table(
    block: &MarkdownBlock,
    start_line: u64,
    y: f32,
    blocks: &mut Vec<RichMarkdownBlock>,
) -> f32 {
    let mut rows_iter = block.lines().iter().map(|l| split_table_row(l.text()));
    let headers_raw = rows_iter.next().unwrap_or_default();
    let mut alignments = vec![TableColumnAlign::Left; headers_raw.len()];
    let mut rows_raw = Vec::new();
    for row in rows_iter {
        if is_table_separator_row(&row) {
            alignments = row.iter().map(|cell| parse_table_alignment(cell)).collect();
            continue;
        }
        rows_raw.push(row);
    }
    let header_inlines: Vec<RichInline> = headers_raw.iter().map(|c| parse_inline(c)).collect();
    let headers: Vec<String> = header_inlines.iter().map(|i| i.text.clone()).collect();
    let row_inlines: Vec<Vec<RichInline>> = rows_raw
        .iter()
        .map(|row| row.iter().map(|c| parse_inline(c)).collect())
        .collect();
    let rows: Vec<Vec<String>> = row_inlines
        .iter()
        .map(|row| row.iter().map(|i| i.text.clone()).collect())
        .collect();
    let row_count = rows.len() as f32;
    blocks.push(RichMarkdownBlock::Table {
        headers,
        rows,
        alignments,
        header_inlines,
        row_inlines,
        source_line: start_line,
        y,
    });
    y + 36.0 + row_count * 28.0
}

pub(super) fn strip_blockquote_prefix(line: &str) -> &str {
    let mut rest = line.trim_start();
    while let Some(after) = rest.strip_prefix('>') {
        rest = after.strip_prefix(' ').unwrap_or(after).trim_start();
    }
    rest
}

pub(super) fn parse_inline_image(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    let rest = trimmed.strip_prefix("![")?;
    let (alt, after_alt) = rest.split_once("](")?;
    let src = after_alt.strip_suffix(')')?;
    Some((alt.to_owned(), src.to_owned()))
}

/// Splits UTF-8 text into bounded chunks preferring newline, punctuation, or word boundaries.
pub(super) fn split_utf8_chunks(text: &str, max_bytes: usize) -> Vec<&str> {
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

fn parse_list_line(raw: &str, default_ordered: bool) -> (u8, bool, Option<u64>, &str) {
    let leading_cols: usize = raw
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .map(|b| if b == b'\t' { 2 } else { 1 })
        .sum();
    let depth = (leading_cols / 2).min(6) as u8;
    let trimmed = raw.trim_start();
    if let Some(rest) = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))
    {
        return (depth, false, None, rest);
    }
    if matches!(trimmed, "-" | "*" | "+") {
        return (depth, false, None, "");
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0
        && matches!(trimmed.as_bytes().get(digits), Some(b'.' | b')'))
        && let Ok(num) = trimmed[..digits].parse::<u64>()
        && let Some(rest) = trimmed.get(digits + 1..)
    {
        return (depth, true, Some(num), rest.trim_start());
    }
    (depth, default_ordered, None, trimmed)
}

fn strip_task_prefix(raw: &str) -> &str {
    let trimmed = raw.trim_start();
    trimmed
        .strip_prefix("[x]")
        .or_else(|| trimmed.strip_prefix("[X]"))
        .or_else(|| trimmed.strip_prefix("[ ]"))
        .map_or(trimmed, str::trim_start)
}

fn split_table_row(raw: &str) -> Vec<String> {
    raw.trim()
        .trim_matches('|')
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect()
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
