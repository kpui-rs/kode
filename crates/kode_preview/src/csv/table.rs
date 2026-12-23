// @author kongweiguang

//! Small-table adapter for KPUI's materialized data model.

use std::sync::Arc;

use kpui::data::{ColumnSpec, DataError, DataTableModel, DataTableRow, SortKey};
use kpui::layout::RowSource;
use kpui::types::{DocPx, Px, Revision, RowKey};

use crate::{MAX_CSV_PAGE_ROWS, PreviewError};

use super::{CsvRecord, CsvTableIndex};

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
    /// Uses the stable source index as deterministic sort order.
    fn key(&self) -> RowKey {
        self.key
    }

    /// Provides source order as a predictable sort key for every preview column.
    fn sort_key(&self, _column: u32) -> SortKey<'_> {
        SortKey::Unsigned(self.source_index)
    }
}

/// Materialized KPUI adapter for small CSV/TSV files; large files use `CsvTableIndex` paging.
#[derive(Debug)]
pub struct CsvDataTable {
    index: Arc<CsvTableIndex>,
    model: DataTableModel<CsvRow>,
}

impl CsvDataTable {
    /// Builds a bounded row model and rejects sources beyond one preview page.
    pub fn new(index: Arc<CsvTableIndex>, estimated_height: DocPx) -> Result<Self, PreviewError> {
        let row_capacity =
            usize::try_from(index.row_count()).map_err(|_| PreviewError::CsvTableInvalid)?;
        if row_capacity > MAX_CSV_PAGE_ROWS {
            return Err(PreviewError::CsvPageTooLarge { rows: row_capacity });
        }
        let first_record = index.record(0)?;
        let column_count = first_record.map_or(1, |record| record.cells().len().max(1));
        let mut columns = Vec::new();
        columns
            .try_reserve_exact(column_count)
            .map_err(|_| PreviewError::CsvAllocationFailed)?;
        for column in 0..column_count {
            let id = u32::try_from(column).map_err(|_| PreviewError::CsvTableInvalid)?;
            let spec = ColumnSpec::new(id, Px(160.0), Px(48.0), Px(1200.0))
                .map(|spec| spec.with_title(format!("Column {}", column + 1)))
                .map_err(map_table_error)?;
            columns.push(spec);
        }
        let mut rows = Vec::new();
        rows.try_reserve_exact(row_capacity)
            .map_err(|_| PreviewError::CsvAllocationFailed)?;
        for source_index in 0_u64..index.row_count() {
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

    /// Returns the KPUI table model used by the table widget.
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
            .is_some_and(|record| record.cells().len() != self.model.columns().len())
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

/// Converts a shared data-table construction failure into the preview boundary error.
fn map_table_error(_error: DataError) -> PreviewError {
    PreviewError::CsvTableInvalid
}
