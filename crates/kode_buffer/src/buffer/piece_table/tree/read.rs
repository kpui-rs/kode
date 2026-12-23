// @author kongweiguang

//! Immutable piece-tree range reads.

use super::{Link, node_summary};

/// Copies an immutable tree range into caller-owned bytes.
pub(in crate::buffer::piece_table) fn read_node(
    root: &Link,
    start: u64,
    end: u64,
    output: &mut Vec<u8>,
) -> std::io::Result<()> {
    let Some(node) = root else {
        return Ok(());
    };
    let left_len = node_summary(&node.left).bytes();
    let piece_end = left_len + node.piece.len;
    if start < left_len {
        read_node(&node.left, start, end.min(left_len), output)?;
    }
    if start < piece_end && end > left_len {
        let local_start = start.saturating_sub(left_len);
        let local_end = end.min(piece_end) - left_len;
        let mut cursor = node.piece.start + local_start;
        let finish = node.piece.start + local_end;
        let mut chunk = vec![0_u8; 64 * 1024];
        while cursor < finish {
            let requested =
                usize::try_from((finish - cursor).min(chunk.len() as u64)).unwrap_or(chunk.len());
            let count = node.piece.source.read_at(cursor, &mut chunk[..requested])?;
            if count == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "piece source changed while reading",
                ));
            }
            output.extend_from_slice(&chunk[..count]);
            cursor += count as u64;
        }
    }
    if end > piece_end {
        read_node(
            &node.right,
            start.saturating_sub(piece_end),
            end - piece_end,
            output,
        )?;
    }
    Ok(())
}
