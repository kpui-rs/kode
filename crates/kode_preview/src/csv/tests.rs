// @author kongweiguang

use super::*;
use crate::{
    CSV_CHECKPOINT_BYTES, CsvQuoteState, MAX_CSV_CELL_BYTES, MAX_CSV_COLUMNS, MAX_CSV_PAGE_ROWS,
    MAX_CSV_RECORD_BYTES, PreviewError, scan_csv_record_chunk, scan_csv_record_end,
};
use kpui::layout::RowSource;
use kpui::types::DocPx;
use std::io::Cursor;
use std::mem::size_of_val;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const SYNTHETIC_ROW_BYTES: u64 = 13;

#[derive(Debug)]
struct SyntheticCsvSource {
    rows: u64,
    read_bytes: AtomicU64,
}

impl SyntheticCsvSource {
    /// Creates a virtual fixed-width source without storing its generated rows.
    fn new(rows: u64) -> Self {
        Self {
            rows,
            read_bytes: AtomicU64::new(0),
        }
    }
}

impl CsvSource for SyntheticCsvSource {
    /// Returns the virtual source length.
    fn len(&self) -> std::io::Result<u64> {
        self.rows
            .checked_mul(SYNTHETIC_ROW_BYTES)
            .ok_or_else(|| std::io::Error::other("synthetic source length overflow"))
    }

    /// Generates only the requested byte range and tracks actual source traffic.
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> std::io::Result<usize> {
        let len = self.len()?;
        if offset >= len {
            return Ok(0);
        }
        let count = usize::try_from(len.saturating_sub(offset).min(buffer.len() as u64))
            .map_err(|_| std::io::Error::other("synthetic read size overflow"))?;
        let mut written = 0_usize;
        while written < count {
            let absolute = offset
                .checked_add(
                    u64::try_from(written).map_err(|_| std::io::Error::other("offset overflow"))?,
                )
                .ok_or_else(|| std::io::Error::other("offset overflow"))?;
            let row = absolute / SYNTHETIC_ROW_BYTES;
            let in_row = usize::try_from(absolute % SYNTHETIC_ROW_BYTES)
                .map_err(|_| std::io::Error::other("row offset overflow"))?;
            let line = format!("{row:06},value\n");
            let bytes = line.as_bytes();
            let row_count = bytes.len().saturating_sub(in_row).min(count - written);
            let source = bytes
                .get(in_row..in_row + row_count)
                .ok_or_else(|| std::io::Error::other("synthetic row range invalid"))?;
            let target = buffer
                .get_mut(written..written + row_count)
                .ok_or_else(|| std::io::Error::other("synthetic buffer range invalid"))?;
            target.copy_from_slice(source);
            written += row_count;
        }
        self.read_bytes.fetch_add(written as u64, Ordering::Relaxed);
        Ok(written)
    }
}

/// Verifies four-state scanning across chunk splits and CRLF boundaries.
#[test]
fn csv_four_state_scanner_survives_splits_and_crlf_boundaries() {
    let source = b"a,b\r\nc,d\r\n";
    for split in 0..=source.len() {
        assert_eq!(scan_split_record_count(source, split), 2, "split {split}");
    }
    let first = scan_csv_record_chunk(b"a,b\r", 0, CsvQuoteState::OutsideQuotes);
    assert_eq!(first.quote_state, CsvQuoteState::PendingCr);
    assert!(first.record_complete);
    let second = scan_csv_record_chunk(b"\nc,d\r\n", 0, first.quote_state);
    assert!(second.record_complete);
    assert_eq!(&b"\nc,d\r\n"[..second.next_offset], b"\nc,d\r");
    assert_eq!(scan_csv_record_end(source, 0), 5);
}

/// Verifies quoted commas, doubled quotes, and embedded CRLF remain within one record.
#[test]
fn csv_multiline_escaped_quotes_and_crlf_decode_as_one_logical_record() {
    let source = b"\"a\"\"b\r\nc\",x\r\nnext,row\r\n";
    assert_eq!(
        parse_csv_record(b"\"a\"\"b\r\nc\",x\r\n", b','),
        Ok(vec!["a\"b\r\nc".to_owned(), "x".to_owned()])
    );
    for split in 0..=source.len() {
        assert_eq!(scan_split_record_count(source, split), 2, "split {split}");
    }
    let index = CsvTableIndex::new(source.to_vec(), b',').expect("multiline CSV should index");
    assert_eq!(index.row_count(), 2);
    assert_eq!(
        index
            .record(0)
            .expect("first row read")
            .expect("first row exists")
            .cells(),
        &["a\"b\r\nc".to_owned(), "x".to_owned()]
    );
    assert_eq!(
        index
            .record(1)
            .expect("second row read")
            .expect("second row exists")
            .cells(),
        &["next".to_owned(), "row".to_owned()]
    );
}

/// Checks exact accepted limits and rejects one byte or column beyond each hard cap.
#[test]
fn csv_exact_cell_record_and_column_caps_are_enforced_before_cell_growth() {
    let exact_cell = vec![b'x'; MAX_CSV_CELL_BYTES];
    let parsed = parse_csv_record(&exact_cell, b',').expect("exact cell cap should pass");
    assert_eq!(parsed[0].len(), MAX_CSV_CELL_BYTES);
    let mut oversized_cell = exact_cell;
    oversized_cell.push(b'x');
    assert_eq!(
        parse_csv_record(&oversized_cell, b','),
        Err(PreviewError::CsvCellTooLarge {
            bytes: MAX_CSV_CELL_BYTES + 1,
        })
    );

    let exact_columns = vec![b','; MAX_CSV_COLUMNS - 1];
    assert_eq!(
        parse_csv_record(&exact_columns, b',')
            .expect("16,384 columns should pass")
            .len(),
        MAX_CSV_COLUMNS
    );
    let mut excessive_columns = exact_columns;
    excessive_columns.push(b',');
    assert_eq!(
        parse_csv_record(&excessive_columns, b','),
        Err(PreviewError::CsvTooManyColumns {
            columns: MAX_CSV_COLUMNS + 1,
        })
    );

    let cells = MAX_CSV_COLUMNS;
    let per_cell = 511_usize;
    let mut exact_record = Vec::with_capacity(MAX_CSV_RECORD_BYTES);
    for column in 0..cells {
        if column > 0 {
            exact_record.push(b',');
        }
        exact_record.extend(std::iter::repeat_n(b'a', per_cell));
    }
    exact_record.push(b'\n');
    assert_eq!(exact_record.len(), MAX_CSV_RECORD_BYTES);
    assert_eq!(
        parse_csv_record(&exact_record, b',')
            .expect("exact record cap should pass")
            .len(),
        MAX_CSV_COLUMNS
    );
    exact_record.push(b'x');
    assert_eq!(
        parse_csv_record(&exact_record, b','),
        Err(PreviewError::CsvRecordTooLarge {
            bytes: MAX_CSV_RECORD_BYTES + 1,
        })
    );
}

/// Proves a 500k-row source is indexed through sparse checkpoints without file buffering.
#[test]
fn csv_index_streams_half_million_rows_without_retaining_file_bytes() {
    let source = Arc::new(SyntheticCsvSource::new(500_000));
    let source_for_index: Arc<dyn CsvSource> = source.clone();
    let index = CsvTableIndex::from_source(source_for_index, b',')
        .expect("synthetic CSV should build a sparse index");
    assert_eq!(index.row_count(), 500_000);
    assert_eq!(index.source_len(), 500_000 * SYNTHETIC_ROW_BYTES);
    assert!(index.source_bytes().is_none());
    assert!(index.checkpoints().len() <= 102);
    assert!(index.checkpoints().windows(2).all(|pair| {
        pair[0].byte_offset() < pair[1].byte_offset() && pair[0].row_index() <= pair[1].row_index()
    }));
    let index_bytes = size_of_val(index.checkpoints());
    assert!(index_bytes < 16 * 1024);
    assert_eq!(
        source.read_bytes.load(Ordering::Relaxed),
        index.source_len()
    );

    let row = index
        .record(250_000)
        .expect("sparse row lookup should work")
        .expect("requested row should exist");
    assert_eq!(row.row_index(), 250_000);
    assert_eq!(row.cells(), &["250000".to_owned(), "value".to_owned()]);
    let page = index.page(499_990, 10).expect("final CSV page should load");
    assert_eq!(page.len(), 10);
    assert_eq!(page[0].row_index(), 499_990);
    assert_eq!(page[9].cells()[0], "499999");
    assert!(index.page(0, MAX_CSV_PAGE_ROWS + 1).is_err());
}

/// Verifies reader-backed indexing and the bounded materialized KPUI adapter.
#[test]
fn csv_reader_adapter_and_small_table_keep_existing_data_model_support() {
    let index = CsvTableIndex::from_reader(Cursor::new(b"id,name\n1,one\n2,two\n".to_vec()), b',')
        .expect("seek reader CSV should index");
    assert!(index.source_bytes().is_none());
    assert_eq!(
        index
            .record(2)
            .expect("row lookup")
            .expect("row exists")
            .cells()[1],
        "two"
    );

    let small = Arc::new(
        CsvTableIndex::new(b"id,name\n1,one\n2,two\n".to_vec(), b',')
            .expect("small CSV should index"),
    );
    let table = CsvDataTable::new(small, DocPx(20.0)).expect("small KPUI adapter should build");
    assert_eq!(table.row_count(), 3);
    assert_eq!(
        table
            .record_at(2)
            .expect("row lookup")
            .map(|record| record.cells().to_vec()),
        Some(vec!["2".to_owned(), "two".to_owned()])
    );
    assert_eq!(table.key_at(2).map(|key| key.value()), Some(3));
}

/// Exercises CRLF and multiline quote state across a 64 KiB checkpoint boundary.
#[test]
fn csv_checkpoint_boundary_preserves_quote_and_multiline_state() {
    let mut source = vec![b'a'; CSV_CHECKPOINT_BYTES - 1];
    source.extend_from_slice(b"\r\nnext,ok\r\n");
    let crlf_index = CsvTableIndex::new(source, b',').expect("CRLF checkpoint CSV should index");
    assert_eq!(crlf_index.row_count(), 2);
    assert_eq!(
        crlf_index
            .record(1)
            .expect("CRLF row read")
            .expect("CRLF row exists")
            .cells(),
        &["next".to_owned(), "ok".to_owned()]
    );

    let mut multiline = vec![b'"'];
    multiline.extend(std::iter::repeat_n(b'x', CSV_CHECKPOINT_BYTES - 2));
    multiline.extend_from_slice(b"\nb\",ok\n");
    let multiline_index =
        CsvTableIndex::new(multiline, b',').expect("multiline checkpoint CSV should index");
    assert_eq!(multiline_index.row_count(), 1);
    assert_eq!(
        multiline_index
            .record(0)
            .expect("multiline row read")
            .expect("multiline row exists")
            .cells(),
        &[
            format!("{}\nb", "x".repeat(CSV_CHECKPOINT_BYTES - 2)),
            "ok".to_owned()
        ]
    );
}

/// Verifies page memory is capped independently of its row-count limit.
#[test]
fn csv_pages_enforce_a_retained_byte_budget_as_well_as_a_row_limit() {
    let line = format!("{}\n", "x".repeat(MAX_CSV_CELL_BYTES));
    let bytes = line.repeat(17).into_bytes();
    let index = CsvTableIndex::new(bytes, b',').expect("bounded CSV should index");
    assert!(matches!(
        index.page(0, 17),
        Err(PreviewError::CsvPageMemoryExceeded { .. })
    ));
}

/// Counts logical record terminators after splitting one source at a chosen byte boundary.
fn scan_split_record_count(source: &[u8], split: usize) -> usize {
    let split = split.min(source.len());
    let mut completed = 0_usize;
    let mut state = CsvQuoteState::OutsideQuotes;
    for (start, end) in [(0, split), (split, source.len())] {
        let mut cursor = start;
        while cursor < end {
            let scan = scan_csv_record_chunk(source.get(..end).unwrap_or_default(), cursor, state);
            if scan.record_complete {
                completed += 1;
                cursor = scan.next_offset;
                state = scan.quote_state;
            } else {
                cursor = end;
                state = scan.quote_state;
            }
        }
    }
    completed
}
