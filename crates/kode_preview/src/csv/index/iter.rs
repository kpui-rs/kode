// @author kongweiguang

//! Buffered sequential record iteration for sparse CSV indexes.

use super::super::parse::parse_csv_record;
use super::{CsvRecord, CsvTableIndex};
use crate::{
    CSV_CHECKPOINT_BYTES, CsvQuoteState, MAX_CSV_RECORD_BYTES, PreviewError, scan_csv_record_chunk,
};

/// Forward record iterator that stores one fixed source window and one capped record.
#[derive(Debug)]
pub struct CsvRecordIter<'a> {
    index: &'a CsvTableIndex,
    pub(super) row_index: u64,
    cursor: u64,
    pending_cr: bool,
    finished: bool,
    buffer: Vec<u8>,
    buffer_pos: usize,
    buffer_len: usize,
}

impl<'a> CsvRecordIter<'a> {
    /// Creates an iterator at a known record boundary or sparse checkpoint continuation.
    pub(super) fn new(
        index: &'a CsvTableIndex,
        row_index: u64,
        cursor: u64,
        pending_cr: bool,
    ) -> Self {
        Self {
            index,
            row_index,
            cursor,
            pending_cr,
            finished: false,
            buffer: vec![0_u8; CSV_CHECKPOINT_BYTES],
            buffer_pos: 0,
            buffer_len: 0,
        }
    }

    /// Reads a record after validating scanner state and bounding the temporary byte buffer.
    fn read_next(&mut self) -> Result<Option<CsvRecord>, PreviewError> {
        if self.finished || self.row_index >= self.index.row_count {
            return Ok(None);
        }
        self.skip_pending_cr()?;
        let mut record = Vec::new();
        let mut quote_state = CsvQuoteState::OutsideQuotes;
        loop {
            if self.cursor >= self.index.source_len {
                self.finished = true;
                if record.is_empty() {
                    return Err(PreviewError::InvalidCsvRecord);
                }
                return self.finish_record(record, false);
            }
            self.ensure_buffer()?;
            let scan = scan_csv_record_chunk(
                &self.buffer[self.buffer_pos..self.buffer_len],
                0,
                quote_state,
            );
            self.append_scanned_bytes(&mut record, scan.next_offset)?;
            quote_state = scan.quote_state;
            if scan.record_complete {
                return self.finish_record(record, quote_state == CsvQuoteState::PendingCr);
            }
            if scan.next_offset == 0 {
                self.finished = true;
                return Err(PreviewError::InvalidCsvRecord);
            }
        }
    }

    /// Consumes an optional LF after a previous CR record terminator.
    fn skip_pending_cr(&mut self) -> Result<(), PreviewError> {
        if !self.pending_cr {
            return Ok(());
        }
        if self.buffer_pos < self.buffer_len {
            if self.buffer.get(self.buffer_pos) == Some(&b'\n') {
                self.buffer_pos += 1;
                self.cursor = self
                    .cursor
                    .checked_add(1)
                    .ok_or(PreviewError::CsvTableInvalid)?;
            }
        } else {
            let mut byte = [0_u8; 1];
            let read = self
                .index
                .source
                .read_at(self.cursor, &mut byte)
                .map_err(|_| PreviewError::CsvIoError)?;
            if read == 1 && byte[0] == b'\n' {
                self.cursor = self
                    .cursor
                    .checked_add(1)
                    .ok_or(PreviewError::CsvTableInvalid)?;
            }
        }
        self.pending_cr = false;
        Ok(())
    }

    /// Refills the iterator's fixed source window when the previous bytes are exhausted.
    fn ensure_buffer(&mut self) -> Result<(), PreviewError> {
        if self.buffer_pos < self.buffer_len {
            return Ok(());
        }
        let remaining = self.index.source_len.saturating_sub(self.cursor);
        let requested = usize::try_from(remaining.min(self.buffer.len() as u64))
            .map_err(|_| PreviewError::CsvTableInvalid)?;
        self.buffer_len = self
            .index
            .source
            .read_at(self.cursor, &mut self.buffer[..requested])
            .map_err(|_| PreviewError::CsvIoError)?;
        self.buffer_pos = 0;
        if self.buffer_len == 0 {
            self.finished = true;
            return Err(PreviewError::CsvIoError);
        }
        Ok(())
    }

    /// Appends a scanner segment after checking its record cap and offset arithmetic.
    fn append_scanned_bytes(
        &mut self,
        record: &mut Vec<u8>,
        consumed: usize,
    ) -> Result<(), PreviewError> {
        let next_len = record
            .len()
            .checked_add(consumed)
            .ok_or(PreviewError::CsvRecordTooLarge { bytes: usize::MAX })?;
        if next_len > MAX_CSV_RECORD_BYTES {
            self.finished = true;
            return Err(PreviewError::CsvRecordTooLarge { bytes: next_len });
        }
        record
            .try_reserve(consumed)
            .map_err(|_| PreviewError::CsvAllocationFailed)?;
        let content_end = self
            .buffer_pos
            .checked_add(consumed)
            .ok_or(PreviewError::CsvTableInvalid)?;
        record.extend_from_slice(
            self.buffer
                .get(self.buffer_pos..content_end)
                .ok_or(PreviewError::CsvIoError)?,
        );
        self.buffer_pos = content_end;
        self.cursor = self
            .cursor
            .checked_add(u64::try_from(consumed).map_err(|_| PreviewError::CsvTableInvalid)?)
            .ok_or(PreviewError::CsvTableInvalid)?;
        Ok(())
    }

    /// Assigns the row identity only after the bounded parser accepts its contents.
    fn finish_record(
        &mut self,
        bytes: Vec<u8>,
        pending_cr: bool,
    ) -> Result<Option<CsvRecord>, PreviewError> {
        let row_index = self.row_index;
        self.row_index = self
            .row_index
            .checked_add(1)
            .ok_or(PreviewError::CsvTableInvalid)?;
        self.pending_cr = pending_cr;
        let cells = parse_csv_record(&bytes, self.index.delimiter)?;
        Ok(Some(CsvRecord { row_index, cells }))
    }
}

impl Iterator for CsvRecordIter<'_> {
    type Item = Result<CsvRecord, PreviewError>;

    /// Returns the next record and stops permanently after a source or format failure.
    fn next(&mut self) -> Option<Self::Item> {
        match self.read_next() {
            Ok(Some(record)) => Some(Ok(record)),
            Ok(None) => None,
            Err(error) => {
                self.finished = true;
                Some(Err(error))
            }
        }
    }
}
