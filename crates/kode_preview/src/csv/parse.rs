// @author kongweiguang

//! Bounded RFC-4180 logical-record decoding.

use crate::{MAX_CSV_CELL_BYTES, PreviewError};

/// Decodes one CSV or TSV record after enforcing delimiters, quoting, UTF-8, and cell limits.
pub fn parse_csv_record(record: &[u8], delimiter: u8) -> Result<Vec<String>, PreviewError> {
    if delimiter != b',' && delimiter != b'\t' {
        return Err(PreviewError::InvalidCsvRecord);
    }
    let record = strip_record_ending(record);
    let mut cells = Vec::new();
    let mut cursor = 0_usize;
    loop {
        if cursor == record.len() {
            cells.push(String::new());
            break;
        }
        if record[cursor] == b'"' {
            let (cell, next) = parse_quoted_cell(record, cursor + 1, delimiter)?;
            cells.push(cell);
            cursor = next;
        } else {
            let (cell, next) = parse_plain_cell(record, cursor, delimiter)?;
            cells.push(cell);
            cursor = next;
        }
        if cursor == record.len() {
            break;
        }
        if record[cursor] != delimiter {
            return Err(PreviewError::InvalidCsvRecord);
        }
        cursor += 1;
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

/// Parses a quoted cell, decoding doubled quotes without allocating past the cell budget.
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
            cursor += 1;
            continue;
        }
        append_utf8_segment(
            &mut cell,
            record.get(segment_start..cursor).unwrap_or_default(),
        )?;
        if record.get(cursor + 1) == Some(&b'"') {
            if cell.len() >= MAX_CSV_CELL_BYTES {
                return Err(PreviewError::CsvCellTooLarge {
                    bytes: cell.len().saturating_add(1),
                });
            }
            cell.push('"');
            cursor += 2;
            segment_start = cursor;
            continue;
        }
        cursor += 1;
        if cursor < record.len() && record[cursor] != delimiter {
            return Err(PreviewError::InvalidCsvRecord);
        }
        return Ok((cell, cursor));
    }
}

/// Parses an unquoted cell and rejects quotes or oversized content before copying it.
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
        end += 1;
    }
    let cell = record.get(start..end).unwrap_or_default();
    if cell.len() > MAX_CSV_CELL_BYTES {
        return Err(PreviewError::CsvCellTooLarge { bytes: cell.len() });
    }
    let text = core::str::from_utf8(cell).map_err(|_| PreviewError::CsvInvalidUtf8)?;
    Ok((text.to_owned(), end))
}

/// Appends a validated UTF-8 fragment only while the decoded cell remains within its cap.
fn append_utf8_segment(cell: &mut String, bytes: &[u8]) -> Result<(), PreviewError> {
    let next_size = cell.len().saturating_add(bytes.len());
    if next_size > MAX_CSV_CELL_BYTES {
        return Err(PreviewError::CsvCellTooLarge { bytes: next_size });
    }
    let fragment = core::str::from_utf8(bytes).map_err(|_| PreviewError::CsvInvalidUtf8)?;
    cell.push_str(fragment);
    Ok(())
}
