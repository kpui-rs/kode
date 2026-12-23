// @author kongweiguang

//! Streaming Markdown blocks with virtual rows and source-line navigation.

use core::ops::Range;

use kpui::layout::{RowSource, VirtualIndex, VirtualIndexError};
use kpui::types::{DocPx, Revision, RowKey};

mod parse;
mod tokenizer;

use parse::{
    BlockBuilder, FenceState, could_be_table_header, heading_level, is_fence_close,
    is_table_separator, list_item, parse_fence, task_item,
};

#[cfg(test)]
mod tests;

pub use tokenizer::{CodeSpan, CodeSpanKind, PreviewCodeTokenizer, SimpleCodeTokenizer};

/// One logical Markdown block category in the preview stream.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MarkdownBlockKind {
    /// ATX heading with a level from one through six.
    Heading { level: u8 },
    /// Consecutive prose lines.
    Paragraph,
    /// Consecutive bullet or ordered list items.
    List { ordered: bool },
    /// Consecutive quoted source lines.
    Blockquote,
    /// Pipe-delimited table lines, including the separator row.
    Table,
    /// Fenced source lines and the language hint from the opening fence.
    FencedCode { language: String },
}

/// One source line retained inside a virtual Markdown block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkdownLine {
    source_line: u64,
    text: String,
    task: Option<bool>,
}

impl MarkdownLine {
    /// Returns the one-based physical source line number.
    #[must_use]
    pub const fn source_line(&self) -> u64 {
        self.source_line
    }

    /// Returns the block-local display text for the source line.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns task completion state for a task-list item, when present.
    #[must_use]
    pub const fn task_state(&self) -> Option<bool> {
        self.task
    }
}

/// One flattened preview block covering an exclusive source-line range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkdownBlock {
    kind: MarkdownBlockKind,
    source_lines: Range<u64>,
    lines: Vec<MarkdownLine>,
}

impl MarkdownBlock {
    /// Returns the semantic block category.
    #[must_use]
    pub const fn kind(&self) -> &MarkdownBlockKind {
        &self.kind
    }

    /// Returns the one-based source-line range, with an exclusive end.
    #[must_use]
    pub fn source_lines(&self) -> Range<u64> {
        self.source_lines.clone()
    }

    /// Returns source text rows retained in this block.
    #[must_use]
    pub fn lines(&self) -> &[MarkdownLine] {
        &self.lines
    }
}

/// Failure while constructing the Markdown virtual block index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkdownError {
    /// KPUI rejected the virtual row count or estimated block height.
    InvalidVirtualIndex,
}

impl core::fmt::Display for MarkdownError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Markdown preview virtual index could not be created")
    }
}

impl core::error::Error for MarkdownError {}

/// Incremental parser retaining only a partial input line and flattened preview blocks.
#[derive(Debug)]
pub struct MarkdownParser {
    pending: String,
    next_line: u64,
    blocks: Vec<MarkdownBlock>,
    active: Option<BlockBuilder>,
    pending_table_header: Option<MarkdownLine>,
    fence: Option<FenceState>,
    estimated_height: DocPx,
}

impl Default for MarkdownParser {
    /// Creates a stream parser using a 24 logical-pixel estimated block height.
    fn default() -> Self {
        Self::new(DocPx(24.0))
    }
}

impl MarkdownParser {
    /// Creates an empty streaming parser with the supplied finite positive row estimate.
    #[must_use]
    pub fn new(estimated_height: DocPx) -> Self {
        Self {
            pending: String::new(),
            next_line: 1,
            blocks: Vec::new(),
            active: None,
            pending_table_header: None,
            fence: None,
            estimated_height,
        }
    }

    /// Appends a UTF-8 chunk and processes every complete physical source line.
    pub fn push_chunk(&mut self, chunk: &str) {
        self.pending.push_str(chunk);
        let mut line_start = 0_usize;
        while let Some(relative_end) = self
            .pending
            .as_bytes()
            .get(line_start..)
            .and_then(|tail| tail.iter().position(|byte| *byte == b'\n'))
        {
            let line_end = line_start.saturating_add(relative_end);
            let line = self
                .pending
                .get(line_start..line_end)
                .unwrap_or_default()
                .trim_end_matches('\r')
                .to_owned();
            self.process_text_line(&line);
            line_start = line_end.saturating_add(1);
        }
        if line_start > 0 {
            self.pending.drain(..line_start);
        }
    }

    /// Finishes the stream and creates the virtual preview row index.
    pub fn finish(mut self) -> Result<MarkdownPreview, MarkdownError> {
        if !self.pending.is_empty() {
            let trailing = core::mem::take(&mut self.pending);
            self.process_text_line(trailing.trim_end_matches('\r'));
        }
        if let Some(header) = self.pending_table_header.take() {
            self.process_normal_line(header);
        }
        if let Some(active) = self.active.as_mut() {
            self.fence = None;
            active.end_line = self.next_line.saturating_sub(1).max(active.end_line);
        }
        self.flush_active();
        MarkdownPreview::new(
            self.blocks,
            self.estimated_height,
            self.next_line.saturating_sub(1),
        )
    }

    /// Processes one complete source line and advances the physical line counter.
    fn process_text_line(&mut self, text: &str) {
        let source_line = self.next_line;
        self.next_line = self.next_line.saturating_add(1);
        let line = MarkdownLine {
            source_line,
            text: text.to_owned(),
            task: None,
        };
        if let Some(fence) = self.fence.clone() {
            if is_fence_close(text, fence.marker, fence.length) {
                if let Some(active) = self.active.as_mut() {
                    active.end_line = source_line;
                }
                self.fence = None;
                self.flush_active();
            } else if let Some(active) = self.active.as_mut() {
                active.append(line);
            }
            return;
        }
        if let Some(header) = self.pending_table_header.take() {
            if is_table_separator(text) {
                self.flush_active();
                let mut table = BlockBuilder::new(MarkdownBlockKind::Table, header.source_line);
                table.append(header);
                table.append(line);
                self.active = Some(table);
                return;
            }
            self.process_normal_line(header);
        }
        if could_be_table_header(text) {
            self.pending_table_header = Some(line);
        } else {
            self.process_normal_line(line);
        }
    }

    /// Opens, extends, or flushes an ordinary non-fenced Markdown block.
    fn process_normal_line(&mut self, mut line: MarkdownLine) {
        let trimmed = line.text.trim();
        if trimmed.is_empty() {
            self.flush_active();
            return;
        }
        if let Some((marker, length, language)) = parse_fence(trimmed) {
            self.flush_active();
            self.fence = Some(FenceState { marker, length });
            self.active = Some(BlockBuilder::new(
                MarkdownBlockKind::FencedCode { language },
                line.source_line,
            ));
            return;
        }
        if let Some(level) = heading_level(trimmed) {
            self.flush_active();
            line.text = trimmed.to_owned();
            let mut block =
                BlockBuilder::new(MarkdownBlockKind::Heading { level }, line.source_line);
            block.append(line);
            self.blocks.push(block.finish());
            return;
        }
        if let Some(content) = trimmed.strip_prefix('>') {
            let content = content.strip_prefix(' ').unwrap_or(content);
            line.text = content.to_owned();
            self.extend_block(MarkdownBlockKind::Blockquote, line);
            return;
        }
        if let Some((ordered, content)) = list_item(trimmed) {
            let (content, task) = task_item(content);
            line.text = content.to_owned();
            line.task = task;
            self.extend_block(MarkdownBlockKind::List { ordered }, line);
            return;
        }
        if matches!(
            self.active.as_ref().map(|block| &block.kind),
            Some(MarkdownBlockKind::Table)
        ) && trimmed.contains('|')
        {
            self.append_active(line);
            return;
        }
        self.extend_block(MarkdownBlockKind::Paragraph, line);
    }

    /// Extends a block of the same kind or closes it before opening the requested kind.
    fn extend_block(&mut self, kind: MarkdownBlockKind, line: MarkdownLine) {
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.kind == kind)
        {
            self.append_active(line);
        } else {
            self.flush_active();
            self.active = Some(BlockBuilder::new(kind, line.source_line));
            self.append_active(line);
        }
    }

    /// Appends one line to the active block when it exists.
    fn append_active(&mut self, line: MarkdownLine) {
        if let Some(active) = self.active.as_mut() {
            active.append(line);
        }
    }

    /// Publishes the active block into the flat preview stream.
    fn flush_active(&mut self) {
        if let Some(active) = self.active.take() {
            self.blocks.push(active.finish());
        }
    }
}

/// Finished virtual block stream with bidirectional line mapping and optional code tokenization.
#[derive(Debug)]
pub struct MarkdownPreview {
    blocks: Vec<MarkdownBlock>,
    index: VirtualIndex,
    estimated_height: DocPx,
    source_line_count: u64,
}

impl MarkdownPreview {
    /// Creates a preview and one shared virtual index for all rendered blocks.
    fn new(
        blocks: Vec<MarkdownBlock>,
        estimated_height: DocPx,
        source_line_count: u64,
    ) -> Result<Self, MarkdownError> {
        let index =
            VirtualIndex::with_revision(blocks.len() as u64, estimated_height, Revision::ZERO)
                .map_err(|_error: VirtualIndexError| MarkdownError::InvalidVirtualIndex)?;
        Ok(Self {
            blocks,
            index,
            estimated_height,
            source_line_count,
        })
    }

    /// Returns the flattened virtual block list.
    #[must_use]
    pub fn blocks(&self) -> &[MarkdownBlock] {
        &self.blocks
    }

    /// Returns the virtual index shared by Markdown preview rendering.
    #[must_use]
    pub const fn virtual_index(&self) -> &VirtualIndex {
        &self.index
    }

    /// Maps a one-based physical source line to its containing preview block.
    #[must_use]
    pub fn block_for_source_line(&self, source_line: u64) -> Option<u64> {
        if source_line == 0 || source_line > self.source_line_count || self.blocks.is_empty() {
            return None;
        }
        let index = self
            .blocks
            .partition_point(|block| block.source_lines.end <= source_line);
        if self
            .blocks
            .get(index)
            .is_some_and(|block| block.source_lines.contains(&source_line))
        {
            return Some(index as u64);
        }
        if index == 0 {
            return Some(0);
        }
        if index >= self.blocks.len() {
            return Some(self.blocks.len().saturating_sub(1) as u64);
        }
        let previous = self.blocks.get(index - 1)?;
        let next = self.blocks.get(index)?;
        let previous_line = previous.source_lines.end.saturating_sub(1);
        let previous_distance = source_line.saturating_sub(previous_line);
        let next_distance = next.source_lines.start.saturating_sub(source_line);
        Some(if previous_distance <= next_distance {
            (index - 1) as u64
        } else {
            index as u64
        })
    }

    /// Maps a preview block index to its first physical source line.
    #[must_use]
    pub fn source_line_for_block(&self, block_index: u64) -> Option<u64> {
        usize::try_from(block_index)
            .ok()
            .and_then(|index| self.blocks.get(index))
            .map(|block| block.source_lines.start)
    }

    /// Tokenizes one line in a fenced-code block through a supplied built-in or custom hook.
    #[must_use]
    pub fn tokenize_code_line(
        &self,
        block_index: u64,
        line_index: usize,
        tokenizer: &dyn PreviewCodeTokenizer,
    ) -> Option<Vec<CodeSpan>> {
        let block = self.blocks.get(usize::try_from(block_index).ok()?)?;
        let MarkdownBlockKind::FencedCode { language } = &block.kind else {
            return None;
        };
        let line = block.lines.get(line_index)?;
        Some(tokenizer.tokenize_line(language, &line.text))
    }
}

impl RowSource for MarkdownPreview {
    /// Returns the fixed revision for an immutable parsed preview.
    fn revision(&self) -> Revision {
        Revision::ZERO
    }

    /// Returns the flattened preview block count.
    fn row_count(&self) -> u64 {
        self.blocks.len() as u64
    }

    /// Returns a stable one-based key for a preview block.
    fn key_at(&self, index: u64) -> Option<RowKey> {
        (index < self.row_count())
            .then(|| RowKey::new(index.saturating_add(1)))
            .flatten()
    }

    /// Resolves a preview block key to its current index.
    fn index_of(&self, key: RowKey) -> Option<u64> {
        let index = key.value().checked_sub(1)?;
        (index < self.row_count()).then_some(index)
    }

    /// Returns the configured block-height estimate.
    fn estimated_height(&self) -> DocPx {
        self.estimated_height
    }
}

/// Parses a complete Markdown string using the streaming parser.
pub fn parse_markdown(source: &str) -> Result<MarkdownPreview, MarkdownError> {
    let mut parser = MarkdownParser::default();
    parser.push_chunk(source);
    parser.finish()
}
