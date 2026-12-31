// @author kongweiguang
#![deny(unsafe_code)]

//! Interactive Markdown preview actions: bidirectional `SplitScroll` sync with quantized
//! anti-oscillation latching, TOC toggles, anchor lookup, and code copy.

use kode_preview::{RichMarkdownBlock, SplitScroll, SyncLatch};

use super::types::PreviewContent;
use super::{PreviewRouter, ScrollOrigin};

/// Fallback logical preview height used only before live pane geometry is synced.
pub(super) const DEFAULT_PREVIEW_VIEWPORT_H_PX: f32 = 420.0;

/// Computes the clamped maximum vertical scroll offset for a Markdown document.
pub(super) fn markdown_max_scroll_px(total_height_px: f32, viewport_height_px: f32) -> f32 {
    if !total_height_px.is_finite() {
        return 0.0;
    }
    let view_h = if viewport_height_px.is_finite() && viewport_height_px > 64.0 {
        viewport_height_px
    } else {
        DEFAULT_PREVIEW_VIEWPORT_H_PX
    };
    (total_height_px - view_h).max(0.0)
}

impl PreviewRouter {
    /// Returns `true` when the active preview content is a parsed Markdown document.
    #[must_use]
    pub(crate) fn is_markdown_active(&self) -> bool {
        matches!(self.active.as_ref(), Some(PreviewContent::Markdown { .. }))
    }

    /// Updates live source-pane and preview-viewport extents used by `SplitScroll` math.
    pub(crate) fn set_sync_metrics(
        &mut self,
        doc_id: u64,
        source_max_line: u64,
        source_visible_lines: u64,
        viewport_height_px: f32,
    ) {
        self.handle.source_doc_id = doc_id;
        self.handle.source_max_line = source_max_line.max(1);
        self.handle.source_visible_lines = source_visible_lines.max(1);
        if viewport_height_px.is_finite() && viewport_height_px > 64.0 {
            self.handle.viewport_height_px = viewport_height_px;
        }
    }

    /// Syncs Markdown preview scroll offset from the active source top line (`SplitScroll`).
    ///
    /// Uses a quantized `SyncLatch` so echoing a preview-initiated scroll event never starts
    /// a feedback oscillation loop between Source and Preview.
    pub(crate) fn sync_preview_from_source(&mut self, source_line_1based: u64) -> bool {
        let Some(PreviewContent::Markdown { doc, .. }) = self.active.as_ref() else {
            return false;
        };
        let max_scroll = markdown_max_scroll_px(doc.total_height_px, self.handle.viewport_height_px);
        let max_line = self
            .handle
            .source_max_line
            .max(doc.anchors.last().map_or(1, |a| a.source_line))
            .max(1);
        let screen_lines = self.handle.source_visible_lines.max(1).min(max_line);
        let target_line = source_line_1based.max(1).min(max_line) as f64;
        let latch = SyncLatch::from_state(self.handle.source_doc_id, target_line, max_scroll);
        if self.handle.last_sync_latch == Some(latch) {
            return false;
        }
        let split = SplitScroll::new(&doc.anchors, max_line as f64, screen_lines as f64, max_scroll);
        let next_y = split
            .preview_y_for_source_line(target_line)
            .clamp(0.0, max_scroll);
        let before = self.handle.scroll_y;
        self.handle.scroll_y = next_y;
        self.handle.last_source_line = Some(target_line);
        self.handle.last_sync_latch = Some(latch);
        self.handle.last_sync_origin = Some(ScrollOrigin::Source);
        let changed = (next_y - before).abs() > 0.01;
        if changed {
            self.handle.bump_content_gen();
        }
        changed
    }

    /// Jumps the Markdown preview directly to the anchor Y for `source_line_1based` and stamps
    /// the sync latch so Source and Preview land together without bounce-back.
    pub(crate) fn jump_preview_to_line(&mut self, source_line_1based: u64) -> bool {
        let Some(PreviewContent::Markdown { doc, .. }) = self.active.as_ref() else {
            return false;
        };
        let max_scroll = markdown_max_scroll_px(doc.total_height_px, self.handle.viewport_height_px);
        let max_line = self
            .handle
            .source_max_line
            .max(doc.anchors.last().map_or(1, |a| a.source_line))
            .max(1);
        let target = source_line_1based.max(1);
        let exact_y = doc.blocks.iter().find_map(|block| match block {
            RichMarkdownBlock::Heading {
                source_line, y, ..
            } if *source_line == target => Some((*y - 16.0).max(0.0)),
            _ => None,
        });
        let next_y = exact_y
            .unwrap_or_else(|| {
                let screen = self.handle.source_visible_lines.max(1).min(max_line);
                SplitScroll::new(&doc.anchors, max_line as f64, screen as f64, max_scroll)
                    .preview_y_for_source_line(target as f64)
            })
            .clamp(0.0, max_scroll);
        let before = self.handle.scroll_y;
        self.handle.scroll_y = next_y;
        self.handle.last_source_line = Some(target as f64);
        self.handle.last_sync_latch =
            Some(SyncLatch::from_state(self.handle.source_doc_id, target as f64, max_scroll));
        self.handle.last_sync_origin = Some(ScrollOrigin::Preview);
        let changed = (next_y - before).abs() > 0.01;
        if changed {
            self.handle.bump_content_gen();
        }
        changed
    }

    /// Returns the source top line corresponding to the current Markdown preview scroll offset.
    pub(crate) fn sync_source_from_preview(&mut self) -> Option<u64> {
        let Some(PreviewContent::Markdown { doc, .. }) = self.active.as_ref() else {
            return None;
        };
        // Never echo a Source-initiated sync back into Source, even inside tall code blocks
        // whose sparse anchors would round back to the block start line.
        if self.handle.last_sync_origin == Some(ScrollOrigin::Source) {
            return None;
        }
        let max_scroll = markdown_max_scroll_px(doc.total_height_px, self.handle.viewport_height_px);
        let max_line = self
            .handle
            .source_max_line
            .max(doc.anchors.last().map_or(1, |a| a.source_line))
            .max(1);
        let screen_lines = self.handle.source_visible_lines.max(1).min(max_line);
        let split = SplitScroll::new(&doc.anchors, max_line as f64, screen_lines as f64, max_scroll);
        let line = split
            .source_line_for_preview_y(self.handle.scroll_y)
            .clamp(1.0, max_line as f64);
        let latch = SyncLatch::from_state(self.handle.source_doc_id, line, max_scroll);
        self.handle.last_source_line = Some(line);
        self.handle.last_sync_latch = Some(latch);
        self.handle.last_sync_origin = Some(ScrollOrigin::Preview);
        Some(line.round().max(1.0) as u64)
    }

    /// Resolves a `(block_index, link_index)` pair inside the active Markdown preview document.
    pub(crate) fn link_at(
        &self,
        block_index: usize,
        link_index: usize,
    ) -> Option<kode_preview::InlineLink> {
        let Some(PreviewContent::Markdown { doc, .. }) = self.active.as_ref() else {
            return None;
        };
        let block = doc.blocks.get(block_index)?;
        let inline = match block {
            RichMarkdownBlock::Heading { inline, .. }
            | RichMarkdownBlock::Paragraph { inline, .. }
            | RichMarkdownBlock::ListItem { inline, .. }
            | RichMarkdownBlock::Blockquote { inline, .. } => inline,
            _ => return None,
        };
        inline.links.get(link_index).cloned()
    }

    /// Resolves a `#heading-anchor` link against all `H1..H6` headings in the active preview doc.
    pub(crate) fn heading_line_for_anchor(&self, raw_anchor: &str) -> Option<u64> {
        let Some(PreviewContent::Markdown { doc, .. }) = self.active.as_ref() else {
            return None;
        };
        doc.heading_line_for_anchor(raw_anchor)
    }

    /// Toggles the Markdown TOC rail visibility (clearing pin when collapsed).
    pub(crate) fn toggle_toc(&mut self) {
        self.handle.toc_expanded = !self.handle.toc_expanded;
        if !self.handle.toc_expanded {
            self.handle.toc_pinned = false;
        }
        self.handle.bump_content_gen();
    }

    /// Pins or unpins the Markdown TOC rail (expanding automatically when pinned).
    pub(crate) fn toggle_toc_pin(&mut self) {
        self.handle.toc_pinned = !self.handle.toc_pinned;
        if self.handle.toc_pinned {
            self.handle.toc_expanded = true;
        }
        self.handle.bump_content_gen();
    }

    /// Returns the exact raw code text of a fenced code block for clipboard copy.
    pub(crate) fn code_block_text(&self, block_index: usize) -> Option<String> {
        let Some(PreviewContent::Markdown { doc, .. }) = self.active.as_ref() else {
            return None;
        };
        match doc.blocks.get(block_index)? {
            RichMarkdownBlock::CodeBlock { code, .. } => Some(code.clone()),
            _ => None,
        }
    }

    /// Updates the `Copied` feedback badge state on code block headers.
    pub(crate) fn set_copy_feedback(&mut self, active: bool) {
        if self.handle.copy_feedback_active != active {
            self.handle.copy_feedback_active = active;
            self.handle.bump_content_gen();
        }
    }
}
