// @author kongweiguang

//! Sparse checkpoints and bounded record lookup for large delimited files.

mod iter;

pub use iter::CsvRecordIter;

use std::fs::File;
use std::io::{Read, Seek};
use std::mem::size_of;
use std::sync::Arc;

use kpui::layout::RowSource;
use kpui::types::{DocPx, Revision, RowKey};

use crate::{
    CSV_CHECKPOINT_BYTES, CsvQuoteState, MAX_CSV_PAGE_BYTES, MAX_CSV_RECORD_BYTES, PreviewError,
};

use super::source::{CsvReaderSource, CsvSource, MemoryCsvSource};

/// Sparse byte offset and logical row count at a 64 KiB scan checkpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CsvCheckpoint {
    byte_offset: u64,
    row_index: u64,
    quote_state: CsvQuoteState,
    record_start_offset: u64,
}

impl CsvCheckpoint {
    /// Returns the checkpoint's 64-bit byte offset in the original source.
    #[must_use]
    pub const fn byte_offset(self) -> u64 {
        self.byte_offset
    }

    /// Returns the 64-bit byte offset where its current logical record began.
    #[must_use]
    pub const fn record_start_offset(self) -> u64 {
        self.record_start_offset
    }

    /// Returns the number of complete records before this scan position.
    #[must_use]
    pub const fn row_index(self) -> u64 {
        self.row_index
    }

    /// Returns the exact four-state scanner state at this scan position.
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

    /// Estimates retained field buffers and vector metadata for one bounded page.
    fn retained_bytes(&self) -> usize {
        let vector_bytes = self.cells.capacity().saturating_mul(size_of::<String>());
        self.cells.iter().fold(vector_bytes, |total, cell| {
            total.saturating_add(cell.capacity())
        })
    }
}

/// Sparse, streaming index over an immutable CSV or TSV byte source.
#[derive(Clone, Debug)]
pub struct CsvTableIndex {
    source: Arc<dyn CsvSource>,
    memory_source: Option<Arc<[u8]>>,
    source_len: u64,
    delimiter: u8,
    checkpoints: Vec<CsvCheckpoint>,
    row_count: u64,
}

impl CsvTableIndex {
    /// Wraps an in-memory byte allocation for compatibility with small callers.
    pub fn new(bytes: impl Into<Arc<[u8]>>, delimiter: u8) -> Result<Self, PreviewError> {
        let bytes = bytes.into();
        let source = Arc::new(MemoryCsvSource::new(bytes.clone()));
        Self::build(source, Some(bytes), delimiter)
    }

    /// Builds an index directly over a shared source without loading its file contents.
    pub fn from_source(source: Arc<dyn CsvSource>, delimiter: u8) -> Result<Self, PreviewError> {
        Self::build(source, None, delimiter)
    }

    /// Builds an index over any seekable reader using bounded positional reads.
    pub fn from_reader<R: Read + Seek + Send + 'static>(
        reader: R,
        delimiter: u8,
    ) -> Result<Self, PreviewError> {
        let source = Arc::new(CsvReaderSource::new(reader).map_err(|_| PreviewError::CsvIoError)?);
        Self::from_source(source, delimiter)
    }

    /// Builds an index over an open file without retaining the file bytes in memory.
    pub fn from_file(file: File, delimiter: u8) -> Result<Self, PreviewError> {
        Self::from_reader(file, delimiter)
    }

    /// Validates the delimiter, captures source size, and records sparse scan checkpoints.
    fn build(
        source: Arc<dyn CsvSource>,
        memory_source: Option<Arc<[u8]>>,
        delimiter: u8,
    ) -> Result<Self, PreviewError> {
        if delimiter != b',' && delimiter != b'\t' {
            return Err(PreviewError::InvalidCsvRecord);
        }
        let source_len = source.len().map_err(|_| PreviewError::CsvIoError)?;
        let (checkpoints, row_count) = build_checkpoints(source.as_ref(), source_len)?;
        Ok(Self {
            source,
            memory_source,
            source_len,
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

    /// Returns the captured byte length as a 64-bit file offset.
    #[must_use]
    pub const fn source_len(&self) -> u64 {
        self.source_len
    }

    /// Returns the sparse checkpoint table.
    #[must_use]
    pub fn checkpoints(&self) -> &[CsvCheckpoint] {
        &self.checkpoints
    }

    /// Returns bytes for an in-memory source, or `None` for a streaming source.
    #[must_use]
    pub fn source_bytes(&self) -> Option<&[u8]> {
        self.memory_source.as_deref()
    }

    /// Creates a forward iterator whose retained buffer is fixed at 64 KiB.
    #[must_use]
    pub fn records(&self) -> CsvRecordIter<'_> {
        CsvRecordIter::new(self, 0, 0, false)
    }

    /// Reads one requested row after resuming from the nearest sparse checkpoint.
    pub fn record(&self, row_index: u64) -> Result<Option<CsvRecord>, PreviewError> {
        if row_index >= self.row_count {
            return Ok(None);
        }
        let iterator = self.iterator_at(row_index)?;
        let mut iterator = iterator;
        iterator.next().transpose()
    }

    /// Returns one bounded page of records beginning at `start_row`.
    pub fn page(&self, start_row: u64, row_limit: usize) -> Result<Vec<CsvRecord>, PreviewError> {
        if row_limit > super::MAX_CSV_PAGE_ROWS {
            return Err(PreviewError::CsvPageTooLarge { rows: row_limit });
        }
        if row_limit == 0 || start_row >= self.row_count {
            return Ok(Vec::new());
        }
        let mut iterator = self.iterator_at(start_row)?;
        let available = self.row_count.saturating_sub(start_row);
        let count = usize::try_from(available.min(row_limit as u64))
            .map_err(|_| PreviewError::CsvTableInvalid)?;
        let mut page = Vec::new();
        page.try_reserve_exact(count)
            .map_err(|_| PreviewError::CsvAllocationFailed)?;
        let mut retained_bytes = page.capacity().saturating_mul(size_of::<CsvRecord>());
        for _ in 0..count {
            match iterator.next() {
                Some(Ok(record)) => {
                    retained_bytes = retained_bytes
                        .checked_add(record.retained_bytes())
                        .ok_or(PreviewError::CsvPageMemoryExceeded { bytes: usize::MAX })?;
                    if retained_bytes > MAX_CSV_PAGE_BYTES {
                        return Err(PreviewError::CsvPageMemoryExceeded {
                            bytes: retained_bytes,
                        });
                    }
                    page.push(record);
                }
                Some(Err(error)) => return Err(error),
                None => break,
            }
        }
        Ok(page)
    }

    /// Locates the closest checkpoint and starts at its containing record boundary.
    fn iterator_at(&self, target_row: u64) -> Result<CsvRecordIter<'_>, PreviewError> {
        let checkpoint_index = self
            .checkpoints
            .partition_point(|checkpoint| checkpoint.row_index <= target_row)
            .saturating_sub(1);
        let checkpoint = self
            .checkpoints
            .get(checkpoint_index)
            .ok_or(PreviewError::InvalidCsvRecord)?;
        let mut iterator = CsvRecordIter::new(
            self,
            checkpoint.row_index,
            checkpoint.record_start_offset,
            checkpoint.quote_state == CsvQuoteState::PendingCr,
        );
        while iterator.row_index < target_row {
            match iterator.next() {
                Some(Ok(_)) => {}
                Some(Err(error)) => return Err(error),
                None => return Err(PreviewError::InvalidCsvRecord),
            }
        }
        Ok(iterator)
    }
}

impl RowSource for CsvTableIndex {
    /// Returns the fixed revision; rebuild the immutable index to publish new source bytes.
    fn revision(&self) -> Revision {
        Revision::ZERO
    }

    /// Returns the sparse index's logical row count without materializing row objects.
    fn row_count(&self) -> u64 {
        self.row_count
    }

    /// Resolves a zero-based row position to a stable nonzero key.
    fn key_at(&self, index: u64) -> Option<RowKey> {
        (index < self.row_count)
            .then(|| RowKey::new(index.saturating_add(1)))
            .flatten()
    }

    /// Resolves a stable row key to its source-order position.
    fn index_of(&self, key: RowKey) -> Option<u64> {
        let index = key.value().checked_sub(1)?;
        (index < self.row_count).then_some(index)
    }

    /// Returns the fixed logical height used by virtualized preview rows.
    fn estimated_height(&self) -> DocPx {
        DocPx(22.0)
    }
}

/// Reads complete fixed-size windows and builds one checkpoint per 64 KiB boundary.
#[allow(
    clippy::too_many_lines,
    reason = "keeps sparse checkpoint and quote-state updates atomic"
)]
fn build_checkpoints(
    source: &dyn CsvSource,
    source_len: u64,
) -> Result<(Vec<CsvCheckpoint>, u64), PreviewError> {
    let mut checkpoints = vec![CsvCheckpoint {
        byte_offset: 0,
        row_index: 0,
        quote_state: CsvQuoteState::OutsideQuotes,
        record_start_offset: 0,
    }];
    let mut row_index = 0_u64;
    let mut record_start = 0_u64;
    let mut cursor = 0_u64;
    let mut state = CsvQuoteState::OutsideQuotes;
    let mut buffer = vec![0_u8; CSV_CHECKPOINT_BYTES];

    while cursor < source_len {
        let wanted = usize::try_from(source_len.saturating_sub(cursor).min(buffer.len() as u64))
            .map_err(|_| PreviewError::CsvTableInvalid)?;
        let filled = read_window(source, cursor, &mut buffer[..wanted])?;
        if filled == 0 {
            return Err(PreviewError::CsvIoError);
        }
        for (relative, byte) in buffer[..filled].iter().copied().enumerate() {
            let position = cursor
                .checked_add(u64::try_from(relative).map_err(|_| PreviewError::CsvTableInvalid)?)
                .ok_or(PreviewError::CsvTableInvalid)?;
            if state == CsvQuoteState::PendingCr {
                if byte == b'\n' {
                    state = CsvQuoteState::OutsideQuotes;
                    record_start = position
                        .checked_add(1)
                        .ok_or(PreviewError::CsvTableInvalid)?;
                    continue;
                }
                state = CsvQuoteState::OutsideQuotes;
            }
            if state == CsvQuoteState::InsideQuotesPendingEscape {
                if byte == b'"' {
                    state = CsvQuoteState::InsideQuotes;
                    check_record_size(position, record_start)?;
                    continue;
                }
                state = CsvQuoteState::OutsideQuotes;
            }
            check_record_size(position, record_start)?;
            match state {
                CsvQuoteState::OutsideQuotes => match byte {
                    b'"' => state = CsvQuoteState::InsideQuotes,
                    b'\n' => {
                        row_index = row_index
                            .checked_add(1)
                            .ok_or(PreviewError::CsvTableInvalid)?;
                        record_start = position
                            .checked_add(1)
                            .ok_or(PreviewError::CsvTableInvalid)?;
                    }
                    b'\r' => {
                        row_index = row_index
                            .checked_add(1)
                            .ok_or(PreviewError::CsvTableInvalid)?;
                        record_start = position
                            .checked_add(1)
                            .ok_or(PreviewError::CsvTableInvalid)?;
                        state = CsvQuoteState::PendingCr;
                    }
                    _ => {}
                },
                CsvQuoteState::InsideQuotes => {
                    if byte == b'"' {
                        state = CsvQuoteState::InsideQuotesPendingEscape;
                    }
                }
                CsvQuoteState::InsideQuotesPendingEscape | CsvQuoteState::PendingCr => {}
            }
        }
        cursor = cursor
            .checked_add(u64::try_from(filled).map_err(|_| PreviewError::CsvTableInvalid)?)
            .ok_or(PreviewError::CsvTableInvalid)?;
        checkpoints
            .try_reserve(1)
            .map_err(|_| PreviewError::CsvAllocationFailed)?;
        checkpoints.push(CsvCheckpoint {
            byte_offset: cursor,
            row_index,
            quote_state: state,
            record_start_offset: record_start,
        });
    }
    if record_start < source_len {
        row_index = row_index
            .checked_add(1)
            .ok_or(PreviewError::CsvTableInvalid)?;
    }
    Ok((checkpoints, row_index))
}

/// Fills a scan window despite legal short reads from custom sources.
fn read_window(
    source: &dyn CsvSource,
    offset: u64,
    buffer: &mut [u8],
) -> Result<usize, PreviewError> {
    let mut filled = 0_usize;
    while filled < buffer.len() {
        let start = offset
            .checked_add(u64::try_from(filled).map_err(|_| PreviewError::CsvTableInvalid)?)
            .ok_or(PreviewError::CsvTableInvalid)?;
        let read = source
            .read_at(start, &mut buffer[filled..])
            .map_err(|_| PreviewError::CsvIoError)?;
        if read == 0 {
            break;
        }
        filled = filled
            .checked_add(read)
            .ok_or(PreviewError::CsvTableInvalid)?;
    }
    Ok(filled)
}

/// Rejects a record as soon as its raw source size passes the configured hard cap.
fn check_record_size(position: u64, record_start: u64) -> Result<(), PreviewError> {
    let bytes = position
        .checked_sub(record_start)
        .and_then(|length| length.checked_add(1))
        .and_then(|length| usize::try_from(length).ok())
        .ok_or(PreviewError::CsvRecordTooLarge { bytes: usize::MAX })?;
    if bytes > MAX_CSV_RECORD_BYTES {
        return Err(PreviewError::CsvRecordTooLarge { bytes });
    }
    Ok(())
}
