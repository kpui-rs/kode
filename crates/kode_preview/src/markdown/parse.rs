// @author kongweiguang

//! Offset-aware `CommonMark` block extraction for preview navigation.

use core::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use super::{MarkdownBlock, MarkdownBlockKind, MarkdownLine};

/// Collects top-level `CommonMark` block ranges from pulldown-cmark's source offsets.
pub(super) fn parse_blocks(source: &str) -> Vec<MarkdownBlock> {
    let line_starts = line_starts(source);
    let parser = Parser::new_ext(source, markdown_options()).into_offset_iter();
    let mut blocks = Vec::new();
    let mut active: Option<BlockBuilder> = None;

    for (event, range) in parser {
        if matches!(event, Event::Rule) && active.is_none() {
            let builder = BlockBuilder::new(
                MarkdownBlockKind::HorizontalRule,
                TagEnd::Paragraph,
                range,
            );
            blocks.push(builder.finish(source, &line_starts));
            continue;
        }
        if let Event::Start(tag) = &event
            && active.is_none()
            && let Some((kind, expected_end)) = block_kind(tag)
        {
            active = Some(BlockBuilder::new(kind, expected_end, range.clone()));
        }
        if let Some(block) = active.as_mut() {
            block.extend_range(&range);
            if let Event::Text(text) = &event
                && matches!(block.kind, MarkdownBlockKind::FencedCode { .. })
            {
                if block.code_start.is_none() {
                    block.code_start = Some(range.start);
                }
                block.code_text.push_str(text);
            }
            if let Event::TaskListMarker(checked) = &event {
                block.task_markers.push(*checked);
            }
            if let Event::End(end) = &event
                && block.expected_end == *end
            {
                let completed = active.take();
                if let Some(builder) = completed {
                    blocks.push(builder.finish(source, &line_starts));
                }
            }
        }
    }
    if let Some(block) = active {
        blocks.push(block.finish(source, &line_starts));
    }
    blocks
}

/// Enables structural features required by the preview surface.
fn markdown_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
}

/// Converts supported top-level tags into preview block kinds and their closing tag.
fn block_kind(tag: &Tag<'_>) -> Option<(MarkdownBlockKind, TagEnd)> {
    let result = match tag {
        Tag::Heading { level, .. } => (
            MarkdownBlockKind::Heading {
                level: heading_level(*level),
            },
            tag.to_end(),
        ),
        Tag::Paragraph => (MarkdownBlockKind::Paragraph, TagEnd::Paragraph),
        Tag::List(start) => (
            MarkdownBlockKind::List {
                ordered: start.is_some(),
            },
            TagEnd::List(start.is_some()),
        ),
        Tag::BlockQuote(_) => (MarkdownBlockKind::Blockquote, tag.to_end()),
        Tag::Table(_) => (MarkdownBlockKind::Table, TagEnd::Table),
        Tag::CodeBlock(kind) => {
            let language = match kind {
                CodeBlockKind::Fenced(info) => info
                    .split_ascii_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                CodeBlockKind::Indented => String::new(),
            };
            (
                MarkdownBlockKind::FencedCode { language },
                TagEnd::CodeBlock,
            )
        }
        _ => return None,
    };
    Some(result)
}

/// Converts pulldown-cmark's heading level to a compact one-based integer.
fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// Records source line beginnings once so block and line mapping stays logarithmic.
fn line_starts(source: &str) -> Vec<usize> {
    let mut starts = Vec::new();
    starts.push(0);
    for (offset, byte) in source.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(offset.saturating_add(1));
        }
    }
    starts
}

/// Returns the one-based source line containing an offset.
fn line_for_offset(line_starts: &[usize], offset: usize) -> u64 {
    let count = line_starts.partition_point(|start| *start <= offset);
    u64::try_from(count.max(1)).unwrap_or(u64::MAX)
}

#[derive(Debug)]
struct BlockBuilder {
    kind: MarkdownBlockKind,
    expected_end: TagEnd,
    source_range: Range<usize>,
    code_start: Option<usize>,
    code_text: String,
    task_markers: Vec<bool>,
}

impl BlockBuilder {
    /// Starts a block using the exact event offset supplied by pulldown-cmark.
    fn new(kind: MarkdownBlockKind, expected_end: TagEnd, source_range: Range<usize>) -> Self {
        Self {
            kind,
            expected_end,
            source_range,
            code_start: None,
            code_text: String::new(),
            task_markers: Vec::new(),
        }
    }

    /// Widens the block range as nested parser events advance through its source.
    fn extend_range(&mut self, range: &Range<usize>) {
        self.source_range.start = self.source_range.start.min(range.start);
        self.source_range.end = self.source_range.end.max(range.end);
    }

    /// Builds display lines while retaining exact block and line source coordinates.
    fn finish(self, source: &str, starts: &[usize]) -> MarkdownBlock {
        let first_line = line_for_offset(starts, self.source_range.start);
        let last_offset = self.source_range.end.saturating_sub(1);
        let last_line = if self.source_range.end > self.source_range.start {
            line_for_offset(starts, last_offset)
        } else {
            first_line
        };
        let source_lines = first_line..last_line.saturating_add(1);
        let lines = if matches!(self.kind, MarkdownBlockKind::FencedCode { .. }) {
            code_lines(&self, source, starts)
        } else {
            raw_lines(&self.source_range, source, starts, &self.task_markers)
        };
        MarkdownBlock {
            kind: self.kind,
            source_range: self.source_range,
            source_lines,
            lines,
        }
    }
}

/// Creates display rows for code text while mapping them back to physical source lines.
fn code_lines(builder: &BlockBuilder, source: &str, starts: &[usize]) -> Vec<MarkdownLine> {
    let Some(code_start) = builder.code_start else {
        return Vec::new();
    };
    let base_line = line_for_offset(starts, code_start);
    let code_lines: Vec<&str> = builder.code_text.split_terminator('\n').collect();
    let mut lines = Vec::new();
    for (index, code_line) in code_lines.iter().enumerate() {
        let Ok(line_offset) = usize::try_from(base_line.saturating_sub(1)) else {
            continue;
        };
        let source_line_index = line_offset.saturating_add(index);
        let Some(source_start) = starts.get(source_line_index).copied() else {
            continue;
        };
        let source_end = starts
            .get(source_line_index.saturating_add(1))
            .copied()
            .unwrap_or(source.len())
            .min(builder.source_range.end);
        let text = code_line.trim_end_matches('\r').to_owned();
        lines.push(MarkdownLine {
            source_line: base_line.saturating_add(index as u64),
            source_range: source_start.min(builder.source_range.end)..source_end.max(source_start),
            text,
            task: builder.task_markers.get(index).copied(),
        });
    }
    lines
}

/// Creates source rows for ordinary Markdown blocks and extracts task-list markers.
fn raw_lines(
    range: &Range<usize>,
    source: &str,
    starts: &[usize],
    task_markers: &[bool],
) -> Vec<MarkdownLine> {
    let Some(text) = source.get(range.clone()) else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    let mut offset = range.start;
    for (index, raw_line) in text.split_inclusive('\n').enumerate() {
        let line_end = offset.saturating_add(raw_line.len());
        let content = raw_line
            .strip_suffix('\n')
            .unwrap_or(raw_line)
            .strip_suffix('\r')
            .unwrap_or(raw_line.strip_suffix('\n').unwrap_or(raw_line));
        lines.push(MarkdownLine {
            source_line: line_for_offset(starts, offset),
            source_range: offset..line_end,
            text: content.to_owned(),
            task: task_markers
                .get(index)
                .copied()
                .or_else(|| task_state(content)),
        });
        offset = line_end;
    }
    lines
}

/// Extracts a task marker after a bullet or ordered-list prefix.
fn task_state(line: &str) -> Option<bool> {
    let trimmed = line.trim_start();
    let content = if let Some(rest) = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))
    {
        rest
    } else {
        let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
        let marker = trimmed.as_bytes().get(digits).copied()?;
        if digits == 0 || !matches!(marker, b'.' | b')') {
            return None;
        }
        trimmed.get(digits.saturating_add(2)..)?
    };
    if content.starts_with("[ ] ") {
        Some(false)
    } else if content.starts_with("[x] ") || content.starts_with("[X] ") {
        Some(true)
    } else {
        None
    }
}
