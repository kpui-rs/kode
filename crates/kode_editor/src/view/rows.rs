// @author kongweiguang

//! Sparse fold and shaped soft-wrap projection with persistent logical row keys.

use super::EditorDocument;
use super::row_keys::{RowKeyRegistry, SharedRowKeyRegistry, lock_registry};
use crate::FoldingMap;
use kpui::prelude::RowSource;
use kpui::types::{DocPx, Revision, RowKey};
use std::fmt;
use std::sync::{Arc, Mutex};

const INITIAL_MEASURE_LINES: u64 = 256;
const MAX_MEASURED_WRAP_LINES: usize = 512;
const MAX_WRAP_INDEX_BYTES: usize = 256 * 1024;
const MAX_BREAKS_PER_LINE: usize = 16 * 1024;

/// One visual row's physical source line and wrap segment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VisualPosition {
    /// Zero-based physical source line.
    pub physical_line: u64,
    /// Zero-based soft-wrap segment within that physical line.
    pub wrap_segment: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MeasuredWrap {
    physical_line: u64,
    wraps: u64,
    byte_breaks: Vec<u64>,
    expanded_start: u64,
    expanded_end: u64,
    prefix_extra: u64,
}

/// Fold and sparse measured-wrap projection used by the virtual row index and viewport emitter.
#[derive(Clone)]
pub struct VisualProjection {
    line_count: u64,
    folding: FoldingMap,
    wrap_mode: super::WrapMode,
    measured: Vec<MeasuredWrap>,
    row_count: u64,
    row_keys: SharedRowKeyRegistry,
}

impl fmt::Debug for VisualProjection {
    /// Reports bounded projection counters without locking mutable row identities.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VisualProjection")
            .field("line_count", &self.line_count)
            .field("row_count", &self.row_count)
            .field("wrap_mode", &self.wrap_mode)
            .field("measured_lines", &self.measured.len())
            .finish()
    }
}

impl PartialEq for VisualProjection {
    /// Compares projection meaning and measured geometry while ignoring generated row handles.
    fn eq(&self, other: &Self) -> bool {
        self.line_count == other.line_count
            && self.folding == other.folding
            && self.wrap_mode == other.wrap_mode
            && self.measured == other.measured
            && self.row_count == other.row_count
    }
}

impl VisualProjection {
    /// Creates a hard-nowrap projection without per-line layout records.
    pub fn hard(folding: FoldingMap) -> Self {
        let line_count = folding.physical_line_count();
        let row_count = folding.display_row_count();
        Self {
            line_count,
            folding,
            wrap_mode: super::WrapMode::HardNoWrap,
            measured: Vec::new(),
            row_count,
            row_keys: Arc::new(Mutex::new(RowKeyRegistry::new())),
        }
    }

    /// Measures only the initial viewport neighborhood instead of building a document-sized prefix array.
    pub fn soft(
        document: &EditorDocument,
        folding: FoldingMap,
        viewport_width_px: f32,
        column_width_px: f32,
    ) -> Result<Self, crate::ViewError> {
        let line_count = document.line_count();
        let mut projection = Self {
            line_count,
            folding,
            wrap_mode: super::WrapMode::SoftWrap {
                viewport_width_px,
                column_width_px,
            },
            measured: Vec::new(),
            row_count: 0,
            row_keys: Arc::new(Mutex::new(RowKeyRegistry::new())),
        };
        projection.rebuild_wrap_index();
        projection.measure_lines(document, 0..line_count.min(INITIAL_MEASURE_LINES))?;
        Ok(projection)
    }

    /// Returns the physical line count represented by this projection.
    #[must_use]
    pub const fn line_count(&self) -> u64 {
        self.line_count
    }

    /// Returns the current projected visual row count, including measured sparse wraps.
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
    pub const fn wrap_mode(&self) -> super::WrapMode {
        self.wrap_mode
    }

    /// Resolves a visual row using only the bounded sparse measured-wrap set.
    #[must_use]
    pub fn position(&self, visual_row: u64) -> Option<VisualPosition> {
        if visual_row >= self.row_count {
            return None;
        }
        let checkpoint = self
            .measured
            .partition_point(|record| record.expanded_end <= visual_row);
        if let Some(record) = self.measured.get(checkpoint)
            && visual_row >= record.expanded_start
        {
            return Some(VisualPosition {
                physical_line: record.physical_line,
                wrap_segment: visual_row - record.expanded_start,
            });
        }
        let extra = checkpoint
            .checked_sub(1)
            .and_then(|index| self.measured.get(index))
            .map_or(0, |record| record.prefix_extra);
        self.folding
            .physical_line(visual_row.saturating_sub(extra))
            .map(|physical_line| VisualPosition {
                physical_line,
                wrap_segment: 0,
            })
    }

    /// Maps a physical line to its first visual row, returning `None` for folded lines.
    #[must_use]
    pub fn first_row_for_line(&self, physical_line: u64) -> Option<u64> {
        if physical_line >= self.line_count {
            return None;
        }
        let base = self.folding.display_row(physical_line)?;
        if let Ok(index) = self
            .measured
            .binary_search_by_key(&physical_line, |record| record.physical_line)
        {
            return self.measured.get(index).map(|record| record.expanded_start);
        }
        let previous = self
            .measured
            .partition_point(|record| record.physical_line < physical_line);
        let extra = previous
            .checked_sub(1)
            .and_then(|index| self.measured.get(index))
            .map_or(0, |record| record.prefix_extra);
        Some(base.saturating_add(extra))
    }

    /// Resolves a byte column through shaped clusters and returns its visual row and in-row cell column.
    pub(super) fn row_for_document_column(
        &self,
        document: &EditorDocument,
        physical_line: u64,
        byte_column: u64,
        forward: bool,
    ) -> Option<(u64, u64)> {
        let first = self.first_row_for_line(physical_line)?;
        match self.wrap_mode.columns_and_width() {
            Some((columns, _)) => self.row_for_wrapped_column(
                document,
                physical_line,
                byte_column,
                forward,
                first,
                u64::from(columns),
            ),
            None => {
                let column =
                    super::geometry::display_column_at_byte(document, physical_line, byte_column)?;
                Some((first, column))
            }
        }
    }

    /// Resolves a byte column within a soft-wrapped line using measured sparse breaks.
    fn row_for_wrapped_column(
        &self,
        document: &EditorDocument,
        physical_line: u64,
        byte_column: u64,
        forward: bool,
        first_row: u64,
        columns: u64,
    ) -> Option<(u64, u64)> {
        let record = self
            .measured
            .binary_search_by_key(&physical_line, |record| record.physical_line)
            .ok()
            .and_then(|index| self.measured.get(index));
        let Some(record) = record else {
            let column =
                super::geometry::display_column_at_byte(document, physical_line, byte_column)?;
            return Some((first_row, column.min(columns.saturating_sub(1))));
        };
        let segment = record
            .byte_breaks
            .partition_point(|boundary| *boundary <= byte_column) as u64;
        let segment_start = if segment == 0 {
            0
        } else {
            record
                .byte_breaks
                .get(segment as usize - 1)
                .copied()
                .unwrap_or(0)
        };
        let local_in_segment = byte_column.saturating_sub(segment_start);
        let window = document
            .read_line_window(physical_line, segment_start, crate::MAX_LINE_SLICE_BYTES)
            .ok()?;
        let geometry = super::geometry::LineGeometry::new(window.text(), 0);
        let local_byte = usize::try_from(local_in_segment)
            .ok()?
            .min(geometry.text_len());
        let in_row = geometry.column_at_byte(local_byte, forward);
        Some((
            first_row.saturating_add(segment),
            in_row.min(columns.saturating_sub(1)),
        ))
    }

    /// Keeps the prior wrapped-row handle registry when a projection is rebuilt for a revision or fold change.
    pub(super) fn adopt_row_keys(&mut self, previous: &Self) {
        self.row_keys = Arc::clone(&previous.row_keys);
    }

    /// Applies a verified line splice to every sparse logical row identity.
    pub(super) fn apply_line_splice(&self, old_start: u64, old_end: u64, inserted_lines: u64) {
        lock_registry(&self.row_keys).apply_splice(old_start, old_end, inserted_lines);
    }

    /// Reconciles tracked line identities against current line fingerprints after a revision without splice metadata.
    pub(super) fn reconcile_row_keys(&self, document: &EditorDocument, old_line_count: u64) {
        lock_registry(&self.row_keys).reconcile_document(
            old_line_count,
            document.line_count(),
            |line| document.line_fingerprint(line).ok(),
        );
    }

    /// Returns the byte start of one wrap segment from its measured sparse geometry.
    pub(super) fn wrap_start_byte(&self, physical_line: u64, wrap_segment: u64) -> u64 {
        self.measured
            .binary_search_by_key(&physical_line, |record| record.physical_line)
            .ok()
            .and_then(|index| self.measured.get(index))
            .and_then(|record| {
                wrap_segment
                    .checked_sub(1)
                    .and_then(|index| usize::try_from(index).ok())
                    .and_then(|index| record.byte_breaks.get(index).copied())
            })
            .unwrap_or(0)
    }

    /// Creates the original framework adapter without a document fingerprint provider.
    #[must_use]
    pub fn row_source(&self, revision: Revision, estimated_height: DocPx) -> VisualRowSource<'_> {
        VisualRowSource {
            projection: self,
            document: None,
            revision,
            estimated_height,
        }
    }

    /// Creates a framework row adapter that can fingerprint only keyed logical lines.
    #[must_use]
    pub fn row_source_for_document<'a>(
        &'a self,
        document: &'a EditorDocument,
        revision: Revision,
        estimated_height: DocPx,
    ) -> VisualRowSource<'a> {
        VisualRowSource {
            projection: self,
            document: Some(document),
            revision,
            estimated_height,
        }
    }

    /// Measures a bounded physical-line interval and updates the sparse wrap index.
    pub(super) fn measure_lines(
        &mut self,
        document: &EditorDocument,
        lines: std::ops::Range<u64>,
    ) -> Result<(), crate::ViewError> {
        let Some((columns, column_width)) = self.wrap_mode.columns_and_width() else {
            return Ok(());
        };
        for line in lines.start.min(self.line_count)..lines.end.min(self.line_count) {
            if self.folding.display_row(line).is_none() {
                continue;
            }
            let measured = measure_line(document, line, u64::from(columns), column_width)?;
            if let Some(existing) = self
                .measured
                .iter_mut()
                .find(|record| record.physical_line == line)
            {
                *existing = measured;
            } else {
                self.measured.push(measured);
            }
            self.measured.sort_by_key(|record| record.physical_line);
            self.enforce_wrap_budget();
            self.rebuild_wrap_index();
        }
        Ok(())
    }

    fn key_for_position(&self, position: VisualPosition, signature: Option<u64>) -> Option<RowKey> {
        lock_registry(&self.row_keys).key_for(
            position.physical_line,
            position.wrap_segment,
            signature,
        )
    }

    fn index_for_key(&self, key: RowKey) -> Option<u64> {
        let (line, segment) = lock_registry(&self.row_keys).position_for(key)?;
        let first = self.first_row_for_line(line)?;
        let row = first.checked_add(segment)?;
        (row < self.row_count
            && self.position(row).is_some_and(|position| {
                position.physical_line == line && position.wrap_segment == segment
            }))
        .then_some(row)
    }

    fn rebuild_wrap_index(&mut self) {
        self.measured
            .retain(|record| self.folding.display_row(record.physical_line).is_some());
        let mut extra = 0_u64;
        for record in &mut self.measured {
            let base = self
                .folding
                .display_row(record.physical_line)
                .unwrap_or_default();
            record.expanded_start = base.saturating_add(extra);
            record.expanded_end = record.expanded_start.saturating_add(record.wraps.max(1));
            extra = extra.saturating_add(record.wraps.saturating_sub(1));
            record.prefix_extra = extra;
        }
        self.row_count = self.folding.display_row_count().saturating_add(extra);
    }

    fn enforce_wrap_budget(&mut self) {
        while self.measured.len() > MAX_MEASURED_WRAP_LINES
            || self.wrap_index_bytes() > MAX_WRAP_INDEX_BYTES
        {
            if self.measured.len() <= 1 {
                self.measured.clear();
                break;
            }
            self.measured.remove(0);
        }
    }

    fn wrap_index_bytes(&self) -> usize {
        self.measured
            .capacity()
            .saturating_mul(size_of::<MeasuredWrap>())
            .saturating_add(
                self.measured
                    .iter()
                    .map(|record| {
                        record
                            .byte_breaks
                            .capacity()
                            .saturating_mul(size_of::<u64>())
                    })
                    .sum::<usize>(),
            )
    }
}

/// Framework adapter that exposes folded and sparsely wrapped visual rows without row widgets.
#[derive(Clone, Copy, Debug)]
pub struct VisualRowSource<'a> {
    projection: &'a VisualProjection,
    document: Option<&'a EditorDocument>,
    revision: Revision,
    estimated_height: DocPx,
}

impl RowSource for VisualRowSource<'_> {
    fn revision(&self) -> Revision {
        self.revision
    }

    fn row_count(&self) -> u64 {
        self.projection.row_count()
    }

    fn key_at(&self, index: u64) -> Option<RowKey> {
        let position = self.projection.position(index)?;
        let signature = self.document.and_then(|document| {
            if lock_registry(&self.projection.row_keys).has_signature(position.physical_line) {
                None
            } else {
                document.line_fingerprint(position.physical_line).ok()
            }
        });
        self.projection.key_for_position(position, signature)
    }

    fn index_of(&self, key: RowKey) -> Option<u64> {
        self.projection.index_for_key(key)
    }

    fn estimated_height(&self) -> DocPx {
        self.estimated_height
    }
}

/// Measures one logical line with bounded source windows and records only sparse wrap boundaries.
fn measure_line(
    document: &EditorDocument,
    physical_line: u64,
    columns: u64,
    column_width: f32,
) -> Result<MeasuredWrap, crate::ViewError> {
    let (start, end) = document.line_range(physical_line)?;
    let line_len = end.0.saturating_sub(start.0);
    let mut offset = 0_u64;
    let mut display_column = 0_u64;
    let mut row_fill = 0_u64;
    let mut byte_breaks = Vec::new();
    let mut wrap_count = 0_u64;
    while offset < line_len {
        let window =
            document.read_line_window(physical_line, offset, crate::MAX_LINE_SLICE_BYTES)?;
        if window.text().is_empty() {
            break;
        }
        let local_base = window.base().0.saturating_sub(start.0);
        let geometry = super::geometry::LineGeometry::new(window.text(), display_column);
        let (breaks, final_fill) = geometry.wrap_breaks_after(columns, row_fill);
        wrap_count = wrap_count.saturating_add(breaks.len() as u64);
        for boundary in breaks {
            if byte_breaks.len() < MAX_BREAKS_PER_LINE {
                byte_breaks.push(local_base.saturating_add(boundary));
            }
        }
        display_column = geometry.end_column();
        row_fill = final_fill;
        offset = local_base.saturating_add(window.text().len() as u64);
    }
    let wraps = wrap_count.saturating_add(1).max(1);
    let _ = column_width;
    Ok(MeasuredWrap {
        physical_line,
        wraps,
        byte_breaks,
        expanded_start: 0,
        expanded_end: 0,
        prefix_extra: 0,
    })
}
