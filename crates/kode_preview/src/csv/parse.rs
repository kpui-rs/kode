// @author kongweiguang

//! Capped RFC-4180 cell decoding after bounded record acquisition.

use crate::{MAX_CSV_CELL_BYTES, MAX_CSV_COLUMNS, MAX_CSV_RECORD_BYTES, PreviewError};

/// Decodes one CSV or TSV record after enforcing record, column, quoting, and cell limits.
pub fn parse_csv_record(record: &[u8], delimiter: u8) -> Result<Vec<String>, PreviewError> {
    if delimiter != b',' && delimiter != b'\t' {
        return Err(PreviewError::InvalidCsvRecord);
    }
    if record.len() > MAX_CSV_RECORD_BYTES {
        return Err(PreviewError::CsvRecordTooLarge {
            bytes: record.len(),
        });
    }
    let record = strip_record_ending(record);
    let mut cells = Vec::new();
    let mut cursor = 0_usize;
    loop {
        if cells.len() >= MAX_CSV_COLUMNS {
            return Err(PreviewError::CsvTooManyColumns {
                columns: cells.len().saturating_add(1),
            });
        }
        cells
            .try_reserve(1)
            .map_err(|_| PreviewError::CsvAllocationFailed)?;
        let (cell, next) = if cursor == record.len() {
            (String::new(), cursor)
        } else if record.get(cursor) == Some(&b'"') {
            parse_quoted_cell(record, cursor.saturating_add(1), delimiter)?
        } else {
            parse_plain_cell(record, cursor, delimiter)?
        };
        cells.push(cell);
        cursor = next;
        if cursor == record.len() {
            break;
        }
        if record.get(cursor) != Some(&delimiter) {
            return Err(PreviewError::InvalidCsvRecord);
        }
        cursor = cursor.saturating_add(1);
    }
    Ok(cells)
}

/// Removes only the logical record terminator, leaving embedded quoted newlines untouched.
fn strip_record_ending(record: &[u8]) -> &[u8] {
    if let Some(content) = record.strip_suffix(b"\r\n") {
        content
    } else if let Some(content) = record.strip_suffix(b"\n") {
        content
    } else if let Some(content) = record.strip_suffix(b"\r") {
        content
    } else {
        record
    }
}

/// Parses one quoted cell and decodes doubled quotes without exceeding the cell budget.
fn parse_quoted_cell(
    record: &[u8],
    mut cursor: usize,
    delimiter: u8,
) -> Result<(String, usize), PreviewError> {
    let mut cell = String::new();
    let mut segment_start = cursor;
    loop {
        let Some(byte) = record.get(cursor).copied() else {
            return Err(PreviewError::InvalidCsvRecord);
        };
        if byte != b'"' {
            cursor = cursor.saturating_add(1);
            continue;
        }
        append_utf8_segment(
            &mut cell,
            record
                .get(segment_start..cursor)
                .ok_or(PreviewError::InvalidCsvRecord)?,
        )?;
        if record.get(cursor.saturating_add(1)) == Some(&b'"') {
            let next_size = cell
                .len()
                .checked_add(1)
                .ok_or(PreviewError::CsvCellTooLarge { bytes: usize::MAX })?;
            if next_size > MAX_CSV_CELL_BYTES {
                return Err(PreviewError::CsvCellTooLarge { bytes: next_size });
            }
            cell.try_reserve(1)
                .map_err(|_| PreviewError::CsvAllocationFailed)?;
            cell.push('"');
            cursor = cursor.saturating_add(2);
            segment_start = cursor;
            continue;
        }
        cursor = cursor.saturating_add(1);
        if cursor < record.len() && record.get(cursor) != Some(&delimiter) {
            return Err(PreviewError::InvalidCsvRecord);
        }
        return Ok((cell, cursor));
    }
}

/// Parses one unquoted field while rejecting embedded quotes and oversized content.
fn parse_plain_cell(
    record: &[u8],
    start: usize,
    delimiter: u8,
) -> Result<(String, usize), PreviewError> {
    let mut end = start;
    while let Some(byte) = record.get(end).copied() {
        if byte == delimiter {
            break;
        }
        if byte == b'"' {
            return Err(PreviewError::InvalidCsvRecord);
        }
        end = end.saturating_add(1);
    }
    let bytes = record
        .get(start..end)
        .ok_or(PreviewError::InvalidCsvRecord)?;
    if bytes.len() > MAX_CSV_CELL_BYTES {
        return Err(PreviewError::CsvCellTooLarge { bytes: bytes.len() });
    }
    let text = core::str::from_utf8(bytes).map_err(|_| PreviewError::CsvInvalidUtf8)?;
    let mut cell = String::new();
    cell.try_reserve_exact(bytes.len())
        .map_err(|_| PreviewError::CsvAllocationFailed)?;
    cell.push_str(text);
    Ok((cell, end))
}

/// Appends a validated UTF-8 segment only while the decoded cell remains within its cap.
fn append_utf8_segment(cell: &mut String, bytes: &[u8]) -> Result<(), PreviewError> {
    let next_size = cell
        .len()
        .checked_add(bytes.len())
        .ok_or(PreviewError::CsvCellTooLarge { bytes: usize::MAX })?;
    if next_size > MAX_CSV_CELL_BYTES {
        return Err(PreviewError::CsvCellTooLarge { bytes: next_size });
    }
    let fragment = core::str::from_utf8(bytes).map_err(|_| PreviewError::CsvInvalidUtf8)?;
    cell.try_reserve(bytes.len())
        .map_err(|_| PreviewError::CsvAllocationFailed)?;
    cell.push_str(fragment);
    Ok(())
}
