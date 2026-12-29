// @author kongweiguang
#![deny(unsafe_code)]

//! Interactive Markdown preview actions: bidirectional scroll sync, TOC toggles, and code copy.

use super::types::PreviewContent;
use super::{PreviewRouter, ScrollOrigin};

impl PreviewRouter {
    /// Syncs Markdown preview scroll offset from the active source top line (`SplitScroll`).
    pub(crate) fn sync_preview_from_source(&mut self, source_line_1based: u64) -> bool {
        let Some(PreviewContent::Markdown { doc, .. }) = self.active.as_ref() else {
            return false;
        };
        let before = self.handle.scroll_y;
        let max_scroll = (doc.total_height_px - 240.0).max(0.0);
        self.handle.release_scroll_lock();
        let _ = self.handle.sync_scroll_with_lock(
            ScrollOrigin::Source,
            &doc.anchors,
            source_line_1based.max(1) as f32,
        );
        self.handle.scroll_y = self.handle.scroll_y.clamp(0.0, max_scroll);
        self.handle.release_scroll_lock();
        let changed = (self.handle.scroll_y - before).abs() > 0.01;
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
        self.handle.release_scroll_lock();
        let line = self.handle.sync_scroll_with_lock(
            ScrollOrigin::Preview,
            &doc.anchors,
            self.handle.scroll_y,
        )?;
        self.handle.release_scroll_lock();
        Some(line.round().max(1.0) as u64)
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
            kode_preview::RichMarkdownBlock::CodeBlock { code, .. } => Some(code.clone()),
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
