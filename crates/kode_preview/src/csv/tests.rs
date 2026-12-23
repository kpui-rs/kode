// @author kongweiguang

use super::*;
use crate::{
    CsvQuoteState, MAX_CSV_CELL_BYTES, PreviewError, scan_csv_record_chunk, scan_csv_record_end,
};
use kpui::layout::RowSource;
use kpui::types::DocPx;

#[test]
fn csv_four_state_scanner_survives_every_split_and_absorbs_cross_chunk_crlf() {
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

#[test]
fn csv_escaped_quote_and_multiline_field_are_safe_at_every_chunk_split() {
    let escaped = b"\"a\"\"b\",x\n";
    for split in 0..=escaped.len() {
        assert_eq!(
            scan_split_record_count(escaped, split),
            1,
            "quote split {split}"
        );
    }
    assert_eq!(
        parse_csv_record(escaped, b','),
        Ok(vec!["a\"b".to_owned(), "x".to_owned()])
    );

    let multiline = b"\"a\nb\",x\n";
    for split in 0..=multiline.len() {
        assert_eq!(
            scan_split_record_count(multiline, split),
            1,
            "line split {split}"
        );
    }
    assert_eq!(
        parse_csv_record(multiline, b','),
        Ok(vec!["a\nb".to_owned(), "x".to_owned()])
    );
}

#[test]
fn sparse_csv_index_handles_half_million_rows_without_ghosts_or_column_drift() {
    use core::fmt::Write as _;

    let mut source = String::with_capacity(8 * 1024 * 1024);
    for row in 0..500_000_u64 {
        assert!(writeln!(&mut source, "{row},value-{row}").is_ok());
    }
    let index = match CsvTableIndex::new(source.into_bytes(), b',') {
        Ok(index) => index,
        Err(error) => panic!("CSV index failed: {error}"),
    };
    assert_eq!(index.row_count(), 500_000);
    assert!(index.checkpoints().len() > 100);
    assert!(index.checkpoints().windows(2).all(|pair| {
        pair[0].byte_offset() < pair[1].byte_offset() && pair[0].row_index() <= pair[1].row_index()
    }));
    for row in [0, 250_000, 499_999] {
        let record = index
            .record(row)
            .unwrap_or_else(|error| panic!("record parse failed: {error}"))
            .unwrap_or_else(|| panic!("row {row} missing"));
        assert_eq!(record.row_index(), row);
        assert_eq!(record.cells().len(), 2);
        assert_eq!(record.cells()[0], row.to_string());
        assert_eq!(record.cells()[1], format!("value-{row}"));
    }
    assert!(index.record(500_000).is_ok_and(|record| record.is_none()));
    assert_eq!(index.key_at(500_000), None);
    let mut iterated = 0_u64;
    for record in index.records() {
        let record = record.unwrap_or_else(|error| panic!("streaming row parse failed: {error}"));
        assert_eq!(record.row_index(), iterated);
        assert_eq!(record.cells().len(), 2);
        iterated += 1;
    }
    assert_eq!(iterated, 500_000);

    let small = match CsvTableIndex::new(b"id,name\n1,one\n2,two\n".to_vec(), b',') {
        Ok(index) => Arc::new(index),
        Err(error) => panic!("small CSV index failed: {error}"),
    };
    let table = CsvDataTable::new(small, DocPx(20.0))
        .unwrap_or_else(|error| panic!("CSV table adapter failed: {error}"));
    assert_eq!(table.row_count(), 3);
    assert_eq!(
        table
            .record_at(2)
            .unwrap_or_else(|error| panic!("row lookup failed: {error}"))
            .map(|record| record.cells().to_vec()),
        Some(vec!["2".to_owned(), "two".to_owned()])
    );
}

#[test]
fn csv_checkpoint_boundary_preserves_crlf_escape_and_multiline_state() {
    let mut crlf = vec![b'a'; CSV_CHECKPOINT_BYTES - 1];
    crlf.extend_from_slice(b"\r\nnext,ok\r\n");
    let crlf_index = CsvTableIndex::new(crlf, b',')
        .unwrap_or_else(|error| panic!("CRLF checkpoint index failed: {error}"));
    assert_eq!(crlf_index.row_count(), 2);
    assert_eq!(
        crlf_index
            .record(1)
            .unwrap_or_else(|error| panic!("CRLF row failed: {error}"))
            .map(|record| record.cells().to_vec()),
        Some(vec!["next".to_owned(), "ok".to_owned()])
    );

    let mut escaped = Vec::from([b'"']);
    escaped.extend(std::iter::repeat_n(b'x', CSV_CHECKPOINT_BYTES - 2));
    escaped.extend_from_slice(b"\"\"tail\",ok\n");
    let escaped_index = CsvTableIndex::new(escaped, b',')
        .unwrap_or_else(|error| panic!("escaped quote checkpoint failed: {error}"));
    assert_eq!(escaped_index.row_count(), 1);
    assert_eq!(
        escaped_index
            .record(0)
            .unwrap_or_else(|error| panic!("escaped quote row failed: {error}"))
            .map(|record| record.cells()[0].clone()),
        Some(format!("{}\"tail", "x".repeat(CSV_CHECKPOINT_BYTES - 2)))
    );

    let mut multiline = Vec::from([b'"']);
    multiline.extend(std::iter::repeat_n(b'x', CSV_CHECKPOINT_BYTES - 2));
    multiline.extend_from_slice(b"\nb\",ok\n");
    let multiline_index = CsvTableIndex::new(multiline, b',')
        .unwrap_or_else(|error| panic!("multiline checkpoint failed: {error}"));
    assert_eq!(multiline_index.row_count(), 1);
    assert_eq!(
        multiline_index
            .record(0)
            .unwrap_or_else(|error| panic!("multiline row failed: {error}"))
            .map(|record| record.cells().to_vec()),
        Some(vec![
            format!("{}\nb", "x".repeat(CSV_CHECKPOINT_BYTES - 2)),
            "ok".to_owned()
        ])
    );
}

#[test]
fn csv_cell_cap_is_enforced_after_quote_unescaping() {
    let oversized = format!("\"{}\",tail\n", "x".repeat(MAX_CSV_CELL_BYTES + 1));
    let index = match CsvTableIndex::new(oversized.into_bytes(), b',') {
        Ok(index) => index,
        Err(error) => panic!("CSV index failed before bounded parse: {error}"),
    };
    assert_eq!(
        index.record(0),
        Err(PreviewError::CsvCellTooLarge {
            bytes: MAX_CSV_CELL_BYTES + 1,
        })
    );
}

/// Counts record terminators while splitting input at one selected chunk boundary.
fn scan_split_record_count(source: &[u8], split: usize) -> usize {
    let split = split.min(source.len());
    let mut completed = 0_usize;
    let mut state = CsvQuoteState::OutsideQuotes;
    for (start, end) in [(0, split), (split, source.len())] {
        let mut cursor = start;
        while cursor < end {
            let window = source.get(..end).unwrap_or_default();
            let scan = scan_csv_record_chunk(window, cursor, state);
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
