// @author kongweiguang

//! Shared virtual row identity and one logical scroll anchor for both diff panes.

use super::model::{DiffLine, DiffRow, DiffSnapshot};
use kpui::layout::{RowSource, VirtualIndex, VirtualIndexError};
use kpui::types::{DocPx, Revision, RowKey};

/// Borrowed pane content for a single shared-index row.
#[derive(Clone, Copy, Debug)]
pub struct AlignedDiffRow<'a> {
    /// Base or index pane line, absent when this row contains a left-pane gap.
    pub left: Option<&'a DiffLine>,
    /// Working-tree pane line, absent when this row contains a right-pane gap.
    pub right: Option<&'a DiffLine>,
    /// Original row kind used for color and intraline styling.
    pub row: &'a DiffRow,
}

/// Row-source adapter whose stable keys are the aligned row indices in a diff snapshot.
#[derive(Debug)]
pub struct SideBySideRowSource<'a> {
    snapshot: &'a DiffSnapshot,
    row_count: u64,
    estimated_height: DocPx,
}

impl<'a> SideBySideRowSource<'a> {
    /// Builds a compact hunk-offset map without copying or expanding diff line text.
    #[must_use]
    pub fn new(snapshot: &'a DiffSnapshot, estimated_height: DocPx) -> Self {
        let row_count = snapshot.aligned_rows().len() as u64;
        Self {
            snapshot,
            row_count,
            estimated_height,
        }
    }

    /// Returns the aligned row at one shared logical index.
    #[must_use]
    pub fn row_at(&self, index: u64) -> Option<AlignedDiffRow<'_>> {
        if index >= self.row_count {
            return None;
        }
        let row = self
            .snapshot
            .aligned_rows()
            .get(usize::try_from(index).ok()?)?;
        let (left, right) = match row {
            DiffRow::Equal(line) => (Some(line), Some(line)),
            DiffRow::Added(line) => (None, Some(line)),
            DiffRow::Removed(line) => (Some(line), None),
            DiffRow::Modified { old, new, .. } => (Some(old), Some(new)),
            DiffRow::Gap => (None, None),
        };
        Some(AlignedDiffRow { left, right, row })
    }

    /// Returns the number of aligned visual rows shared by both panes.
    #[must_use]
    pub const fn aligned_row_count(&self) -> u64 {
        self.row_count
    }
}

impl RowSource for SideBySideRowSource<'_> {
    fn revision(&self) -> Revision {
        Revision(self.snapshot.repository_revision().raw())
    }

    fn row_count(&self) -> u64 {
        self.row_count
    }

    fn key_at(&self, index: u64) -> Option<RowKey> {
        (index < self.row_count)
            .then(|| RowKey::new(index.saturating_add(1)))
            .flatten()
    }

    fn index_of(&self, key: RowKey) -> Option<u64> {
        let index = key.value().checked_sub(1)?;
        (index < self.row_count).then_some(index)
    }

    fn estimated_height(&self) -> DocPx {
        self.estimated_height
    }
}

/// Owns the single `VirtualIndex` and `DocPx` anchor shared by the left and right panes.
#[derive(Debug)]
pub struct SideBySideView<'a> {
    source: SideBySideRowSource<'a>,
    index: VirtualIndex,
    scroll_anchor: DocPx,
}

impl<'a> SideBySideView<'a> {
    /// Creates one virtual index for both panes at the snapshot's repository revision.
    pub fn new(
        snapshot: &'a DiffSnapshot,
        estimated_height: DocPx,
    ) -> Result<Self, VirtualIndexError> {
        let source = SideBySideRowSource::new(snapshot, estimated_height);
        let index =
            VirtualIndex::with_revision(source.row_count(), estimated_height, source.revision())?;
        Ok(Self {
            source,
            index,
            scroll_anchor: DocPx(0.0),
        })
    }

    /// Returns the sole virtual index used by both panes.
    #[must_use]
    pub const fn virtual_index(&self) -> &VirtualIndex {
        &self.index
    }

    /// Returns the sole logical scroll anchor used by both panes.
    #[must_use]
    pub const fn scroll_anchor(&self) -> DocPx {
        self.scroll_anchor
    }

    /// Updates the shared scroll anchor after rejecting non-finite and negative offsets.
    pub fn set_scroll_anchor(&mut self, anchor: DocPx) -> bool {
        if !anchor.0.is_finite() || anchor.0 < 0.0 {
            return false;
        }
        self.scroll_anchor = anchor;
        true
    }

    /// Returns the row source used by both pane renderers.
    #[must_use]
    pub const fn row_source(&self) -> &SideBySideRowSource<'a> {
        &self.source
    }
}
