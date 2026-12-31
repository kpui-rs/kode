// @author kongweiguang

//! `CommonMark` preview blocks with virtual rows and bidirectional source navigation.

use core::ops::Range;

use kpui::layout::{RowSource, VirtualIndex, VirtualIndexError};
use kpui::types::{DocPx, Revision, RowKey};

pub mod inline;
pub mod mermaid;
mod parse;
mod render;
mod rich;
mod rich_blocks;
pub mod sync;
mod tokenizer;

#[cfg(test)]
mod tests_rich;
#[cfg(test)]
mod tests;

pub use inline::{
    INLINE_BOLD, INLINE_CODE, INLINE_IMAGE, INLINE_ITALIC, INLINE_LINK, INLINE_STRIKE,
    InlineImageRef, InlineLink, InlineSpan, LinkKind, RichInline, TableColumnAlign, heading_slug,
    parse_inline, parse_table_alignment, slice_rich_inline,
};
pub use mermaid::{
    MAX_MERMAID_EDGES, MAX_MERMAID_NODES, MermaidDiagram, MermaidEdge, MermaidKind, MermaidNode,
    parse_mermaid,
};
use parse::parse_blocks;
pub use render::render_markdown_html;
pub use rich::{
    PreviewSyncAnchor, RichMarkdownBlock, RichMarkdownDoc, TocItem, active_toc_index,
    build_rich_markdown, interpolate_preview_y, interpolate_source_line, toggle_task_checkbox_line,
};
pub use sync::{
    AdaptiveParseBudget, COALESCE_DEBOUNCE_MS, INLINE_PARSE_BUDGET_MS, SplitScroll, SyncLatch,
};
pub use tokenizer::{
    CodeSpan, CodeSpanKind, PlainSyntaxProvider, PreviewCodeTokenizer, PreviewSyntaxProvider,
    SimpleCodeTokenizer,
};

/// One logical Markdown block category in the preview stream.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkdownBlockKind {
    /// ATX or setext heading with a level from one through six.
    Heading { level: u8 },
    /// A `CommonMark` paragraph.
    Paragraph,
    /// A bullet or ordered list and all of its items.
    List { ordered: bool },
    /// A block quote and all nested blocks.
    Blockquote,
    /// A pipe-delimited table, including its header and body rows.
    Table,
    /// A fenced or indented code block and its language hint.
    FencedCode { language: String },
    /// A thematic break (`---`, `***`, or `___`).
    HorizontalRule,
}

/// One display line retained inside a virtual Markdown block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkdownLine {
    source_line: u64,
    source_range: Range<usize>,
    text: String,
    task: Option<bool>,
}

impl MarkdownLine {
    /// Returns the one-based physical source line number.
    #[must_use]
    pub const fn source_line(&self) -> u64 {
        self.source_line
    }

    /// Returns the source byte range associated with this display line.
    #[must_use]
    pub fn source_range(&self) -> Range<usize> {
        self.source_range.clone()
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
    source_range: Range<usize>,
    source_lines: Range<u64>,
    lines: Vec<MarkdownLine>,
}

impl MarkdownBlock {
    /// Returns the semantic block category.
    #[must_use]
    pub const fn kind(&self) -> &MarkdownBlockKind {
        &self.kind
    }

    /// Returns the exact half-open source byte range from the pulldown-cmark offset stream.
    #[must_use]
    pub fn source_range(&self) -> Range<usize> {
        self.source_range.clone()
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
#[non_exhaustive]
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

/// Chunk-accepting parser that delegates all Markdown structure to pulldown-cmark.
#[derive(Debug)]
pub struct MarkdownParser {
    source: String,
    estimated_height: DocPx,
}

impl Default for MarkdownParser {
    /// Creates a stream parser using a 24 logical-pixel estimated block height.
    fn default() -> Self {
        Self::new(DocPx(24.0))
    }
}

impl MarkdownParser {
    /// Creates an empty parser with the supplied finite positive row estimate.
    #[must_use]
    pub fn new(estimated_height: DocPx) -> Self {
        Self {
            source: String::new(),
            estimated_height,
        }
    }

    /// Appends one UTF-8 source chunk for parsing at finish time.
    pub fn push_chunk(&mut self, chunk: &str) {
        self.source.push_str(chunk);
    }

    /// Parses the accumulated `CommonMark` source and creates its virtual block index.
    pub fn finish(self) -> Result<MarkdownPreview, MarkdownError> {
        let blocks = parse_blocks(&self.source);
        MarkdownPreview::new(self.source, blocks, self.estimated_height)
    }
}

/// Finished Markdown block stream with byte/line navigation and injected code syntax.
#[derive(Debug)]
pub struct MarkdownPreview {
    source: String,
    blocks: Vec<MarkdownBlock>,
    index: VirtualIndex,
    estimated_height: DocPx,
}

impl MarkdownPreview {
    /// Creates one immutable preview and a shared virtual index for its blocks.
    fn new(
        source: String,
        blocks: Vec<MarkdownBlock>,
        estimated_height: DocPx,
    ) -> Result<Self, MarkdownError> {
        let index = VirtualIndex::with_revision(
            u64::try_from(blocks.len()).map_err(|_| MarkdownError::InvalidVirtualIndex)?,
            estimated_height,
            Revision::ZERO,
        )
        .map_err(|_error: VirtualIndexError| MarkdownError::InvalidVirtualIndex)?;
        Ok(Self {
            source,
            blocks,
            index,
            estimated_height,
        })
    }

    /// Returns the original Markdown source.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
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

    /// Maps a one-based physical source line to its containing or nearest preview block.
    #[must_use]
    pub fn block_for_source_line(&self, source_line: u64) -> Option<u64> {
        let offset = self.offset_for_source_line(source_line)?;
        self.block_for_source_offset(offset)
    }

    /// Maps a source byte offset to its containing or nearest preview block.
    #[must_use]
    pub fn block_for_source_offset(&self, source_offset: usize) -> Option<u64> {
        if source_offset > self.source.len() || self.blocks.is_empty() {
            return None;
        }
        let index = self
            .blocks
            .partition_point(|block| block.source_range.end <= source_offset);
        if self
            .blocks
            .get(index)
            .is_some_and(|block| block.source_range.contains(&source_offset))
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
        let previous_distance = source_offset.saturating_sub(previous.source_range.end);
        let next_distance = next.source_range.start.saturating_sub(source_offset);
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

    /// Maps a preview block index to its first source byte offset.
    #[must_use]
    pub fn source_offset_for_block(&self, block_index: u64) -> Option<usize> {
        usize::try_from(block_index)
            .ok()
            .and_then(|index| self.blocks.get(index))
            .map(|block| block.source_range.start)
    }

    /// Renders `CommonMark` HTML and delegates fenced-code spans to an injected provider.
    #[must_use]
    pub fn render_html(&self, provider: &dyn PreviewSyntaxProvider) -> String {
        render_markdown_html(&self.source, provider)
    }

    /// Tokenizes one code line through an injected provider for custom preview rows.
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

    /// Finds the source byte offset at the start of a one-based physical line.
    fn offset_for_source_line(&self, source_line: u64) -> Option<usize> {
        if source_line == 0 {
            return None;
        }
        if source_line == 1 {
            return Some(0);
        }
        let target = usize::try_from(source_line.saturating_sub(1)).ok()?;
        self.source
            .match_indices('\n')
            .nth(target.saturating_sub(1))
            .map(|(offset, _)| offset.saturating_add(1))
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

/// Parses a complete Markdown string using pulldown-cmark's offset-aware parser.
pub fn parse_markdown(source: &str) -> Result<MarkdownPreview, MarkdownError> {
    let blocks = parse_blocks(source);
    MarkdownPreview::new(source.to_owned(), blocks, DocPx(24.0))
}
