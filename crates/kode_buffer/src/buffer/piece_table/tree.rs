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

pub(super) type Link = Option<Arc<Node>>;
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
    /// Creates a leaf node with a cached source summary.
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

    /// Rebuilds an immutable node from shared children and refreshed metrics.
    fn with_children(piece: Piece, left: Link, right: Link) -> std::io::Result<Self> {
        let summary = node_summary(&left)
            .combine(piece.summary()?)
            .combine(node_summary(&right));
        let height = 1 + height(&left).max(height(&right));
        Ok(Self {
            piece,
            left,
            right,
            summary,
            height,
        })
    }
}

/// Returns the AVL height of an optional shared root.
fn height(root: &Link) -> u32 {
    root.as_ref().map_or(0, |node| node.height)
}

/// Returns the cached summary of an optional shared root.
pub(super) fn node_summary(root: &Link) -> PieceSummary {
    root.as_ref()
        .map_or(PieceSummary::empty(), |node| node.summary)
}

/// Rotates a shared root left while rebuilding only the affected path.
fn rotate_left(root: Arc<Node>) -> std::io::Result<Arc<Node>> {
    let Some(pivot) = root.right.as_ref() else {
        return Ok(root);
    };
    let left = Arc::new(Node::with_children(
        root.piece.clone(),
        root.left.clone(),
        pivot.left.clone(),
    )?);
    Ok(Arc::new(Node::with_children(
        pivot.piece.clone(),
        Some(left),
        pivot.right.clone(),
    )?))
}

/// Rotates a shared root right while rebuilding only the affected path.
fn rotate_right(root: Arc<Node>) -> std::io::Result<Arc<Node>> {
    let Some(pivot) = root.left.as_ref() else {
        return Ok(root);
    };
    let right = Arc::new(Node::with_children(
        root.piece.clone(),
        pivot.right.clone(),
        root.right.clone(),
    )?);
    Ok(Arc::new(Node::with_children(
        pivot.piece.clone(),
        pivot.left.clone(),
        Some(right),
    )?))
}

/// Builds and balances one immutable AVL node from candidate children.
fn rebalance(piece: Piece, left: Link, right: Link) -> std::io::Result<Arc<Node>> {
    let root = Arc::new(Node::with_children(piece, left, right)?);
    let skew = height(&root.left) as i64 - height(&root.right) as i64;
    if skew > 1 {
        let pivot = root
            .left
            .as_ref()
            .cloned()
            .ok_or_else(|| std::io::Error::other("missing left tree during rebalance"))?;
        let adjusted = if height(&pivot.left) < height(&pivot.right) {
            rotate_left(pivot)?
        } else {
            pivot
        };
        let new_right = Arc::new(Node::with_children(
            root.piece.clone(),
            adjusted.right.clone(),
            root.right.clone(),
        )?);
        return Ok(Arc::new(Node::with_children(
            adjusted.piece.clone(),
            adjusted.left.clone(),
            Some(new_right),
        )?));
    }
    if skew < -1 {
        let pivot = root
            .right
            .as_ref()
            .cloned()
            .ok_or_else(|| std::io::Error::other("missing right tree during rebalance"))?;
        let adjusted = if height(&pivot.right) < height(&pivot.left) {
            rotate_right(pivot)?
        } else {
            pivot
        };
        let new_left = Arc::new(Node::with_children(
            root.piece.clone(),
            root.left.clone(),
            adjusted.left.clone(),
        )?);
        return Ok(Arc::new(Node::with_children(
            adjusted.piece.clone(),
            Some(new_left),
            adjusted.right.clone(),
        )?));
    }
    Ok(root)
}

/// Joins two shared trees around one piece without mutating either input root.
fn join_with_piece(left: Link, piece: Piece, right: Link) -> std::io::Result<Link> {
    if height(&left) > height(&right) + 1 {
        let root = left
            .as_ref()
            .ok_or_else(|| std::io::Error::other("missing left tree during join"))?;
        let joined = join_with_piece(root.right.clone(), piece, right)?;
        return Ok(Some(rebalance(
            root.piece.clone(),
            root.left.clone(),
            joined,
        )?));
    }
    if height(&right) > height(&left) + 1 {
        let root = right
            .as_ref()
            .ok_or_else(|| std::io::Error::other("missing right tree during join"))?;
        let joined = join_with_piece(left, piece, root.left.clone())?;
        return Ok(Some(rebalance(
            root.piece.clone(),
            joined,
            root.right.clone(),
        )?));
    }
    Ok(Some(Arc::new(Node::with_children(piece, left, right)?)))
}

/// Merges two ordered shared trees while preserving all prior snapshots.
pub(super) fn merge(left: Link, right: Link) -> std::io::Result<Link> {
    match (left, right) {
        (None, tree) | (tree, None) => Ok(tree),
        (Some(left), Some(right)) => {
            let (piece, right) = take_min(right)?;
            join_with_piece(Some(left), piece, right)
        }
    }
}

/// Removes the leftmost piece from a shared tree and rebuilds its search path.
fn take_min(root: Arc<Node>) -> std::io::Result<(Piece, Link)> {
    let Some(left) = root.left.as_ref() else {
        return Ok((root.piece.clone(), root.right.clone()));
    };
    let (piece, remaining) = take_min(Arc::clone(left))?;
    Ok((
        piece,
        Some(rebalance(
            root.piece.clone(),
            remaining,
            root.right.clone(),
        )?),
    ))
}

/// Splits a shared tree at one byte offset without changing the original root.
pub(super) fn split(root: Link, offset: u64) -> std::io::Result<SplitRoots> {
    let Some(node) = root else {
        return Ok((None, None));
    };
    let left_len = node_summary(&node.left).bytes();
    let piece_end = left_len + node.piece.len;
    if offset < left_len {
        let (left, middle) = split(node.left.clone(), offset)?;
        return Ok((
            left,
            join_with_piece(middle, node.piece.clone(), node.right.clone())?,
        ));
    }
    if offset > piece_end {
        let (middle, right) = split(node.right.clone(), offset - piece_end)?;
        return Ok((
            join_with_piece(node.left.clone(), node.piece.clone(), middle)?,
            right,
        ));
    }
    if offset == left_len {
        return Ok((
            node.left.clone(),
            join_with_piece(None, node.piece.clone(), node.right.clone())?,
        ));
    }
    if offset == piece_end {
        return Ok((
            join_with_piece(node.left.clone(), node.piece.clone(), None)?,
            node.right.clone(),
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
    let mut second = node.piece.clone();
    second.start += local;
    second.len -= local;
    let left = join_with_piece(node.left.clone(), first, None)?;
    let right = join_with_piece(None, second, node.right.clone())?;
    Ok((left, right))
}

/// Queries a cached or source-backed summary from an immutable tree range.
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

mod read;
mod seek;
pub(super) use read::read_node;
pub(super) use seek::seek_line_start;
