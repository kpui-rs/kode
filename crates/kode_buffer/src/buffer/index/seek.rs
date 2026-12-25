// @author kongweiguang
#![deny(unsafe_code)]

//! Direct coarse-block seeking and bounded intra-block line scanning for large files.

use super::{MAX_POSITIONAL_READ_BYTES, ProgressiveSparseIndex, SourceError};
use crate::buffer::source::BackingSource;

impl ProgressiveSparseIndex {
    /// Resolves the byte offset of zero-based `target_line` using published coarse blocks.
    ///
    /// Returns `Ok(None)` when `target_line` lies beyond the indexed prefix or total line count.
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
        };
        let Some((block_start, block_end, mut current_line)) = target_block else {
            return Ok(None);
        };
        scan_block_for_line(source, block_start, block_end, &mut current_line, target_line)
    }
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
