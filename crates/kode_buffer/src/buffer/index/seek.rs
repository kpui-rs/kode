// @author kongweiguang
#![deny(unsafe_code)]

//! Direct coarse-block seeking and bounded intra-block line scanning for large files.

use std::sync::Arc;

use super::{
    COARSE_STRIDE_BYTES, IndexProgress, MAX_POSITIONAL_READ_BYTES, ProgressiveSparseIndex,
    SourceError,
};
use crate::buffer::source::BackingSource;

/// Shareable handle for advancing a source's progressive sparse index off the UI thread.
///
/// Design note: cloning this handle shares the same `Arc<ProgressiveSparseIndex>` and backing
/// source so background indexing updates epochs and block summaries visible to the active buffer
/// without mutating document revision state or taking locks across UI rendering.
#[derive(Clone, Debug)]
pub struct SparseIndexJob {
    index: Arc<ProgressiveSparseIndex>,
    source: Arc<dyn BackingSource>,
}

impl SparseIndexJob {
    /// Creates a background indexing job over an existing source and its sparse index.
    pub(crate) fn new(index: Arc<ProgressiveSparseIndex>, source: Arc<dyn BackingSource>) -> Self {
        Self { index, source }
    }

    /// Returns the currently published prefix and total source lengths.
    #[must_use]
    pub fn progress(&self) -> IndexProgress {
        self.index
            .progress()
            .unwrap_or_else(|_| IndexProgress::complete(self.source.len()))
    }

    /// Returns whether every coarse block in the source has been published.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.progress().is_complete()
    }

    /// Returns the current sparse-index publication generation.
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.index.epoch()
    }

    /// Publishes up to `max_blocks` sequential coarse blocks from the backing source.
    pub fn advance_blocks(&self, max_blocks: usize) -> Result<IndexProgress, SourceError> {
        let mut progress = self.index.progress().map_err(|_| SourceError::Io)?;
        for _ in 0..max_blocks {
            if progress.is_complete() {
                break;
            }
            progress = self.index.index_next(self.source.as_ref())?;
        }
        Ok(progress)
    }
}

impl ProgressiveSparseIndex {
    /// Returns the sum of line breaks across all coarse blocks published so far.
    #[must_use]
    pub(crate) fn indexed_line_breaks(&self) -> u64 {
        let Ok(state) = self.state.lock() else {
            return 0;
        };
        state
            .blocks
            .iter()
            .take(state.next_block)
            .map(|block| u64::from(block.line_breaks()))
            .fold(0_u64, u64::saturating_add)
    }

    /// Returns published line breaks, or caches a single `<= 256 KiB` head-window scan while
    /// block 0 is still pending so frame 1 immediately displays visible viewport lines.
    #[must_use]
    pub(crate) fn indexed_or_head_line_breaks(&self, source: &dyn BackingSource) -> u64 {
        let has_published = self
            .state
            .lock()
            .is_ok_and(|state| state.next_block > 0);
        if has_published {
            return self.indexed_line_breaks();
        }
        *self
            .head_line_breaks
            .get_or_init(|| count_head_line_breaks(source, self.total_bytes))
    }

    /// Resolves the byte offset of zero-based `target_line` using published coarse blocks.
    ///
    /// While block 0 is still pending, falls back to scanning the bounded `<= 256 KiB` head window
    /// so visible lines render immediately on frame 1 without waiting for background indexing.
    /// Only the single target coarse block is read from `source`, in bounded `<= 256 KiB` chunks.
    pub(crate) fn line_to_offset_in_source(
        &self,
        source: &dyn BackingSource,
        target_line: u64,
    ) -> Result<Option<u64>, SourceError> {
        if target_line == 0 {
            return Ok(Some(0));
        }
        let target_block = {
            let state = self.state.lock().map_err(|_| SourceError::Io)?;
            if state.next_block == 0 {
                let head_end = self.total_bytes.min(COARSE_STRIDE_BYTES);
                Some((0_u64, head_end, 0_u64))
            } else {
                let mut cursor = 0_u64;
                let mut lines_before = 0_u64;
                let mut found = None;
                for block in state.blocks.iter().take(state.next_block) {
                    let block_len = u64::from(block.utf8_bytes());
                    let block_lines = u64::from(block.line_breaks());
                    if lines_before.saturating_add(block_lines) >= target_line {
                        found = Some((cursor, cursor.saturating_add(block_len), lines_before));
                        break;
                    }
                    cursor = cursor.saturating_add(block_len);
                    lines_before = lines_before.saturating_add(block_lines);
                }
                found
            }
        };
        let Some((block_start, block_end, mut current_line)) = target_block else {
            return Ok(None);
        };
        scan_block_for_line(source, block_start, block_end, &mut current_line, target_line)
    }
}

/// Counts line breaks in the bounded head window (`<= COARSE_STRIDE_BYTES`), deferring a trailing CR at the window boundary.
fn count_head_line_breaks(source: &dyn BackingSource, total_bytes: u64) -> u64 {
    let want = usize::try_from(total_bytes.min(COARSE_STRIDE_BYTES)).unwrap_or(MAX_POSITIONAL_READ_BYTES);
    if want == 0 {
        return 0;
    }
    let mut buf = vec![0_u8; want];
    let mut filled = 0_usize;
    while filled < want {
        match source.read_at(filled as u64, &mut buf[filled..]) {
            Ok(0) | Err(_) => break,
            Ok(got) => filled += got,
        }
    }
    let slice = &buf[..filled];
    let mut breaks = 0_u64;
    let mut i = 0_usize;
    while i < slice.len() {
        match slice[i] {
            b'\r' => {
                if i + 1 == slice.len() && (filled as u64) < total_bytes {
                    // Defer a trailing CR right at the head boundary to avoid splitting CRLF.
                    break;
                }
                breaks = breaks.saturating_add(1);
                if i + 1 < slice.len() && slice[i + 1] == b'\n' {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            b'\n' => {
                breaks = breaks.saturating_add(1);
                i += 1;
            }
            _ => i += 1,
        }
    }
    breaks
}

/// Scans `[block_start, block_end)` in `<= 256 KiB` chunks until `target_line` starts.
fn scan_block_for_line(
    source: &dyn BackingSource,
    block_start: u64,
    block_end: u64,
    current_line: &mut u64,
    target_line: u64,
) -> Result<Option<u64>, SourceError> {
    let mut prev_was_cr = false;
    if block_start > 0 {
        let mut prev = [0_u8; 1];
        if source
            .read_at(block_start - 1, &mut prev)
            .map_err(|_| SourceError::Io)?
            == 1
        {
            prev_was_cr = prev[0] == b'\r';
        }
    }
    let mut offset = block_start;
    let mut chunk = vec![0_u8; MAX_POSITIONAL_READ_BYTES];
    while offset < block_end {
        let want = chunk
            .len()
            .min(usize::try_from(block_end - offset).unwrap_or(usize::MAX));
        let got = source
            .read_at(offset, &mut chunk[..want])
            .map_err(|_| SourceError::Io)?;
        if got == 0 {
            return Err(SourceError::Io);
        }
        let slice = &chunk[..got];
        let mut i = 0_usize;
        while i < slice.len() {
            let b = slice[i];
            if prev_was_cr {
                prev_was_cr = false;
                if b == b'\n' {
                    // The CRLF pair already incremented current_line on the preceding CR.
                    if *current_line == target_line {
                        return Ok(Some(offset + i as u64 + 1));
                    }
                    i += 1;
                    continue;
                } else if *current_line == target_line {
                    return Ok(Some(offset + i as u64));
                }
            }
            match b {
                b'\r' => {
                    *current_line = current_line.saturating_add(1);
                    if i + 1 < slice.len() {
                        if slice[i + 1] == b'\n' {
                            i += 2;
                        } else {
                            i += 1;
                        }
                        if *current_line == target_line {
                            return Ok(Some(offset + i as u64));
                        }
                    } else {
                        prev_was_cr = true;
                        if *current_line == target_line && offset + i as u64 + 1 >= block_end {
                            return Ok(Some(offset + i as u64 + 1));
                        }
                        i += 1;
                    }
                }
                b'\n' => {
                    *current_line = current_line.saturating_add(1);
                    i += 1;
                    if *current_line == target_line {
                        return Ok(Some(offset + i as u64));
                    }
                }
                _ => i += 1,
            }
        }
        offset = offset.saturating_add(got as u64);
    }
    Ok(None)
}
