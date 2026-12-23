// @author kongweiguang

//! Compact physical-line to visual-row projection and the framework `RowSource` adapter.

use super::{EditorDocument, WrapMode};
use crate::FoldingMap;
use kpui::layout::RowSource;
use kpui::types::{DocPx, Revision, RowKey};

/// One visual row's physical source line and wrap segment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VisualPosition {
    /// Zero-based physical source line.
    pub physical_line: u64,
    /// Zero-based soft-wrap segment within that physical line.
    pub wrap_segment: u64,
}

/// Fold and wrap projection used to build the virtual row index and emit visible rows.
#[derive(Clone, Debug, PartialEq)]
pub struct VisualProjection {
    line_count: u64,
    folding: FoldingMap,
    wrap_mode: WrapMode,
    soft_prefix: Option<Vec<u64>>,
    row_count: u64,
}

impl VisualProjection {
    /// Creates a hard-nowrap projection without per-line layout records.
    pub fn hard(folding: FoldingMap) -> Self {
        let line_count = folding.physical_line_count();
        let row_count = folding.display_row_count();
        Self {
            line_count,
            folding,
            wrap_mode: WrapMode::HardNoWrap,
            soft_prefix: None,
            row_count,
        }
    }

    /// Builds viewport-width soft-wrap counts from bounded line ranges before replacing the virtual index.
    pub fn soft(
        document: &EditorDocument,
        folding: FoldingMap,
        viewport_width_px: f32,
        column_width_px: f32,
    ) -> Result<Self, crate::ViewError> {
        let columns = wrap_columns(viewport_width_px, column_width_px);
        let line_count = document.line_count();
        let capacity =
            usize::try_from(line_count).map_err(|_| crate::ViewError::RowCountOverflow)?;
        let mut prefix = Vec::with_capacity(capacity.saturating_add(1));
        prefix.push(0_u64);
        let mut total = 0_u64;
        for line in 0..line_count {
            let wraps = if folding.display_row(line).is_some() {
                let (start, end) = document.line_range(line)?;
                (end.0.saturating_sub(start.0).div_ceil(u64::from(columns))).max(1)
            } else {
                0
            };
            total = total
                .checked_add(wraps)
                .ok_or(crate::ViewError::RowCountOverflow)?;
            prefix.push(total);
        }
        Ok(Self {
            line_count,
            folding,
            wrap_mode: WrapMode::SoftWrap {
                viewport_width_px,
                column_width_px,
            },
            soft_prefix: Some(prefix),
            row_count: total,
        })
    }

    /// Returns the physical line count represented by this projection.
    #[must_use]
    pub const fn line_count(&self) -> u64 {
        self.line_count
    }

    /// Returns the number of projected visual rows.
    #[must_use]
    pub const fn row_count(&self) -> u64 {
        self.row_count
    }

    /// Returns the fold map used to omit collapsed interiors.
    #[must_use]
    pub const fn folding(&self) -> &FoldingMap {
        &self.folding
    }

    /// Returns the selected wrap policy.
    #[must_use]
    pub const fn wrap_mode(&self) -> WrapMode {
        self.wrap_mode
    }

    /// Resolves a visual row using logarithmic prefix lookup.
    #[must_use]
    pub fn position(&self, visual_row: u64) -> Option<VisualPosition> {
        if visual_row >= self.row_count {
            return None;
        }
        let Some(prefix) = &self.soft_prefix else {
            return self
                .folding
                .physical_line(visual_row)
                .map(|physical_line| VisualPosition {
                    physical_line,
                    wrap_segment: 0,
                });
        };
        let physical = prefix
            .partition_point(|value| *value <= visual_row)
            .checked_sub(1)?;
        let start = *prefix.get(physical)?;
        Some(VisualPosition {
            physical_line: physical as u64,
            wrap_segment: visual_row - start,
        })
    }

    /// Maps a physical line to the first visual row, returning `None` for folded lines.
    #[must_use]
    pub fn first_row_for_line(&self, physical_line: u64) -> Option<u64> {
        if physical_line >= self.line_count {
            return None;
        }
        if let Some(prefix) = &self.soft_prefix {
            let index = usize::try_from(physical_line).ok()?;
            return (prefix.get(index + 1)? > prefix.get(index)?).then(|| prefix[index]);
        }
        self.folding.display_row(physical_line)
    }

    /// Resolves a byte column to the corresponding visual row and in-row byte column.
    #[must_use]
    pub fn row_for_column(&self, physical_line: u64, byte_column: u64) -> Option<(u64, u64)> {
        let first = self.first_row_for_line(physical_line)?;
        let Some(columns) = self.wrap_mode.columns() else {
            return Some((first, byte_column));
        };
        let segment = byte_column / u64::from(columns);
        Some((
            first.saturating_add(segment),
            byte_column % u64::from(columns),
        ))
    }

    /// Creates a framework row adapter tied to this projection and document revision.
    #[must_use]
    pub fn row_source(&self, revision: Revision, estimated_height: DocPx) -> VisualRowSource<'_> {
        VisualRowSource {
            projection: self,
            revision,
            estimated_height,
        }
    }
}

/// Framework adapter that exposes folded and wrapped visual rows without materializing row widgets.
#[derive(Clone, Copy, Debug)]
pub struct VisualRowSource<'a> {
    projection: &'a VisualProjection,
    revision: Revision,
    estimated_height: DocPx,
}

impl RowSource for VisualRowSource<'_> {
    /// Returns the document revision represented by this projected row set.
    fn revision(&self) -> Revision {
        self.revision
    }

    /// Returns the number of visible folded and wrapped rows.
    fn row_count(&self) -> u64 {
        self.projection.row_count()
    }

    /// Derives a nonzero row handle for the current visual coordinate.
    fn key_at(&self, index: u64) -> Option<RowKey> {
        (index < self.projection.row_count())
            .then(|| RowKey::new(index.saturating_add(1)))
            .flatten()
    }

    /// Resolves a row handle created by this adapter to its current visual coordinate.
    fn index_of(&self, key: RowKey) -> Option<u64> {
        let index = key.value().checked_sub(1)?;
        (index < self.projection.row_count()).then_some(index)
    }

    /// Returns the stable estimated line height used to seed `VirtualIndex`.
    fn estimated_height(&self) -> DocPx {
        self.estimated_height
    }
}

/// Converts finite viewport and glyph widths to at least one byte column per visual row.
fn wrap_columns(viewport_width_px: f32, column_width_px: f32) -> u32 {
    if !viewport_width_px.is_finite() || !column_width_px.is_finite() || column_width_px <= 0.0 {
        return 1;
    }
    (viewport_width_px / column_width_px)
        .floor()
        .clamp(1.0, u32::MAX as f32) as u32
}
