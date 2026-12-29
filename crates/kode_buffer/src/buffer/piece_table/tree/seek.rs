// @author kongweiguang
#![deny(unsafe_code)]

//! Direct `O(log N)` line-to-offset descent over the balanced piece tree and block segment tree.
//!
//! Preserves exact CRLF bridging across adjacent blocks and pieces using `PieceSummary::combine`
//! so every line boundary matches the reference prefix-summary definition without an outer
//! binary search or repeated heap allocations.

use super::{Link, Piece, PieceIndex, node_summary};
use crate::PieceSummary;

/// Returns the byte offset at the start of 0-based `target_line` inside `root`.
///
/// Caller guarantees `root` carries a complete summary and `0 < target_line <= line_breaks`.
pub(in crate::buffer::piece_table) fn seek_line_start(
    root: &Link,
    target_line: u64,
) -> std::io::Result<u64> {
    let mut node = root.as_ref();
    let mut prefix = PieceSummary::empty();
    let mut base_offset = 0_u64;
    while let Some(current) = node {
        let left_sum = node_summary(&current.left);
        let after_left = prefix.combine(left_sum);
        if after_left.line_breaks() >= target_line {
            node = current.left.as_ref();
            continue;
        }
        let piece_sum = current.piece.summary()?;
        let after_piece = after_left.combine(piece_sum);
        if after_piece.line_breaks() >= target_line {
            let bridged = after_left.ends_with_cr() && piece_sum.starts_with_lf();
            let breaks_before = after_left.line_breaks();
            let needed = target_line
                .saturating_sub(breaks_before)
                .saturating_add(u64::from(bridged));
            let local = seek_line_in_piece(&current.piece, needed)?;
            let left_bytes = left_sum.bytes();
            return Ok(base_offset.saturating_add(left_bytes).saturating_add(local));
        }
        base_offset = base_offset
            .saturating_add(left_sum.bytes())
            .saturating_add(current.piece.len);
        prefix = after_piece;
        node = current.right.as_ref();
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "line index exceeded piece tree summary",
    ))
}

/// Finds the byte offset inside `piece` immediately after the `target_break`-th logical break.
///
/// `target_break` is 1-based and counts `\r\n` as a single break.
fn seek_line_in_piece(piece: &Piece, target_break: u64) -> std::io::Result<u64> {
    if target_break == 0 {
        return Ok(0);
    }
    if let Some(index) = &piece.index {
        let abs = index.seek_break_in_range(piece.start, piece.start + piece.len, target_break)?;
        return Ok(abs.saturating_sub(piece.start));
    }
    let abs = seek_break_in_source(
        piece.source.as_ref(),
        piece.start,
        piece.start + piece.len,
        target_break,
    )?;
    Ok(abs.saturating_sub(piece.start))
}

impl PieceIndex {
    /// Descends the block segment tree to locate the `target_break`-th break in `[start, end)`.
    fn seek_break_in_range(
        &self,
        start: u64,
        end: u64,
        target_break: u64,
    ) -> std::io::Result<u64> {
        let first = self.blocks.partition_point(|b| b.end <= start);
        let last = self.blocks.partition_point(|b| b.end < end);
        if first >= self.blocks.len() || last >= self.blocks.len() {
            return Err(std::io::Error::other("piece index line seek out of bounds"));
        }
        if first == last {
            return seek_break_in_source(self.source.as_ref(), start, end, target_break);
        }
        let first_end = self.blocks[first].end.min(end);
        let mut prefix = self.source.summarize(start, first_end)?;
        if prefix.line_breaks() >= target_break {
            return seek_break_in_source(self.source.as_ref(), start, first_end, target_break);
        }
        let full_start = first + 1;
        let full_end = if self.blocks[last].end == end {
            last + 1
        } else {
            last
        };
        if full_start < full_end {
            let block_idx = self.find_full_block(full_start, full_end, &mut prefix, target_break);
            if let Some(idx) = block_idx {
                let block = &self.blocks[idx];
                let bridged = prefix.ends_with_cr() && block.summary.starts_with_lf();
                let needed = target_break
                    .saturating_sub(prefix.line_breaks())
                    .saturating_add(u64::from(bridged));
                return seek_break_in_source(
                    self.source.as_ref(),
                    block.start,
                    block.end,
                    needed,
                );
            }
        }
        if full_end > last {
            return Ok(end);
        }
        let tail_start = self.blocks[last].start;
        let tail_sum = self.source.summarize(tail_start, end)?;
        let bridged = prefix.ends_with_cr() && tail_sum.starts_with_lf();
        let needed = target_break
            .saturating_sub(prefix.line_breaks())
            .saturating_add(u64::from(bridged));
        seek_break_in_source(self.source.as_ref(), tail_start, end, needed)
    }

    /// Scans the segment-tree blocks in `[left, right)` in `O(log B)` to find the target block.
    ///
    /// On miss, updates `prefix` to include all blocks in `[left, right)`. On hit, leaves `prefix`
    /// equal to the combined summary strictly before the returned block index.
    fn find_full_block(
        &self,
        left: usize,
        right: usize,
        prefix: &mut PieceSummary,
        target_break: u64,
    ) -> Option<usize> {
        // Decompose `[left, right)` into at most `2 * log2(B)` disjoint segment-tree nodes.
        let mut nodes_left = Vec::with_capacity(24);
        let mut nodes_right = Vec::with_capacity(24);
        let mut l = left + self.base;
        let mut r = right + self.base;
        while l < r {
            if l & 1 == 1 {
                nodes_left.push(l);
                l += 1;
            }
            if r & 1 == 1 {
                r -= 1;
                nodes_right.push(r);
            }
            l /= 2;
            r /= 2;
        }
        nodes_right.reverse();
        nodes_left.extend(nodes_right);
        for mut idx in nodes_left {
            let candidate = prefix.combine(self.tree[idx]);
            if candidate.line_breaks() < target_break {
                *prefix = candidate;
                continue;
            }
            while idx < self.base {
                let left_child = idx * 2;
                let with_left = prefix.combine(self.tree[left_child]);
                if with_left.line_breaks() >= target_break {
                    idx = left_child;
                } else {
                    *prefix = with_left;
                    idx = left_child + 1;
                }
            }
            return Some(idx - self.base);
        }
        None
    }
}

/// Scans a bounded backing-source slice once to return the byte offset after `target_break`.
fn seek_break_in_source(
    source: &dyn crate::buffer::source::BackingSource,
    start: u64,
    end: u64,
    target_break: u64,
) -> std::io::Result<u64> {
    let mut pos = start;
    let mut breaks = 0_u64;
    let mut prev_cr = false;
    let mut buf = [0_u8; 4096];
    while pos < end {
        let want = usize::try_from((end - pos).min(buf.len() as u64)).unwrap_or(buf.len());
        let read = source.read_at(pos, &mut buf[..want])?;
        if read == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "source ended during line seek",
            ));
        }
        for (idx, &byte) in buf[..read].iter().enumerate() {
            if byte == b'\r' {
                breaks = breaks.saturating_add(1);
                prev_cr = true;
                if breaks == target_break {
                    let mut out = pos + idx as u64 + 1;
                    // Consume paired `\n` inside the same slice or immediately after it.
                    if idx + 1 < read {
                        if buf[idx + 1] == b'\n' {
                            out += 1;
                        }
                    } else if out < end {
                        let mut next = [0_u8; 1];
                        if source.read_at(out, &mut next)? == 1 && next[0] == b'\n' {
                            out += 1;
                        }
                    }
                    return Ok(out);
                }
            } else if byte == b'\n' {
                if !prev_cr {
                    breaks = breaks.saturating_add(1);
                    if breaks == target_break {
                        return Ok(pos + idx as u64 + 1);
                    }
                }
                prev_cr = false;
            } else {
                prev_cr = false;
            }
        }
        pos += read as u64;
    }
    Ok(end)
}
