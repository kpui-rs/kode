// @author kongweiguang

//! Compact append-only delta transactions and crash-safe replay.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::piece_table::PieceTable;
use crate::{ByteOffset, DocumentId, DocumentRevision, Edit};

const JOURNAL_MAGIC: &[u8; 8] = b"KODEJ02\0";
const JOURNAL_VERSION: u16 = 2;
const HEADER_PREFIX_BYTES: usize = 44;
const HEADER_BYTES: usize = HEADER_PREFIX_BYTES + 8;
const RECORD_FIXED_BYTES: usize = 1 + 8 + 8 + 4 + 8;
const MAX_QUEUED_EDIT_BYTES: usize = 4 * 1024 * 1024;
const COMPACTION_THRESHOLD_BYTES: u64 = 32 * 1024 * 1024;
const DELTA_KIND: u8 = 0;
const CHECKPOINT_KIND: u8 = 1;
static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

/// Appends one revisioned edit transaction and compacts a large journal to a checkpoint.
pub(crate) fn append_wal(
    path: &Path,
    id: DocumentId,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    edits: &[Edit],
    current: &PieceTable,
) -> std::io::Result<PathBuf> {
    let queued_bytes = edits.iter().try_fold(0_usize, |total, edit| {
        total
            .checked_add(20)
            .and_then(|bytes| bytes.checked_add(edit.replacement().len()))
    });
    let queued_bytes = queued_bytes.ok_or_else(|| invalid_data("journal queue size overflow"))?;
    if queued_bytes > MAX_QUEUED_EDIT_BYTES {
        return Err(invalid_data(
            "edit transaction exceeds the recovery queue cap",
        ));
    }
    let journal = journal_path(path, id)?;
    if let Some(parent) = journal.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&journal)?;
    let length = file.metadata()?.len();
    let sequence = if length == 0 {
        file.write_all(&encode_header(source))?;
        1
    } else {
        validate_header(&journal, source)?;
        let (last_sequence, valid_length) = read_last_record_state(&journal)?;
        if valid_length < length {
            file.set_len(valid_length)?;
        }
        last_sequence.saturating_add(1)
    };
    let record = encode_delta(sequence, revision, edits)?;
    file.write_all(&record)?;
    file.sync_data()?;
    drop(file);
    if fs::metadata(&journal)?.len() > COMPACTION_THRESHOLD_BYTES {
        let snapshot = current.read_text().map_err(buffer_to_io)?;
        rewrite_checkpoint(&journal, source, sequence, revision, &snapshot)?;
    }
    Ok(journal)
}

/// Replaces recovery history with one verified snapshot after a save rebase.
pub(crate) fn rewrite_checkpoint_for_save(
    path: &Path,
    id: DocumentId,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    text: &str,
) -> std::io::Result<PathBuf> {
    let journal = journal_path(path, id)?;
    if let Some(parent) = journal.parent() {
        fs::create_dir_all(parent)?;
    }
    rewrite_checkpoint(&journal, source, revision.raw(), revision, text)?;
    Ok(journal)
}

/// Replays every complete, checksummed transaction onto the captured source table.
pub(crate) fn load_wal(
    path: &Path,
    id: DocumentId,
    source: Option<FileFingerprint>,
    table: &mut PieceTable,
) -> std::io::Result<Option<DocumentRevision>> {
    let journal = journal_path(path, id)?;
    if !journal.exists() {
        return Ok(None);
    }
    let raw = fs::read(journal)?;
    let header_source = decode_header(&raw)?;
    if header_source != source {
        return Err(invalid_data(
            "recovery journal source fingerprint does not match",
        ));
    }
    let mut at = HEADER_BYTES;
    let mut last_sequence = 0_u64;
    let mut last_revision = 0_u64;
    let mut replayed = false;
    while at < raw.len() {
        let Some(length_bytes) = raw.get(at..at.saturating_add(4)) else {
            break;
        };
        let record_length = u32::from_le_bytes(array4(length_bytes)?) as usize;
        at += 4;
        if record_length < RECORD_FIXED_BYTES {
            break;
        }
        let Some(end) = at.checked_add(record_length) else {
            break;
        };
        let Some(record) = raw.get(at..end) else {
            break;
        };
        let body_end = record.len() - 8;
        let expected_hash = u64::from_le_bytes(array8(&record[body_end..])?);
        if fnv64(&record[..body_end]) != expected_hash {
            break;
        }
        let kind = record[0];
        let sequence = u64::from_le_bytes(array8(&record[1..9])?);
        let revision = u64::from_le_bytes(array8(&record[9..17])?);
        let operation_count = u32::from_le_bytes(array4(&record[17..21])?) as usize;
        if kind == CHECKPOINT_KIND {
            let text = std::str::from_utf8(&record[21..body_end])
                .map_err(|_| invalid_data("recovery checkpoint is not UTF-8"))?;
            *table = PieceTable::from_text(text)?;
            last_sequence = sequence;
            last_revision = revision;
            replayed = true;
        } else if kind == DELTA_KIND {
            if sequence != last_sequence.saturating_add(1)
                || revision != last_revision.saturating_add(1)
            {
                break;
            }
            let edits = decode_edits(&record[21..body_end], operation_count)?;
            for edit in edits.iter().rev() {
                table
                    .replace(edit.start(), edit.end(), edit.replacement())
                    .map_err(buffer_to_io)?;
            }
            last_sequence = sequence;
            last_revision = revision;
            replayed = true;
        } else {
            break;
        }
        at = end;
    }
    Ok(replayed.then(|| DocumentRevision::new(last_revision)))
}

/// Returns the journal path associated with a document and recovery ID.
pub(crate) fn journal_path(path: &Path, id: DocumentId) -> std::io::Result<PathBuf> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "document has no parent directory",
        )
    })?;
    Ok(parent
        .join(".kode-recovery")
        .join(format!("{}.journal", id.raw())))
}

/// Clears a journal only after replacement and remapping have both succeeded.
pub(crate) fn clear_wal(path: &Path, id: DocumentId) -> std::io::Result<()> {
    match fs::remove_file(journal_path(path, id)?) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Encodes a source fingerprint and checksum into the fixed journal header.
fn encode_header(source: Option<FileFingerprint>) -> Vec<u8> {
    let mut header = Vec::with_capacity(HEADER_BYTES);
    header.extend_from_slice(JOURNAL_MAGIC);
    header.extend_from_slice(&JOURNAL_VERSION.to_le_bytes());
    header.push(u8::from(source.is_some()));
    header.push(0);
    let fingerprint = source.unwrap_or_default();
    for value in [
        fingerprint.volume_serial,
        fingerprint.file_index,
        fingerprint.file_size,
        fingerprint.last_write_time,
    ] {
        header.extend_from_slice(&value.to_le_bytes());
    }
    let checksum = fnv64(&header);
    header.extend_from_slice(&checksum.to_le_bytes());
    header
}

/// Validates a journal header before appending another transaction.
fn validate_header(path: &Path, expected: Option<FileFingerprint>) -> std::io::Result<()> {
    let mut file = OpenOptions::new().read(true).open(path)?;
    let mut header = [0_u8; HEADER_BYTES];
    file.read_exact(&mut header)?;
    if decode_header(&header)? != expected {
        return Err(invalid_data("recovery journal source fingerprint changed"));
    }
    Ok(())
}

/// Decodes and checks the versioned source fingerprint header.
fn decode_header(raw: &[u8]) -> std::io::Result<Option<FileFingerprint>> {
    if raw.len() < HEADER_BYTES
        || raw.get(..8) != Some(JOURNAL_MAGIC.as_slice())
        || u16::from_le_bytes([raw[8], raw[9]]) != JOURNAL_VERSION
        || raw[11] != 0
    {
        return Err(invalid_data("invalid recovery journal header"));
    }
    let expected = u64::from_le_bytes(array8(&raw[HEADER_PREFIX_BYTES..HEADER_BYTES])?);
    if fnv64(&raw[..HEADER_PREFIX_BYTES]) != expected {
        return Err(invalid_data("recovery journal header checksum failed"));
    }
    match raw[10] {
        0 => Ok(None),
        1 => Ok(Some(FileFingerprint {
            volume_serial: u64::from_le_bytes(array8(&raw[12..20])?),
            file_index: u64::from_le_bytes(array8(&raw[20..28])?),
            file_size: u64::from_le_bytes(array8(&raw[28..36])?),
            last_write_time: u64::from_le_bytes(array8(&raw[36..44])?),
        })),
        _ => Err(invalid_data("invalid recovery journal source flag")),
    }
}

/// Encodes a compact transaction record with a fixed-size operation header.
fn encode_delta(
    sequence: u64,
    revision: DocumentRevision,
    edits: &[Edit],
) -> std::io::Result<Vec<u8>> {
    let count = u32::try_from(edits.len()).map_err(|_| invalid_data("too many journal edits"))?;
    let mut body = Vec::new();
    body.push(DELTA_KIND);
    body.extend_from_slice(&sequence.to_le_bytes());
    body.extend_from_slice(&revision.raw().to_le_bytes());
    body.extend_from_slice(&count.to_le_bytes());
    for edit in edits {
        let inserted = edit.replacement().as_bytes();
        let length = u32::try_from(inserted.len())
            .map_err(|_| invalid_data("journal edit exceeds 4 GiB"))?;
        body.extend_from_slice(&edit.start().0.to_le_bytes());
        body.extend_from_slice(&edit.end().0.to_le_bytes());
        body.extend_from_slice(&length.to_le_bytes());
        body.extend_from_slice(inserted);
    }
    let checksum = fnv64(&body);
    body.extend_from_slice(&checksum.to_le_bytes());
    let length =
        u32::try_from(body.len()).map_err(|_| invalid_data("journal record exceeds 4 GiB"))?;
    let mut record = Vec::with_capacity(4 + body.len());
    record.extend_from_slice(&length.to_le_bytes());
    record.extend_from_slice(&body);
    Ok(record)
}

/// Encodes an occasional full recovery checkpoint after the log reaches its cap.
fn rewrite_checkpoint(
    journal: &Path,
    source: Option<FileFingerprint>,
    sequence: u64,
    revision: DocumentRevision,
    text: &str,
) -> std::io::Result<()> {
    let temporary = journal.with_extension(format!(
        "journal-compact-{}-{}",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    file.write_all(&encode_header(source))?;
    let mut body = Vec::with_capacity(21 + text.len() + 8);
    body.push(CHECKPOINT_KIND);
    body.extend_from_slice(&sequence.to_le_bytes());
    body.extend_from_slice(&revision.raw().to_le_bytes());
    body.extend_from_slice(&0_u32.to_le_bytes());
    body.extend_from_slice(text.as_bytes());
    let checksum = fnv64(&body);
    body.extend_from_slice(&checksum.to_le_bytes());
    let record_length =
        u32::try_from(body.len()).map_err(|_| invalid_data("recovery checkpoint exceeds 4 GiB"))?;
    file.write_all(&record_length.to_le_bytes())?;
    file.write_all(&body)?;
    file.sync_all()?;
    drop(file);
    if let Err(error) = crate::buffer::mmap_win32::replace_file(journal, &temporary) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

/// Decodes a transaction payload without accepting truncated or malformed operations.
fn decode_edits(payload: &[u8], count: usize) -> std::io::Result<Vec<Edit>> {
    let mut at = 0_usize;
    let mut edits = Vec::with_capacity(count);
    for _ in 0..count {
        let header_end = at
            .checked_add(20)
            .ok_or_else(|| invalid_data("journal offset overflow"))?;
        let Some(header) = payload.get(at..header_end) else {
            return Err(invalid_data("truncated journal edit header"));
        };
        let start = u64::from_le_bytes(array8(&header[..8])?);
        let end = u64::from_le_bytes(array8(&header[8..16])?);
        let length = u32::from_le_bytes(array4(&header[16..20])?) as usize;
        at = header_end;
        let data_end = at
            .checked_add(length)
            .ok_or_else(|| invalid_data("journal payload overflow"))?;
        let Some(data) = payload.get(at..data_end) else {
            return Err(invalid_data("truncated journal edit payload"));
        };
        let replacement = std::str::from_utf8(data)
            .map_err(|_| invalid_data("journal edit payload is not UTF-8"))?;
        edits.push(Edit::new(ByteOffset(start), ByteOffset(end), replacement));
        at = data_end;
    }
    if at != payload.len() {
        return Err(invalid_data("journal transaction has trailing bytes"));
    }
    Ok(edits)
}

/// Finds the last valid record and truncates any interrupted tail before a later append.
fn read_last_record_state(path: &Path) -> std::io::Result<(u64, u64)> {
    let raw = fs::read(path)?;
    let _ = decode_header(&raw)?;
    let mut at = HEADER_BYTES;
    let mut sequence = 0_u64;
    let mut revision = 0_u64;
    while at.saturating_add(4) <= raw.len() {
        let length = u32::from_le_bytes(array4(&raw[at..at + 4])?) as usize;
        at += 4;
        if length < RECORD_FIXED_BYTES {
            break;
        }
        let Some(end) = at.checked_add(length) else {
            break;
        };
        let Some(record) = raw.get(at..end) else {
            break;
        };
        let body_end = record.len() - 8;
        let checksum = u64::from_le_bytes(array8(&record[body_end..])?);
        if fnv64(&record[..body_end]) != checksum {
            break;
        }
        let kind = record[0];
        let next_sequence = u64::from_le_bytes(array8(&record[1..9])?);
        let next_revision = u64::from_le_bytes(array8(&record[9..17])?);
        if kind == DELTA_KIND
            && (next_sequence != sequence.saturating_add(1)
                || next_revision != revision.saturating_add(1))
        {
            break;
        }
        if kind != DELTA_KIND && kind != CHECKPOINT_KIND {
            break;
        }
        sequence = next_sequence;
        revision = next_revision;
        at = end;
    }
    Ok((sequence, at as u64))
}

/// Computes the FNV-1a 64-bit checksum for a record or header prefix.
fn fnv64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Converts an internal buffer failure into an invalid journal operation error.
fn buffer_to_io(error: crate::BufferError) -> std::io::Error {
    std::io::Error::other(error.to_string())
}

/// Creates a consistent invalid-data error for malformed journal bytes.
fn invalid_data(message: &'static str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message)
}

/// Copies exactly four bytes after callers have checked the relevant range.
fn array4(bytes: &[u8]) -> std::io::Result<[u8; 4]> {
    bytes
        .try_into()
        .map_err(|_| invalid_data("truncated four-byte journal field"))
}

/// Copies exactly eight bytes after callers have checked the relevant range.
fn array8(bytes: &[u8]) -> std::io::Result<[u8; 8]> {
    bytes
        .try_into()
        .map_err(|_| invalid_data("truncated eight-byte journal field"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_byte_edit_record_stays_below_256_bytes() {
        let edit = Edit::new(ByteOffset(10), ByteOffset(11), "x");
        let record = encode_delta(1, DocumentRevision::new(1), &[edit])
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(record.len() <= 256);
    }
}
