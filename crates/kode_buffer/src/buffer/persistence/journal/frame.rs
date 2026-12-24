// @author kongweiguang
#![deny(unsafe_code)]

//! Frozen KODEJ03 header and physical record wire layout.

use std::fs::File;
use std::io::{self, Read, Write};

use crate::buffer::mmap_paged::FileFingerprint;

use super::crc32c::{Crc32c, crc32c};
use super::status::JournalStatus;

pub(crate) const JOURNAL_MAGIC: &[u8; 8] = b"KODEJ03\0";
pub(crate) const LEGACY_V2_MAGIC: &[u8; 8] = b"KODEJ02\0";
pub(crate) const FORMAT_VERSION: u16 = 3;
pub(crate) const HEADER_BYTES: usize = 52;
pub(crate) const HEADER_CRC_OFFSET: usize = 48;
pub(crate) const RECORD_HEADER_BYTES: usize = 44;
pub(crate) const RECORD_CRC_OFFSET: usize = 40;
pub(crate) const RECORD_TRAILER_BYTES: u64 = 4;
pub(crate) const MIN_FRAME_BYTES: u64 = RECORD_HEADER_BYTES as u64 + RECORD_TRAILER_BYTES;
pub(crate) const MAX_FRAME_PAYLOAD_BYTES: u64 = 1024 * 1024;
pub(crate) const MAX_FRAME_PAYLOAD_USIZE: usize = 1024 * 1024;
pub(crate) const TX_START: u8 = 1 << 0;
pub(crate) const TX_END: u8 = 1 << 1;
pub(crate) const TX_FLAG_MASK: u8 = TX_START | TX_END;
pub(crate) const KIND_CHECKPOINT: u8 = 1;
pub(crate) const KIND_TX_SHARD: u8 = 2;
pub(crate) const KIND_SAVE_INTENT: u8 = 3;
pub(crate) const KIND_DISCARD_INTENT: u8 = 4;

/// Validated fixed journal header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct JournalHeader {
    pub(super) source: Option<FileFingerprint>,
}

/// One physical record header before its payload and payload trailer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RecordHeader {
    pub(super) record_kind: u8,
    pub(super) tx_flags: u8,
    pub(super) journal_seq: u64,
    pub(super) doc_rev: u64,
    pub(super) tx_group_id: u64,
    pub(super) shard_index: u32,
    pub(super) payload_len: u64,
}

/// Encodes the 52-byte header; CRC32C covers bytes `0..48`.
pub(super) fn encode_header(source: Option<FileFingerprint>) -> [u8; HEADER_BYTES] {
    let mut bytes = [0_u8; HEADER_BYTES];
    bytes[..8].copy_from_slice(JOURNAL_MAGIC);
    put_u16(&mut bytes, 8, FORMAT_VERSION);
    put_u16(&mut bytes, 10, 0);
    bytes[12] = u8::from(source.is_some());
    if let Some(fingerprint) = source {
        put_u64(&mut bytes, 16, fingerprint.volume_serial);
        put_u64(&mut bytes, 24, fingerprint.file_index);
        put_u64(&mut bytes, 32, fingerprint.file_size);
        put_u64(&mut bytes, 40, fingerprint.last_write_time);
    }
    let checksum = crc32c(&bytes[..HEADER_CRC_OFFSET]);
    put_u32(&mut bytes, HEADER_CRC_OFFSET, checksum);
    bytes
}

/// Decodes a header and rejects legacy, future, incomplete, or corrupt input.
pub(super) fn decode_header(bytes: &[u8]) -> Result<JournalHeader, JournalStatus> {
    if bytes.len() >= 8 && bytes[..8] == LEGACY_V2_MAGIC[..] {
        return Err(JournalStatus::LegacyV2Detected);
    }
    if bytes.len() < 8 {
        return Err(JournalStatus::IncompleteHeader);
    }
    if bytes[..8] != JOURNAL_MAGIC[..] {
        if bytes[..5] == *b"KODEJ"
            && bytes[7] == 0
            && let Ok(text) = std::str::from_utf8(&bytes[5..7])
            && let Ok(version) = text.parse::<u16>()
        {
            return Err(JournalStatus::UnsupportedVersion(version));
        }
        return Err(JournalStatus::InvalidMagic);
    }
    if bytes.len() < HEADER_BYTES {
        return Err(JournalStatus::IncompleteHeader);
    }
    let version = read_u16(bytes, 8);
    if version != FORMAT_VERSION {
        return Err(JournalStatus::UnsupportedVersion(version));
    }
    let flags = read_u16(bytes, 10);
    if flags != 0 {
        return Err(JournalStatus::UnsupportedFlags(flags));
    }
    if crc32c(&bytes[..HEADER_CRC_OFFSET]) != read_u32(bytes, HEADER_CRC_OFFSET) {
        return Err(JournalStatus::HeaderChecksumMismatch);
    }
    let presence = bytes[12];
    if presence > 1 || bytes[13..16].iter().any(|&byte| byte != 0) {
        return Err(JournalStatus::InvalidHeader);
    }
    let source = if presence == 0 {
        if bytes[16..HEADER_CRC_OFFSET].iter().any(|&byte| byte != 0) {
            return Err(JournalStatus::InvalidHeader);
        }
        None
    } else {
        Some(FileFingerprint {
            volume_serial: read_u64(bytes, 16),
            file_index: read_u64(bytes, 24),
            file_size: read_u64(bytes, 32),
            last_write_time: read_u64(bytes, 40),
        })
    };
    Ok(JournalHeader { source })
}

impl RecordHeader {
    /// Encodes the fixed 44-byte record header; CRC32C covers bytes `0..40`.
    pub(super) fn encode(self) -> [u8; RECORD_HEADER_BYTES] {
        let mut bytes = [0_u8; RECORD_HEADER_BYTES];
        bytes[0] = self.record_kind;
        bytes[1] = self.tx_flags;
        put_u64(&mut bytes, 4, self.journal_seq);
        put_u64(&mut bytes, 12, self.doc_rev);
        put_u64(&mut bytes, 20, self.tx_group_id);
        put_u32(&mut bytes, 28, self.shard_index);
        put_u64(&mut bytes, 32, self.payload_len);
        let checksum = crc32c(&bytes[..RECORD_CRC_OFFSET]);
        put_u32(&mut bytes, RECORD_CRC_OFFSET, checksum);
        bytes
    }
}

/// Decodes and validates one fixed record header before any payload allocation.
pub(super) fn decode_record_header(
    bytes: &[u8; RECORD_HEADER_BYTES],
    offset: u64,
) -> Result<RecordHeader, JournalStatus> {
    if crc32c(&bytes[..RECORD_CRC_OFFSET]) != read_u32(bytes, RECORD_CRC_OFFSET) {
        return Err(JournalStatus::HeaderChecksumMismatch);
    }
    if bytes[2] != 0 || bytes[3] != 0 {
        return Err(JournalStatus::InvalidRecord("reserved bits are non-zero"));
    }
    let tx_flags = bytes[1];
    if tx_flags & !TX_FLAG_MASK != 0 {
        return Err(JournalStatus::InvalidRecord("unknown transaction flags"));
    }
    let record_kind = bytes[0];
    if record_kind != KIND_CHECKPOINT
        && record_kind != KIND_TX_SHARD
        && record_kind != KIND_SAVE_INTENT
        && record_kind != KIND_DISCARD_INTENT
    {
        return Err(JournalStatus::InvalidRecord("unknown record kind"));
    }
    let payload_len = read_u64(bytes, 32);
    if payload_len > MAX_FRAME_PAYLOAD_BYTES {
        return Err(JournalStatus::FrameTooLarge {
            offset,
            payload_len,
        });
    }
    Ok(RecordHeader {
        record_kind,
        tx_flags,
        journal_seq: read_u64(bytes, 4),
        doc_rev: read_u64(bytes, 12),
        tx_group_id: read_u64(bytes, 20),
        shard_index: read_u32(bytes, 28),
        payload_len,
    })
}

/// Returns the end offset of a frame, or `None` when 64-bit arithmetic overflows.
pub(super) fn frame_end(offset: u64, header: &RecordHeader) -> Option<u64> {
    offset
        .checked_add(RECORD_HEADER_BYTES as u64)?
        .checked_add(header.payload_len)?
        .checked_add(RECORD_TRAILER_BYTES)
}

/// CRC32C over the encoded 44-byte header followed by the payload bytes.
pub(super) fn payload_crc(header_bytes: &[u8; RECORD_HEADER_BYTES], payload: &[u8]) -> u32 {
    let mut hasher = Crc32c::new();
    hasher.update(header_bytes);
    hasher.update(payload);
    hasher.finalize()
}

/// Streams a frame payload through CRC32C without allocating `payload_len` bytes.
pub(super) fn payload_crc_matches(
    file: &File,
    header_bytes: &[u8; RECORD_HEADER_BYTES],
    header: &RecordHeader,
    payload_offset: u64,
) -> io::Result<bool> {
    let mut hasher = Crc32c::new();
    hasher.update(header_bytes);
    let mut remaining = header.payload_len;
    let mut offset = payload_offset;
    let mut buffer = [0_u8; 16 * 1024];
    while remaining > 0 {
        let chunk = usize::try_from(remaining.min(buffer.len() as u64))
            .map_err(|_| io::Error::other("journal chunk exceeds address space"))?;
        read_exact_at(file, offset, &mut buffer[..chunk])?;
        hasher.update(&buffer[..chunk]);
        offset = offset
            .checked_add(chunk as u64)
            .ok_or_else(|| io::Error::other("journal payload offset overflow"))?;
        remaining -= chunk as u64;
    }
    let mut trailer = [0_u8; 4];
    read_exact_at(file, offset, &mut trailer)?;
    Ok(hasher.finalize() == u32::from_le_bytes(trailer))
}

/// Writes one complete physical frame with independent header and payload CRCs.
pub(super) fn write_record<W: Write>(
    writer: &mut W,
    header: &RecordHeader,
    payload: &[u8],
) -> io::Result<()> {
    let payload_len = u64::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "payload exceeds u64"))?;
    if payload_len > MAX_FRAME_PAYLOAD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "journal frame payload exceeds the hard ceiling",
        ));
    }
    let header_bytes = header.encode();
    let checksum = payload_crc(&header_bytes, payload);
    writer.write_all(&header_bytes)?;
    writer.write_all(payload)?;
    writer.write_all(&checksum.to_le_bytes())
}

/// Number of physical frames and the last sequence written for one logical group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ShardReceipt {
    pub(super) shards: u64,
    pub(super) last_sequence: u64,
}

/// Splits one logical payload into bounded physical shards of a single group.
pub(super) fn write_payload_shards<W: Write>(
    writer: &mut W,
    record_kind: u8,
    doc_rev: u64,
    tx_group_id: u64,
    first_seq: u64,
    payload: &[u8],
) -> io::Result<ShardReceipt> {
    write_payload_shards_from_reader(
        writer,
        record_kind,
        doc_rev,
        tx_group_id,
        first_seq,
        &mut &payload[..],
    )
}

/// Streams one logical payload through bounded frames without a contiguous group buffer.
pub(super) fn write_payload_shards_from_reader<W: Write>(
    writer: &mut W,
    record_kind: u8,
    doc_rev: u64,
    tx_group_id: u64,
    first_seq: u64,
    reader: &mut dyn Read,
) -> io::Result<ShardReceipt> {
    let mut current = vec![0_u8; MAX_FRAME_PAYLOAD_USIZE];
    let mut following = vec![0_u8; MAX_FRAME_PAYLOAD_USIZE];
    let mut current_len = read_chunk(reader, &mut current)?;
    let mut shard_index = 0_u32;
    let mut journal_seq = first_seq;
    loop {
        let following_len = read_chunk(reader, &mut following)?;
        let first = shard_index == 0;
        let last = following_len == 0;
        let tx_flags = u8::from(first) * TX_START + u8::from(last) * TX_END;
        let header = RecordHeader {
            record_kind,
            tx_flags,
            journal_seq,
            doc_rev,
            tx_group_id,
            shard_index,
            payload_len: current_len as u64,
        };
        write_record(writer, &header, &current[..current_len])?;
        if last {
            return Ok(ShardReceipt {
                shards: u64::from(shard_index) + 1,
                last_sequence: journal_seq,
            });
        }
        std::mem::swap(&mut current, &mut following);
        current_len = following_len;
        shard_index = shard_index
            .checked_add(1)
            .ok_or_else(|| io::Error::other("journal shard index overflow"))?;
        journal_seq = journal_seq
            .checked_add(1)
            .ok_or_else(|| io::Error::other("journal sequence overflow"))?;
    }
}

/// Fills one frame buffer or returns the final short/empty chunk.
fn read_chunk(reader: &mut dyn Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut copied = 0;
    while copied < buffer.len() {
        match reader.read(&mut buffer[copied..]) {
            Ok(0) => break,
            Ok(count) => copied += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(copied)
}

#[cfg(windows)]
pub(super) fn read_exact_at(file: &File, mut offset: u64, mut buffer: &mut [u8]) -> io::Result<()> {
    use std::os::windows::fs::FileExt;

    while !buffer.is_empty() {
        let read = file.seek_read(buffer, offset)?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "journal ended inside a fixed read",
            ));
        }
        offset = offset
            .checked_add(read as u64)
            .ok_or_else(|| io::Error::other("journal read offset overflow"))?;
        buffer = &mut buffer[read..];
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn read_exact_at(file: &File, mut offset: u64, mut buffer: &mut [u8]) -> io::Result<()> {
    use std::os::unix::fs::FileExt;

    while !buffer.is_empty() {
        let read = file.read_at(buffer, offset)?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "journal ended inside a fixed read",
            ));
        }
        offset = offset
            .checked_add(read as u64)
            .ok_or_else(|| io::Error::other("journal read offset overflow"))?;
        buffer = &mut buffer[read..];
    }
    Ok(())
}

#[cfg(not(any(windows, unix)))]
pub(super) fn read_exact_at(file: &File, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
    use std::io::{Read, Seek, SeekFrom};

    let mut clone = file.try_clone()?;
    clone.seek(SeekFrom::Start(offset))?;
    clone.read_exact(buffer)
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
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

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}
