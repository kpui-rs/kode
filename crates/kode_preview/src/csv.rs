// @author kongweiguang

//! Sparse checkpointed indexing and bounded cell extraction for CSV and TSV sources.

use std::sync::Arc;

use kpui::data::{ColumnSpec, DataError, DataTableModel, DataTableRow, SortKey};
use kpui::layout::RowSource;
use kpui::types::{DocPx, Px, Revision, RowKey};

use crate::{CSV_CHECKPOINT_BYTES, CsvQuoteState, PreviewError, scan_csv_record_chunk};

mod parse;

#[cfg(test)]
mod tests;

pub use parse::parse_csv_record;

/// Sparse byte offset and logical row count at a fixed-size scan checkpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CsvCheckpoint {
    byte_offset: usize,
    row_index: u64,
    quote_state: CsvQuoteState,
    record_start_offset: usize,
}

impl CsvCheckpoint {
    /// Returns the checkpoint's byte offset in the original source.
    #[must_use]
    pub const fn byte_offset(self) -> usize {
        self.byte_offset
    }

    /// Returns the byte offset where the current logical record began.
    #[must_use]
    pub const fn record_start_offset(self) -> usize {
        self.record_start_offset
    }

    /// Returns the number of complete records before this byte offset.
    #[must_use]
    pub const fn row_index(self) -> u64 {
        self.row_index
    }

    /// Returns the exact scanner state at this byte offset.
    #[must_use]
    pub const fn quote_state(self) -> CsvQuoteState {
        self.quote_state
    }
}

/// One bounded parsed logical record with its zero-based source row index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CsvRecord {
    row_index: u64,
    cells: Vec<String>,
}

impl CsvRecord {
    /// Returns the zero-based logical source row.
    #[must_use]
    pub const fn row_index(&self) -> u64 {
        self.row_index
    }

    /// Returns decoded cells in source column order.
    #[must_use]
    pub fn cells(&self) -> &[String] {
        &self.cells
    }
}

/// Immutable byte source with one quote-state checkpoint per 64 KiB window.
#[derive(Clone, Debug)]
pub struct CsvTableIndex {
    bytes: Arc<[u8]>,
    delimiter: u8,
    checkpoints: Vec<CsvCheckpoint>,
    row_count: u64,
}

impl CsvTableIndex {
    /// Indexes an owned or shared CSV/TSV byte source without storing every record offset.
    pub fn new(bytes: impl Into<Arc<[u8]>>, delimiter: u8) -> Result<Self, PreviewError> {
        if delimiter != b',' && delimiter != b'\t' {
            return Err(PreviewError::InvalidCsvRecord);
        }
        let bytes = bytes.into();
        let (checkpoints, row_count) = build_checkpoints(&bytes)?;
        Ok(Self {
            bytes,
            delimiter,
            checkpoints,
            row_count,
        })
    }

    /// Returns the number of logical records, excluding a nonexistent trailing empty record.
    #[must_use]
    pub const fn row_count(&self) -> u64 {
        self.row_count
    }

    /// Returns the sparse checkpoint table.
    #[must_use]
    pub fn checkpoints(&self) -> &[CsvCheckpoint] {
        &self.checkpoints
    }

    /// Returns the original immutable byte source.
    #[must_use]
    pub fn source(&self) -> &[u8] {
        &self.bytes
    }

    /// Iterates records in source order with one bounded parse allocation per cell.
    #[must_use]
    pub fn records(&self) -> CsvRecordIter<'_> {
        CsvRecordIter {
            bytes: &self.bytes,
            delimiter: self.delimiter,
            row_count: self.row_count,
            cursor: 0,
            row_index: 0,
        }
    }

    /// Parses one requested row after resuming from the nearest safe sparse checkpoint.
    pub fn record(&self, row_index: u64) -> Result<Option<CsvRecord>, PreviewError> {
        if row_index >= self.row_count {
            return Ok(None);
        }
        let Some((start, end)) = self.record_bounds(row_index) else {
            return Err(PreviewError::InvalidCsvRecord);
        };
        let cells = parse_csv_record(
            self.bytes.get(start..end).unwrap_or_default(),
            self.delimiter,
        )?;
        Ok(Some(CsvRecord { row_index, cells }))
    }

    /// Finds one record range by resuming the quote state and row count at a nearby checkpoint.
    fn record_bounds(&self, target_row: u64) -> Option<(usize, usize)> {
        let mut checkpoint_index = self
            .checkpoints
            .partition_point(|checkpoint| checkpoint.row_index <= target_row)
            .checked_sub(1)?;
        while let Some(checkpoint) = self.checkpoints.get(checkpoint_index).copied() {
            if checkpoint.row_index != target_row
                || matches!(
                    checkpoint.quote_state,
                    CsvQuoteState::OutsideQuotes | CsvQuoteState::PendingCr
                )
            {
                break;
            }
            checkpoint_index = checkpoint_index.checked_sub(1)?;
        }
        let checkpoint = self.checkpoints.get(checkpoint_index).copied()?;
        let mut cursor = checkpoint.byte_offset;
        let mut row = checkpoint.row_index;
        let mut state = checkpoint.quote_state;
        if checkpoint.row_index == target_row {
            cursor = checkpoint.record_start_offset;
            if checkpoint.quote_state == CsvQuoteState::PendingCr
                && self.bytes.get(cursor) == Some(&b'\n')
            {
                cursor = cursor.checked_add(1)?;
            }
            row = target_row;
            state = CsvQuoteState::OutsideQuotes;
        }
        if state == CsvQuoteState::PendingCr {
            if self.bytes.get(cursor) == Some(&b'\n') {
                cursor = cursor.checked_add(1)?;
            }
            state = CsvQuoteState::OutsideQuotes;
        }
        while row < target_row {
            let scan = scan_csv_record_chunk(&self.bytes, cursor, state);
            if !scan.record_complete {
                return None;
            }
            row = row.checked_add(1)?;
            cursor = scan.next_offset;
            state = scan.quote_state;
            if state == CsvQuoteState::PendingCr {
                if self.bytes.get(cursor) == Some(&b'\n') {
                    cursor = cursor.checked_add(1)?;
                }
                state = CsvQuoteState::OutsideQuotes;
            }
        }
        if state != CsvQuoteState::OutsideQuotes {
            return None;
        }
        let scan = scan_csv_record_chunk(&self.bytes, cursor, state);
        let end = if scan.record_complete {
            if scan.quote_state == CsvQuoteState::PendingCr
                && self.bytes.get(scan.next_offset) == Some(&b'\n')
            {
                scan.next_offset.checked_add(1)?
            } else {
                scan.next_offset
            }
        } else {
            self.bytes.len()
        };
        Some((cursor, end))
    }
}

impl RowSource for CsvTableIndex {
    /// Returns the source's fixed revision; rebuild the index to publish new bytes.
    fn revision(&self) -> Revision {
        Revision::ZERO
    }

    /// Returns the number of indexed records.
    fn row_count(&self) -> u64 {
        self.row_count
    }

    /// Returns a stable nonzero key for a zero-based row index.
    fn key_at(&self, index: u64) -> Option<RowKey> {
        (index < self.row_count)
            .then(|| RowKey::new(index.saturating_add(1)))
            .flatten()
    }

    /// Maps a row key back to its zero-based source row.
    fn index_of(&self, key: RowKey) -> Option<u64> {
        let index = key.value().checked_sub(1)?;
        (index < self.row_count).then_some(index)
    }

    /// Returns a fixed logical estimate suitable for a virtualized table.
    fn estimated_height(&self) -> DocPx {
        DocPx(22.0)
    }
}

/// Forward iterator over every logical record in one immutable CSV or TSV source.
#[derive(Debug)]
pub struct CsvRecordIter<'a> {
    bytes: &'a [u8],
    delimiter: u8,
    row_count: u64,
    cursor: usize,
    row_index: u64,
}

impl Iterator for CsvRecordIter<'_> {
    type Item = Result<CsvRecord, PreviewError>;

    /// Parses the next record without rescanning earlier sparse windows.
    fn next(&mut self) -> Option<Self::Item> {
        if self.row_index >= self.row_count {
            return None;
        }
        let start = self.cursor;
        let scan = scan_csv_record_chunk(self.bytes, start, CsvQuoteState::OutsideQuotes);
        let end = if scan.record_complete {
            if scan.quote_state == CsvQuoteState::PendingCr
                && self.bytes.get(scan.next_offset) == Some(&b'\n')
            {
                scan.next_offset.saturating_add(1)
            } else {
                scan.next_offset
            }
        } else {
            self.bytes.len()
        };
        self.cursor = end;
        let row_index = self.row_index;
        self.row_index = self.row_index.saturating_add(1);
        Some(
            parse_csv_record(
                self.bytes.get(start..end).unwrap_or_default(),
                self.delimiter,
            )
            .map(|cells| CsvRecord { row_index, cells }),
        )
    }
}

/// Stable row handle stored by the shared KPUI table model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CsvRow {
    key: RowKey,
    source_index: u64,
}

impl CsvRow {
    /// Returns the original zero-based CSV row index.
    #[must_use]
    pub const fn source_index(self) -> u64 {
        self.source_index
    }
}

impl DataTableRow for CsvRow {
    /// Returns the persistent row identity.
    fn key(&self) -> RowKey {
        self.key
    }

    /// Provides source order as the deterministic sort key for every preview column.
    fn sort_key(&self, _column: u32) -> SortKey<'_> {
        SortKey::Unsigned(self.source_index)
    }
}

/// Adapter combining the sparse byte index with KPUI's virtualized data-table model.
#[derive(Debug)]
pub struct CsvDataTable {
    index: Arc<CsvTableIndex>,
    model: DataTableModel<CsvRow>,
}

impl CsvDataTable {
    /// Builds stable row identities and column metadata while retaining sparse source indexing.
    pub fn new(index: Arc<CsvTableIndex>, estimated_height: DocPx) -> Result<Self, PreviewError> {
        let first_record = index.record(0)?;
        let column_count = first_record.map_or(1, |record| record.cells.len().max(1));
        let columns = (0..column_count)
            .map(|column| {
                let id = u32::try_from(column).map_err(|_| PreviewError::CsvTableInvalid)?;
                ColumnSpec::new(id, Px(160.0), Px(48.0), Px(1200.0))
                    .map(|spec| spec.with_title(format!("Column {}", column + 1)))
                    .map_err(map_table_error)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let row_capacity =
            usize::try_from(index.row_count()).map_err(|_| PreviewError::CsvTableInvalid)?;
        let mut rows = Vec::with_capacity(row_capacity);
        for source_index in 0..index.row_count() {
            let key_value = source_index
                .checked_add(1)
                .ok_or(PreviewError::CsvTableInvalid)?;
            let key = RowKey::new(key_value).ok_or(PreviewError::CsvTableInvalid)?;
            rows.push(CsvRow { key, source_index });
        }
        let model = DataTableModel::new(rows, columns, estimated_height, Px(0.0))
            .map_err(map_table_error)?;
        Ok(Self { index, model })
    }

    /// Returns the KPUI table model used by the table widget and its virtual index.
    #[must_use]
    pub const fn model(&self) -> &DataTableModel<CsvRow> {
        &self.model
    }

    /// Parses one row using its original source index after display-order lookup.
    pub fn record_at(&self, display_index: u64) -> Result<Option<CsvRecord>, PreviewError> {
        let Some(row) = self.model.row_at(display_index) else {
            return Ok(None);
        };
        let record = self.index.record(row.source_index)?;
        if record
            .as_ref()
            .is_some_and(|record| record.cells.len() != self.model.columns().len())
        {
            return Err(PreviewError::InvalidCsvRecord);
        }
        Ok(record)
    }

    /// Returns the sparse source index shared with the table adapter.
    #[must_use]
    pub fn index(&self) -> &Arc<CsvTableIndex> {
        &self.index
    }
}

impl RowSource for CsvDataTable {
    /// Returns the model's current display-order revision.
    fn revision(&self) -> Revision {
        self.model.revision()
    }

    /// Returns the model row count.
    fn row_count(&self) -> u64 {
        self.model.row_count()
    }

    /// Resolves the persistent row key at a display position.
    fn key_at(&self, index: u64) -> Option<RowKey> {
        self.model.key_at(index)
    }

    /// Resolves a key to its current display position.
    fn index_of(&self, key: RowKey) -> Option<u64> {
        self.model.index_of(key)
    }

    /// Returns the estimated logical row height.
    fn estimated_height(&self) -> DocPx {
        self.model.estimated_height()
    }
}

/// Builds one checkpoint at each 64 KiB boundary while carrying exact scanner state.
fn build_checkpoints(bytes: &[u8]) -> Result<(Vec<CsvCheckpoint>, u64), PreviewError> {
    let mut checkpoints = vec![CsvCheckpoint {
        byte_offset: 0,
        row_index: 0,
        quote_state: CsvQuoteState::OutsideQuotes,
        record_start_offset: 0,
    }];
    let mut cursor = 0_usize;
    let mut record_start = 0_usize;
    let mut rows = 0_u64;
    let mut state = CsvQuoteState::OutsideQuotes;
    let mut last_record_end = 0_usize;
    while cursor < bytes.len() {
        let window_end = cursor.saturating_add(CSV_CHECKPOINT_BYTES).min(bytes.len());
        while cursor < window_end {
            let previous_state = state;
            let previous_cursor = cursor;
            let scan =
                scan_csv_record_chunk(bytes.get(..window_end).unwrap_or_default(), cursor, state);
            if scan.record_complete {
                rows = rows.checked_add(1).ok_or(PreviewError::CsvTableInvalid)?;
                cursor = scan.next_offset;
                state = scan.quote_state;
                record_start = cursor;
                last_record_end = cursor;
            } else {
                if previous_state == CsvQuoteState::PendingCr
                    && bytes.get(previous_cursor) == Some(&b'\n')
                {
                    last_record_end = previous_cursor.saturating_add(1);
                    record_start = last_record_end;
                }
                cursor = window_end;
                state = scan.quote_state;
            }
        }
        checkpoints.push(CsvCheckpoint {
            byte_offset: window_end,
            row_index: rows,
            quote_state: state,
            record_start_offset: record_start,
        });
    }
    if last_record_end < bytes.len() {
        rows = rows.checked_add(1).ok_or(PreviewError::CsvTableInvalid)?;
    }
    Ok((checkpoints, rows))
}

/// Converts a shared data-table construction failure into the preview boundary error.
fn map_table_error(_error: DataError) -> PreviewError {
    PreviewError::CsvTableInvalid
}
