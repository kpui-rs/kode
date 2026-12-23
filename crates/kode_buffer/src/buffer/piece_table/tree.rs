// @author kongweiguang

//! Piece ranges, sparse indexes, and aggregate tree operations.

use std::sync::Arc;

use crate::PieceSummary;
use crate::buffer::source::BackingSource;

const CHECKPOINT_BYTES: u64 = 4096;
pub(super) const INDEX_LIMIT_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(super) struct Piece {
    pub(super) source: Arc<dyn BackingSource>,
    pub(super) start: u64,
    pub(super) len: u64,
    pub(super) index: Option<Arc<PieceIndex>>,
}

impl Piece {
    fn summary(&self) -> std::io::Result<PieceSummary> {
        self.summary_range(0, self.len)
    }

    fn summary_range(&self, start: u64, end: u64) -> std::io::Result<PieceSummary> {
        if start > end || end > self.len {
            return Err(std::io::Error::other("piece range out of bounds"));
        }
        if let Some(index) = &self.index {
            index.range(self.start + start, self.start + end)
        } else {
            self.source.summarize(self.start + start, self.start + end)
        }
    }

    fn boundary(&self, offset: u64) -> std::io::Result<bool> {
        Ok(offset <= self.len && self.source.is_boundary(self.start + offset)?)
    }
}

#[derive(Clone, Debug)]
struct Block {
    start: u64,
    end: u64,
    summary: PieceSummary,
}

#[derive(Clone, Debug)]
pub(super) struct PieceIndex {
    source: Arc<dyn BackingSource>,
    blocks: Vec<Block>,
    base: usize,
    tree: Vec<PieceSummary>,
}

impl PieceIndex {
    pub(super) fn build(source: Arc<dyn BackingSource>) -> std::io::Result<Self> {
        let mut blocks = Vec::new();
        let mut source_at = 0_u64;
        let mut bytes = vec![0_u8; 64 * 1024 + 4];
        while source_at < source.len() {
            let batch_len =
                usize::try_from((source.len() - source_at).min(64 * 1024)).unwrap_or(64 * 1024);
            let read_limit = usize::try_from((source.len() - source_at).min(batch_len as u64 + 4))
                .unwrap_or(batch_len);
            let mut read = 0;
            while read < read_limit {
                let count =
                    source.read_at(source_at + read as u64, &mut bytes[read..read_limit])?;
                if count == 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "source changed while building piece checkpoints",
                    ));
                }
                read += count;
            }
            let mut batch_end = batch_len;
            while batch_end > 0 && batch_end < read && bytes[batch_end] & 0b1100_0000 == 0b1000_0000
            {
                batch_end -= 1;
            }
            if batch_end == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "checkpoint batch begins inside a UTF-8 scalar",
                ));
            }
            let mut local = 0;
            while local < batch_end {
                let mut local_end = (local + CHECKPOINT_BYTES as usize).min(batch_end);
                while local_end > local
                    && local_end < read
                    && bytes[local_end] & 0b1100_0000 == 0b1000_0000
                {
                    local_end -= 1;
                }
                if local_end == local {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "checkpoint split is not a UTF-8 boundary",
                    ));
                }
                let text = std::str::from_utf8(&bytes[local..local_end]).map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid UTF-8 source")
                })?;
                blocks.push(Block {
                    start: source_at + local as u64,
                    end: source_at + local_end as u64,
                    summary: PieceSummary::from_utf8(text),
                });
                local = local_end;
            }
            source_at += batch_end as u64;
        }
        let base = blocks.len().next_power_of_two().max(1);
        let mut tree = vec![PieceSummary::empty(); base * 2];
        for (index, block) in blocks.iter().enumerate() {
            tree[base + index] = block.summary;
        }
        for index in (1..base).rev() {
            tree[index] = tree[index * 2].combine(tree[index * 2 + 1]);
        }
        Ok(Self {
            source,
            blocks,
            base,
            tree,
        })
    }

    fn full_range(&self, mut left: usize, mut right: usize) -> PieceSummary {
        let mut before = PieceSummary::empty();
        let mut after = PieceSummary::empty();
        left += self.base;
        right += self.base;
        while left < right {
            if left & 1 == 1 {
                before = before.combine(self.tree[left]);
                left += 1;
            }
            if right & 1 == 1 {
                right -= 1;
                after = self.tree[right].combine(after);
            }
            left /= 2;
            right /= 2;
        }
        before.combine(after)
    }

    fn range(&self, start: u64, end: u64) -> std::io::Result<PieceSummary> {
        if start == end {
            return Ok(PieceSummary::empty());
        }
        let first = self.blocks.partition_point(|block| block.end <= start);
        let last = self.blocks.partition_point(|block| block.end < end);
        if first >= self.blocks.len() {
            return Err(std::io::Error::other("piece index range out of bounds"));
        }
        if first == last {
            return self.source.summarize(start, end);
        }
        let prefix_end = end.min(self.blocks[first].end);
        let mut summary = self.source.summarize(start, prefix_end)?;
        if prefix_end == end {
            return Ok(summary);
        }
        let end_block = self.blocks.partition_point(|block| block.end < end);
        let full_start = first + 1;
        let full_end = if self.blocks[end_block].end == end {
            end_block + 1
        } else {
            end_block
        };
        if full_start < full_end {
            summary = summary.combine(self.full_range(full_start, full_end));
        }
        if self.blocks[end_block].end > end {
            summary = summary.combine(self.source.summarize(self.blocks[end_block].start, end)?);
        }
        Ok(summary)
    }
}

pub(super) type Link = Option<Box<Node>>;
type SplitRoots = (Link, Link);

#[derive(Debug)]
pub(super) struct Node {
    piece: Piece,
    left: Link,
    right: Link,
    summary: PieceSummary,
    height: u32,
}

impl Node {
    pub(super) fn new(piece: Piece) -> std::io::Result<Self> {
        let summary = piece.summary()?;
        Ok(Self {
            piece,
            left: None,
            right: None,
            summary,
            height: 1,
        })
    }

    fn with_children(piece: Piece, left: Link, right: Link) -> std::io::Result<Self> {
        let mut node = Self {
            piece,
            left,
            right,
            summary: PieceSummary::empty(),
            height: 1,
        };
        node.update()?;
        Ok(node)
    }

    fn update(&mut self) -> std::io::Result<()> {
        self.summary = node_summary(&self.left)
            .combine(self.piece.summary()?)
            .combine(node_summary(&self.right));
        self.height = 1 + height(&self.left).max(height(&self.right));
        Ok(())
    }
}

fn height(root: &Link) -> u32 {
    root.as_ref().map_or(0, |node| node.height)
}

pub(super) fn node_summary(root: &Link) -> PieceSummary {
    root.as_ref()
        .map_or(PieceSummary::empty(), |node| node.summary)
}

fn rotate_left(mut root: Box<Node>) -> std::io::Result<Box<Node>> {
    let Some(mut pivot) = root.right.take() else {
        return Ok(root);
    };
    root.right = pivot.left.take();
    root.update()?;
    pivot.left = Some(root);
    pivot.update()?;
    Ok(pivot)
}

fn rotate_right(mut root: Box<Node>) -> std::io::Result<Box<Node>> {
    let Some(mut pivot) = root.left.take() else {
        return Ok(root);
    };
    root.left = pivot.right.take();
    root.update()?;
    pivot.right = Some(root);
    pivot.update()?;
    Ok(pivot)
}

fn rebalance(mut root: Box<Node>) -> std::io::Result<Box<Node>> {
    root.update()?;
    let skew = height(&root.left) as i64 - height(&root.right) as i64;
    if skew > 1 {
        let left = root
            .left
            .take()
            .ok_or_else(|| std::io::Error::other("missing left tree during rebalance"))?;
        root.left = if height(&left.left) < height(&left.right) {
            Some(rotate_left(left)?)
        } else {
            Some(left)
        };
        return rotate_right(root);
    }
    if skew < -1 {
        let right = root
            .right
            .take()
            .ok_or_else(|| std::io::Error::other("missing right tree during rebalance"))?;
        root.right = if height(&right.right) < height(&right.left) {
            Some(rotate_right(right)?)
        } else {
            Some(right)
        };
        return rotate_left(root);
    }
    Ok(root)
}

fn join_with_piece(left: Link, piece: Piece, right: Link) -> std::io::Result<Link> {
    if height(&left) > height(&right) + 1 {
        let Some(mut root) = left else {
            return Err(std::io::Error::other("missing left tree during join"));
        };
        root.right = join_with_piece(root.right.take(), piece, right)?;
        return Ok(Some(rebalance(root)?));
    }
    if height(&right) > height(&left) + 1 {
        let Some(mut root) = right else {
            return Err(std::io::Error::other("missing right tree during join"));
        };
        root.left = join_with_piece(left, piece, root.left.take())?;
        return Ok(Some(rebalance(root)?));
    }
    Ok(Some(Box::new(Node::with_children(piece, left, right)?)))
}

pub(super) fn merge(left: Link, right: Link) -> std::io::Result<Link> {
    match (left, right) {
        (None, tree) | (tree, None) => Ok(tree),
        (Some(left), Some(right)) => {
            let (piece, right) = take_min(right)?;
            join_with_piece(Some(left), piece, right)
        }
    }
}

fn take_min(mut root: Box<Node>) -> std::io::Result<(Piece, Link)> {
    let Some(left) = root.left.take() else {
        return Ok((root.piece, root.right.take()));
    };
    let (piece, remaining) = take_min(left)?;
    root.left = remaining;
    Ok((piece, Some(rebalance(root)?)))
}

pub(super) fn split(root: Link, offset: u64) -> std::io::Result<SplitRoots> {
    let Some(mut node) = root else {
        return Ok((None, None));
    };
    let left_len = node_summary(&node.left).bytes();
    let piece_end = left_len + node.piece.len;
    if offset < left_len {
        let (left, middle) = split(node.left.take(), offset)?;
        return Ok((
            left,
            join_with_piece(middle, node.piece, node.right.take())?,
        ));
    }
    if offset > piece_end {
        let (middle, right) = split(node.right.take(), offset - piece_end)?;
        return Ok((
            join_with_piece(node.left.take(), node.piece, middle)?,
            right,
        ));
    }
    if offset == left_len {
        return Ok((
            node.left.take(),
            join_with_piece(None, node.piece, node.right.take())?,
        ));
    }
    if offset == piece_end {
        return Ok((
            join_with_piece(node.left.take(), node.piece, None)?,
            node.right.take(),
        ));
    }
    let local = offset - left_len;
    if !node.piece.boundary(local)? {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "piece split is not a UTF-8 boundary",
        ));
    }
    let mut first = node.piece.clone();
    first.len = local;
    let mut second = node.piece;
    second.start += local;
    second.len -= local;
    let left = join_with_piece(node.left.take(), first, None)?;
    let right = join_with_piece(None, second, node.right.take())?;
    Ok((left, right))
}

pub(super) fn query_node(root: &Link, start: u64, end: u64) -> std::io::Result<PieceSummary> {
    let Some(node) = root else {
        return Ok(PieceSummary::empty());
    };
    if start == 0 && end == node.summary.bytes() {
        return Ok(node.summary);
    }
    let left_len = node_summary(&node.left).bytes();
    let piece_end = left_len + node.piece.len;
    let mut summary = PieceSummary::empty();
    if start < left_len {
        summary = summary.combine(query_node(&node.left, start, end.min(left_len))?);
    }
    if start < piece_end && end > left_len {
        let local_start = start.saturating_sub(left_len);
        let local_end = end.min(piece_end) - left_len;
        summary = summary.combine(node.piece.summary_range(local_start, local_end)?);
    }
    if end > piece_end {
        summary = summary.combine(query_node(
            &node.right,
            start.saturating_sub(piece_end),
            end - piece_end,
        )?);
    }
    Ok(summary)
}

pub(super) fn read_node(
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
