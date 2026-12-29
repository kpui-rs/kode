// @author kongweiguang

//! Progressive sparse UTF-8 summaries with fixed resident-memory limits.

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::PieceSummary;
use crate::buffer::source::{BackingSource, ReadClass};

mod micro_cache;
mod publish;
pub mod seek;
use micro_cache::MicroCache;
use publish::set_publish_state;

#[cfg(test)]
#[path = "index/tests.rs"]
mod tests;

/// Maximum bytes represented by one coarse summary block.
pub const COARSE_STRIDE_BYTES: u64 = 256 * 1024;
/// Maximum number of coarse blocks accepted by one source index.
pub const MAX_COARSE_BLOCKS: usize = 65_536;
/// Maximum copied bytes accepted by one positional read.
pub const MAX_POSITIONAL_READ_BYTES: usize = 256 * 1024;
/// Number of active micro-cache pages retained by one source index.
pub const MAX_MICRO_CACHE_PAGES: usize = 1_024;
/// Logical byte stride covered by one micro-cache page.
pub const MICRO_CACHE_STRIDE_BYTES: u64 = 4 * 1024;

const PUBLISHED: u8 = 2;

/// Sparse-index work needed before an exact answer can be produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexRequirement {
    /// Index every source block before producing a document-wide answer.
    Complete,
    /// Index the prefix ending at the requested source byte.
    ThroughByte(u64),
}

/// Result of a query against a source whose sparse index may still be advancing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution<T> {
    /// The exact answer is available.
    Ready(T),
    /// More index work is required before an exact answer is available.
    Pending(IndexRequirement),
    /// The source or index can no longer provide an answer.
    Unavailable(SourceError),
}

/// Failure state reported by a source or its progressive index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceError {
    /// A source read failed.
    Io,
    /// The source contains invalid or truncated UTF-8.
    InvalidUtf8,
    /// A source changed while a stable snapshot was being captured.
    ChangedDuringCapture,
    /// A positional read was cancelled after its final completion was drained.
    Cancelled,
    /// The source generation no longer matches the request.
    StaleGeneration,
}

/// Prefix and total source lengths represented by an index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndexProgress {
    indexed_prefix_bytes: u64,
    indexed_total_bytes: u64,
}

impl IndexProgress {
    /// Creates a complete progress value for a non-indexed or empty source.
    pub(crate) const fn complete(total: u64) -> Self {
        Self {
            indexed_prefix_bytes: total,
            indexed_total_bytes: total,
        }
    }

    /// Returns the contiguous indexed prefix length.
    #[must_use]
    pub const fn indexed_prefix_bytes(self) -> u64 {
        self.indexed_prefix_bytes
    }

    /// Returns the complete source length.
    #[must_use]
    pub const fn indexed_total_bytes(self) -> u64 {
        self.indexed_total_bytes
    }

    /// Returns whether every source byte is covered by published coarse blocks.
    #[must_use]
    pub const fn is_complete(self) -> bool {
        self.indexed_prefix_bytes == self.indexed_total_bytes
    }
}

/// Compact 24-byte summary for one coarse source block.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoarseBlock {
    utf8_bytes_and_flags: u32,
    utf16_units: u32,
    line_breaks: u32,
    first_line_bytes: u32,
    last_line_bytes: u32,
    max_line_bytes: u32,
}

impl CoarseBlock {
    /// Returns the source byte count represented by this block.
    #[must_use]
    pub const fn utf8_bytes(self) -> u32 {
        self.utf8_bytes_and_flags & 0x0007_ffff
    }

    /// Returns the UTF-16 code-unit count represented by this block.
    #[must_use]
    pub const fn utf16_units(self) -> u32 {
        self.utf16_units
    }

    /// Returns the logical line-break count represented by this block.
    #[must_use]
    pub const fn line_breaks(self) -> u32 {
        self.line_breaks
    }

    /// Returns the exact summary represented by this block.
    #[must_use]
    pub fn summary(self) -> PieceSummary {
        PieceSummary::from_ascii_metrics(
            u64::from(self.utf8_bytes()),
            u64::from(self.line_breaks),
            u64::from(self.first_line_bytes),
            u64::from(self.last_line_bytes),
            u64::from(self.max_line_bytes),
            crate::summary::SummaryEdges {
                starts_with_lf: self.utf8_bytes_and_flags & (1 << 19) != 0,
                ends_with_cr: self.utf8_bytes_and_flags & (1 << 20) != 0,
            },
        )
        .with_utf16_units(u64::from(self.utf16_units))
    }

    /// Builds a compact block record from an exact UTF-8 summary.
    fn from_summary(summary: PieceSummary) -> Self {
        Self {
            utf8_bytes_and_flags: summary.bytes() as u32
                | (u32::from(summary.starts_with_lf()) << 19)
                | (u32::from(summary.ends_with_cr()) << 20),
            utf16_units: summary.utf16_units() as u32,
            line_breaks: summary.line_breaks() as u32,
            first_line_bytes: summary.first_line_bytes() as u32,
            last_line_bytes: summary.last_line_bytes() as u32,
            max_line_bytes: summary.max_line_bytes() as u32,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct AggregationSummary {
    values: [u64; 8],
}

impl AggregationSummary {
    /// Packs eight 64-bit text metrics into one 64-byte tree node.
    fn from_summary(summary: PieceSummary) -> Self {
        Self {
            values: [
                summary.bytes(),
                summary.utf16_units(),
                summary.line_breaks(),
                summary.first_line_bytes(),
                summary.last_line_bytes(),
                summary.max_line_bytes(),
                u64::from(summary.starts_with_lf()),
                u64::from(summary.ends_with_cr()),
            ],
        }
    }

    /// Reconstructs the text summary represented by this aggregation node.
    fn summary(self) -> PieceSummary {
        PieceSummary::from_ascii_metrics(
            self.values[0],
            self.values[2],
            self.values[3],
            self.values[4],
            self.values[5],
            crate::summary::SummaryEdges {
                starts_with_lf: self.values[6] != 0,
                ends_with_cr: self.values[7] != 0,
            },
        )
        .with_utf16_units(self.values[1])
    }
}

#[derive(Debug)]
struct IndexState {
    blocks: Box<[CoarseBlock]>,
    publish_bits: Vec<u8>,
    aggregation_tree: Vec<AggregationSummary>,
    level_counts: Vec<usize>,
    level_offsets: Vec<usize>,
    next_block: usize,
    indexed_prefix_bytes: u64,
    failure: Option<SourceError>,
    micro_cache: MicroCache,
}

/// Bounded two-tier index for a stable or live positional source.
#[derive(Debug)]
pub struct ProgressiveSparseIndex {
    total_bytes: u64,
    state: Mutex<IndexState>,
    epoch: AtomicU64,
    head_line_breaks: OnceLock<u64>,
}

impl ProgressiveSparseIndex {
    /// Creates fixed Tier 1 storage for a source up to 16 GiB.
    pub fn new(total_bytes: u64) -> std::io::Result<Self> {
        let block_count = total_bytes.div_ceil(COARSE_STRIDE_BYTES);
        let block_count = usize::try_from(block_count)
            .map_err(|_| std::io::Error::other("source index exceeds address space"))?;
        if block_count > MAX_COARSE_BLOCKS {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "source exceeds the 16 GiB sparse-index limit",
            ));
        }
        let mut level_counts = Vec::new();
        let mut children = block_count;
        while children > 0 {
            let nodes = children.div_ceil(64);
            level_counts.push(nodes);
            if nodes == 1 {
                break;
            }
            children = nodes;
        }
        let mut level_offsets = Vec::with_capacity(level_counts.len());
        let mut tree_values = 0_usize;
        for nodes in &level_counts {
            level_offsets.push(tree_values);
            tree_values = tree_values
                .checked_add(*nodes)
                .ok_or_else(|| std::io::Error::other("index tree size overflow"))?;
        }
        let blocks = vec![CoarseBlock::default(); block_count].into_boxed_slice();
        let publish_bits = vec![0; block_count.div_ceil(4)];
        Ok(Self {
            total_bytes,
            state: Mutex::new(IndexState {
                blocks,
                publish_bits,
                aggregation_tree: vec![AggregationSummary::default(); tree_values],
                level_counts,
                level_offsets,
                next_block: 0,
                indexed_prefix_bytes: 0,
                failure: None,
                micro_cache: MicroCache::default(),
            }),
            epoch: AtomicU64::new(0),
            head_line_breaks: OnceLock::new(),
        })
    }

    /// Returns the current sparse-index publication generation.
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    /// Returns the contiguous indexed prefix and total source lengths.
    pub fn progress(&self) -> std::io::Result<IndexProgress> {
        let state = self
            .state
            .lock()
            .map_err(|_| std::io::Error::other("sparse index lock poisoned"))?;
        Ok(IndexProgress {
            indexed_prefix_bytes: state.indexed_prefix_bytes,
            indexed_total_bytes: self.total_bytes,
        })
    }

    /// Publishes one sequential coarse block without changing document content state.
    pub fn index_next(&self, source: &dyn BackingSource) -> Result<IndexProgress, SourceError> {
        let (block_index, start, amount) = {
            let mut state = self.state.lock().map_err(|_| SourceError::Io)?;
            if let Some(failure) = state.failure.clone() {
                return Err(failure);
            }
            if state.indexed_prefix_bytes == self.total_bytes {
                return Ok(IndexProgress {
                    indexed_prefix_bytes: self.total_bytes,
                    indexed_total_bytes: self.total_bytes,
                });
            }
        let index = state.next_block;
        set_publish_state(&mut state.publish_bits, index, 1);
        let start = state.indexed_prefix_bytes;
        let amount = (self.total_bytes - start).min(COARSE_STRIDE_BYTES) as usize;
        (index, start, amount)
        };
        let bytes = read_block(source, start, amount, self.total_bytes)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| SourceError::InvalidUtf8)?;
        let summary = PieceSummary::from_utf8(text);
        let coarse = CoarseBlock::from_summary(summary);
        let progress = {
            let mut state = self.state.lock().map_err(|_| SourceError::Io)?;
            if state.next_block != block_index {
                return Err(SourceError::StaleGeneration);
            }
            state.blocks[block_index] = coarse;
            set_publish_state(&mut state.publish_bits, block_index, PUBLISHED);
            state.indexed_prefix_bytes = state
                .indexed_prefix_bytes
                .checked_add(u64::from(coarse.utf8_bytes()))
                .ok_or(SourceError::Io)?;
            state.next_block += 1;
            update_aggregation(&mut state, block_index);
            IndexProgress {
                indexed_prefix_bytes: state.indexed_prefix_bytes,
                indexed_total_bytes: self.total_bytes,
            }
        };
        self.epoch.fetch_add(1, Ordering::AcqRel);
        Ok(progress)
    }

    /// Returns an exact indexed summary when the requested range aligns with published blocks.
    pub fn summary_if_ready(&self, start: u64, end: u64) -> Option<PieceSummary> {
        if start > end || end > self.total_bytes {
            return None;
        }
        if start == end {
            return Some(PieceSummary::empty());
        }
        let state = self.state.lock().ok()?;
        let mut cursor = 0_u64;
        let mut summary = PieceSummary::empty();
        let mut matched_start = false;
        for block in state.blocks.iter().take(state.next_block) {
            let block_end = cursor.checked_add(u64::from(block.utf8_bytes()))?;
            if cursor == start {
                matched_start = true;
            }
            if cursor >= start && block_end <= end {
                summary = summary.combine(block.summary());
                if block_end == end {
                    return Some(summary);
                }
            } else if cursor < end && block_end > start {
                return None;
            }
            cursor = block_end;
        }
        (matched_start && end == cursor).then_some(summary)
    }

    /// Caches one 4 KiB line-break summary page, evicting the oldest page at capacity.
    pub fn cache_micro_page(
        &self,
        source: &dyn BackingSource,
        page_number: u64,
    ) -> Result<(), SourceError> {
        let mut state = self.state.lock().map_err(|_| SourceError::Io)?;
        state
            .micro_cache
            .cache_page(source, self.total_bytes, page_number)
    }

    /// Returns currently resident Tier 1 and Tier 2 payload bytes.
    pub fn resident_bytes(&self) -> std::io::Result<usize> {
        let state = self
            .state
            .lock()
            .map_err(|_| std::io::Error::other("sparse index lock poisoned"))?;
        Ok(state.blocks.len() * size_of::<CoarseBlock>()
            + state.publish_bits.len()
            + state.aggregation_tree.len() * size_of::<AggregationSummary>()
            + state.micro_cache.resident_bytes())
    }

    /// Returns the byte allocation of the fixed 64-ary line aggregation tree.
    pub fn aggregation_bytes(&self) -> std::io::Result<usize> {
        self.state.lock().map(|s| s.aggregation_tree.len() * size_of::<AggregationSummary>()).map_err(|_| std::io::Error::other("sparse index lock poisoned"))
    }

    /// Returns the exact total line-break count after every coarse block is published.
    pub fn total_line_breaks(&self) -> Option<u64> {
        let state = self.state.lock().ok()?;
        if state.indexed_prefix_bytes != self.total_bytes {
            return None;
        }
        if self.total_bytes == 0 {
            return Some(0);
        }
        let root_offset = *state.level_offsets.last()?;
        state
            .aggregation_tree
            .get(root_offset)
            .map(|root| root.summary().line_breaks())
    }
}

/// Recomputes each changed 64-ary ancestor from child summaries.
fn update_aggregation(state: &mut IndexState, block_index: usize) {
    let mut child_index = block_index;
    for level in 0..state.level_counts.len() {
        let parent_index = child_index / 64;
        let first_child = parent_index * 64;
        let child_count = if level == 0 {
            state.blocks.len()
        } else {
            state.level_counts[level - 1]
        };
        let mut summary = PieceSummary::empty();
        for child in first_child..(first_child + 64).min(child_count) {
            let child_summary = if level == 0 {
                state.blocks[child].summary()
            } else {
                state.aggregation_tree[state.level_offsets[level - 1] + child].summary()
            };
            summary = summary.combine(child_summary);
        }
        state.aggregation_tree[state.level_offsets[level] + parent_index] =
            AggregationSummary::from_summary(summary);
        child_index = parent_index;
        if state.level_counts[level] == 1 {
            break;
        }
    }
}

/// Reads one bounded coarse block and extends a split UTF-8 scalar by at most three bytes.
fn read_block(
    source: &dyn BackingSource,
    start: u64,
    amount: usize,
    total_bytes: u64,
) -> Result<Vec<u8>, SourceError> {
    let mut bytes = vec![0_u8; amount];
    let mut copied = 0;
    while copied < amount {
        let count = source
            .read_at_with_class(
                start + copied as u64,
                &mut bytes[copied..],
                ReadClass::Background,
            )
            .map_err(|_| SourceError::Io)?;
        if count == 0 {
            return Err(SourceError::Io);
        }
        copied += count;
    }
    if let Err(error) = std::str::from_utf8(&bytes) {
        if error.error_len().is_some() {
            return Err(SourceError::InvalidUtf8);
        }
        let valid = error.valid_up_to();
        let missing = bytes.len() - valid;
        if missing > 3 || start + amount as u64 >= total_bytes {
            return Err(SourceError::InvalidUtf8);
        }
        let extension = (4 - missing).min((total_bytes - start - amount as u64) as usize);
        let old_len = bytes.len();
        bytes.resize(old_len + extension, 0);
        let mut read = 0;
        while read < extension {
            let count = source
                .read_at_with_class(
                    start + amount as u64 + read as u64,
                    &mut bytes[old_len + read..],
                    ReadClass::Background,
                )
                .map_err(|_| SourceError::Io)?;
            if count == 0 {
                return Err(SourceError::InvalidUtf8);
            }
            read += count;
        }
        if std::str::from_utf8(&bytes).is_err() {
            return Err(SourceError::InvalidUtf8);
        }
    }
    Ok(bytes)
}
