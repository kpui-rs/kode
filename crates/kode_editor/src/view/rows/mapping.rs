// @author kongweiguang
#![deny(unsafe_code)]

//! Bidirectional `(physical_line, seg_idx, rel_byte) <-> doc_byte` helpers for [`VisualProjection`].

use super::{
    VisualProjection, WrapMode, compute_word_wrap_breaks, doc_byte_to_visual, visual_to_doc_byte,
};
use crate::EditorDocument;

impl VisualProjection {
    /// Maps a line-relative document byte offset to `(seg_idx, seg_rel_byte)` under the active wrap mode.
    #[must_use]
    pub fn doc_byte_to_visual(
        &self,
        document: &EditorDocument,
        physical_line: u64,
        rel_byte: u64,
    ) -> Option<(u64, u64)> {
        let line_text = document
            .read_line_window(physical_line, 0, crate::MAX_LINE_SLICE_BYTES)
            .ok()?;
        let text = line_text.text().trim_end_matches(['\r', '\n']);
        match self.wrap_mode {
            WrapMode::HardNoWrap => Some((0, rel_byte.min(text.len() as u64))),
            WrapMode::Word { tab_width, .. } => {
                let cols = self.wrap_mode.columns().unwrap_or(1) as usize;
                let breaks = compute_word_wrap_breaks(text, cols, tab_width);
                let (seg, seg_rel) = doc_byte_to_visual(text, &breaks, rel_byte as usize);
                Some((seg as u64, seg_rel as u64))
            }
            WrapMode::SoftWrap { .. } => {
                let cols = u64::from(self.wrap_mode.columns().unwrap_or(1));
                let (row, _) =
                    self.row_for_document_column(document, physical_line, rel_byte, false)?;
                let first = self.first_row_for_line(physical_line)?;
                let seg = row.saturating_sub(first);
                let seg_start = self.wrap_start_byte(document, physical_line, seg, cols)?;
                Some((seg, rel_byte.saturating_sub(seg_start)))
            }
        }
    }

    /// Maps `(seg_idx, seg_rel_byte)` back to a line-relative UTF-8 document byte offset.
    #[must_use]
    pub fn visual_to_doc_byte(
        &self,
        document: &EditorDocument,
        physical_line: u64,
        seg_idx: u64,
        seg_rel_byte: u64,
    ) -> Option<u64> {
        match self.wrap_mode {
            WrapMode::HardNoWrap => {
                let (s, e) = document.line_range(physical_line).ok()?;
                Some(seg_rel_byte.min(e.0.saturating_sub(s.0)))
            }
            WrapMode::Word { tab_width, .. } => {
                let line_text = document
                    .read_line_window(physical_line, 0, crate::MAX_LINE_SLICE_BYTES)
                    .ok()?;
                let text = line_text.text().trim_end_matches(['\r', '\n']);
                let cols = self.wrap_mode.columns().unwrap_or(1) as usize;
                let breaks = compute_word_wrap_breaks(text, cols, tab_width);
                Some(visual_to_doc_byte(
                    text,
                    &breaks,
                    seg_idx as usize,
                    seg_rel_byte as usize,
                ) as u64)
            }
            WrapMode::SoftWrap { .. } => {
                let cols = u64::from(self.wrap_mode.columns().unwrap_or(1));
                let seg_start = self.wrap_start_byte(document, physical_line, seg_idx, cols)?;
                Some(seg_start.saturating_add(seg_rel_byte))
            }
        }
    }
}
