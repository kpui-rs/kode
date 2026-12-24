// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded delta spooling, validation, inverse capture, and replay.

use std::io::{self, Read};

use crate::buffer::persistence::save::OwnedTempFile;
use crate::buffer::piece_table::PieceTable;
use crate::buffer::{ValidatedEdits, ops};
use crate::{ByteOffset, Edit};

use super::super::budget::{EDIT_METADATA_BYTES, validate_edit_count};
use super::super::frame::read_exact_at;
use super::super::{buffer_to_io, invalid_data};

const IO_CHUNK_BYTES: usize = 64 * 1024;
/// Aggregate evidence budget kept independent from transaction metadata admission.
pub(super) const RECOVERED_UNDO_CAP_BYTES: usize = 16 * 1024 * 1024;
const _: () = assert!(size_of::<EditSpan>() == EDIT_METADATA_BYTES);

/// Forward and normalized inverse evidence, or an explicit availability boundary.
#[derive(Debug)]
pub(super) struct UndoEvidence {
    pub(super) forward: Vec<Edit>,
    pub(super) inverse: Vec<Edit>,
    pub(super) unavailable_reason: Option<&'static str>,
}

impl UndoEvidence {
    fn unavailable(reason: &'static str) -> Self {
        Self {
            forward: Vec::new(),
            inverse: Vec::new(),
            unavailable_reason: Some(reason),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct EditSpan {
    start: ByteOffset,
    end: ByteOffset,
    replacement_offset: u64,
    replacement_len: u32,
}

/// A bounded-memory spool plus only the fixed metadata for each edit.
#[derive(Debug)]
pub(super) struct DeltaSpool {
    file: OwnedTempFile,
    spans: Vec<EditSpan>,
}

/// Spools one logical payload and validates its complete delta structure.
pub(super) fn spool(reader: &mut dyn Read) -> io::Result<DeltaSpool> {
    let mut file = OwnedTempFile::create_scratch().map_err(io::Error::other)?;
    let payload_len = io::copy(reader, file.file_mut()?)?;
    let (spans, _metadata_bytes) = parse_spans(file.file()?, payload_len)?;
    Ok(DeltaSpool { file, spans })
}

/// Applies edits in reverse coordinate order and captures bounded undo evidence.
pub(super) fn apply(spool: &DeltaSpool, candidate: &mut PieceTable) -> io::Result<UndoEvidence> {
    let evidence = capture_inverse(spool, candidate)?;
    for span in spool.spans.iter().rev() {
        let mut region = FileRegion {
            file: spool.file.file()?,
            offset: span.replacement_offset,
            remaining: u64::from(span.replacement_len),
        };
        candidate
            .replace_from_reader(span.start, span.end, &mut region)
            .map_err(buffer_to_io)?;
    }
    Ok(evidence)
}

/// Validates a skipped checkpoint without materializing its document text.
pub(super) fn validate_utf8_reader(reader: &mut dyn Read) -> io::Result<()> {
    let mut validator = Utf8Validator::default();
    let mut buffer = vec![0_u8; IO_CHUNK_BYTES].into_boxed_slice();
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            return validator.finish();
        }
        validator.push(&buffer[..count])?;
    }
}

/// Parses fixed edit metadata and validates every replacement as streaming UTF-8.
fn parse_spans(file: &std::fs::File, payload_len: u64) -> io::Result<(Vec<EditSpan>, usize)> {
    if payload_len < 4 {
        return Err(invalid_data("missing edit count"));
    }
    let mut raw_count = [0_u8; 4];
    read_exact_at(file, 0, &mut raw_count)?;
    let count = u32::from_le_bytes(raw_count);
    if u64::from(count) > payload_len.saturating_sub(4) / 20 {
        return Err(invalid_data("edit count exceeds the payload bounds"));
    }
    let count =
        usize::try_from(count).map_err(|_| invalid_data("edit count exceeds address space"))?;
    let metadata_bytes = validate_edit_count(count).map_err(invalid_data)?;
    let mut spans = Vec::new();
    spans
        .try_reserve(count)
        .map_err(|_| io::Error::other("edit metadata allocation failed"))?;
    let mut offset = 4_u64;
    for _ in 0..count {
        let mut header = [0_u8; 20];
        read_exact_at(file, offset, &mut header)?;
        let start = ByteOffset(read_u64(&header, 0));
        let end = ByteOffset(read_u64(&header, 8));
        let replacement_len = u32::from_le_bytes([header[16], header[17], header[18], header[19]]);
        let replacement_offset = offset
            .checked_add(20)
            .ok_or_else(|| invalid_data("edit payload offset overflow"))?;
        let data_end = replacement_offset
            .checked_add(u64::from(replacement_len))
            .ok_or_else(|| invalid_data("edit payload length overflow"))?;
        if data_end > payload_len {
            return Err(invalid_data("truncated edit payload"));
        }
        validate_utf8_range(file, replacement_offset, u64::from(replacement_len))?;
        spans.push(EditSpan {
            start,
            end,
            replacement_offset,
            replacement_len,
        });
        offset = data_end;
    }
    if offset != payload_len {
        return Err(invalid_data("trailing transaction bytes"));
    }
    Ok((spans, metadata_bytes))
}

/// Captures forward and normalized inverse edits within one aggregate budget.
fn capture_inverse(spool: &DeltaSpool, candidate: &PieceTable) -> io::Result<UndoEvidence> {
    let available = RECOVERED_UNDO_CAP_BYTES;
    let mut required = 0_usize;
    for span in &spool.spans {
        let removed_len = span
            .end
            .0
            .checked_sub(span.start.0)
            .ok_or_else(|| invalid_data("edit range is reversed"))?;
        let removed_len = usize::try_from(removed_len)
            .map_err(|_| invalid_data("edit range exceeds address space"))?;
        let text_bytes = (span.replacement_len as usize)
            .checked_add(removed_len)
            .and_then(|bytes| bytes.checked_mul(2))
            .ok_or_else(|| invalid_data("aggregate undo text size overflow"))?;
        required = required
            .checked_add(text_bytes)
            .and_then(|bytes| bytes.checked_add(3 * size_of::<Edit>()))
            .ok_or_else(|| invalid_data("aggregate undo budget overflow"))?;
    }
    if required > available {
        return Ok(UndoEvidence::unavailable(
            "aggregate recovered undo budget exceeded",
        ));
    }

    let mut validated = ValidatedEdits {
        edits: Vec::with_capacity(spool.spans.len()),
        removed: Vec::with_capacity(spool.spans.len()),
        inserted: Vec::with_capacity(spool.spans.len()),
    };
    for span in &spool.spans {
        let mut region = FileRegion {
            file: spool.file.file()?,
            offset: span.replacement_offset,
            remaining: u64::from(span.replacement_len),
        };
        let inserted = region.read_string()?;
        let removed = String::from_utf8(
            candidate
                .read_range(span.start, span.end)
                .map_err(buffer_to_io)?,
        )
        .map_err(|_| invalid_data("edit range is not UTF-8"))?;
        validated
            .edits
            .push(Edit::new(span.start, span.end, inserted.clone()));
        validated.inserted.push(inserted);
        validated.removed.push(removed);
    }
    let inverse = ops::inverse_edits(&validated).map_err(buffer_to_io)?;
    Ok(UndoEvidence {
        forward: validated.edits,
        inverse,
        unavailable_reason: None,
    })
}

/// A positional reader restricted to one replacement span.
struct FileRegion<'a> {
    file: &'a std::fs::File,
    offset: u64,
    remaining: u64,
}

impl FileRegion<'_> {
    /// Reads one budgeted replacement without exposing the spool path.
    fn read_string(&mut self) -> io::Result<String> {
        let mut bytes = Vec::new();
        self.read_to_end(&mut bytes)?;
        String::from_utf8(bytes).map_err(|_| invalid_data("replacement is not UTF-8"))
    }
}

impl Read for FileRegion<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 || output.is_empty() {
            return Ok(0);
        }
        let wanted = output.len().min(self.remaining as usize);
        read_exact_at(self.file, self.offset, &mut output[..wanted])?;
        self.offset += wanted as u64;
        self.remaining -= wanted as u64;
        Ok(wanted)
    }
}

#[derive(Default)]
struct Utf8Validator {
    pending: Vec<u8>,
}

impl Utf8Validator {
    fn push(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.pending.extend_from_slice(bytes);
        let valid = match std::str::from_utf8(&self.pending) {
            Ok(_) => self.pending.len(),
            Err(error) if error.error_len().is_none() => error.valid_up_to(),
            Err(_) => return Err(invalid_data("journal payload is not UTF-8")),
        };
        self.pending.drain(..valid);
        Ok(())
    }

    fn finish(self) -> io::Result<()> {
        if self.pending.is_empty() {
            Ok(())
        } else {
            Err(invalid_data("journal payload ends inside a UTF-8 scalar"))
        }
    }
}

/// Validates one positional byte range with the same streaming UTF-8 gate.
fn validate_utf8_range(
    file: &std::fs::File,
    mut offset: u64,
    mut remaining: u64,
) -> io::Result<()> {
    let mut validator = Utf8Validator::default();
    let mut buffer = vec![0_u8; IO_CHUNK_BYTES].into_boxed_slice();
    while remaining > 0 {
        let wanted = buffer.len().min(remaining as usize);
        read_exact_at(file, offset, &mut buffer[..wanted])?;
        validator.push(&buffer[..wanted])?;
        offset += wanted as u64;
        remaining -= wanted as u64;
    }
    validator.finish()
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}
