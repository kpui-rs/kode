// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded encoding of one logical edit transaction payload.

use crate::{ByteOffset, Edit};

use super::status::JournalStatus;

const EDIT_FIXED_BYTES: usize = 20;

/// Encodes `operation_count` followed by fixed edit headers and UTF-8 bytes.
pub(super) fn encode_delta_payload(edits: &[Edit]) -> Result<Vec<u8>, JournalStatus> {
    let count = u32::try_from(edits.len())
        .map_err(|_| JournalStatus::InvalidPayload("too many edits in one transaction"))?;
    let mut reserve = 4_usize;
    for edit in edits {
        reserve = reserve
            .checked_add(EDIT_FIXED_BYTES)
            .and_then(|total| total.checked_add(edit.replacement().len()))
            .ok_or(JournalStatus::InvalidPayload("transaction size overflow"))?;
    }
    let mut payload = Vec::new();
    payload
        .try_reserve(reserve)
        .map_err(|_| JournalStatus::InvalidPayload("transaction allocation failed"))?;
    payload.extend_from_slice(&count.to_le_bytes());
    for edit in edits {
        let inserted = edit.replacement().as_bytes();
        let length = u32::try_from(inserted.len())
            .map_err(|_| JournalStatus::InvalidPayload("one edit exceeds 4 GiB"))?;
        payload.extend_from_slice(&edit.start().0.to_le_bytes());
        payload.extend_from_slice(&edit.end().0.to_le_bytes());
        payload.extend_from_slice(&length.to_le_bytes());
        payload.extend_from_slice(inserted);
    }
    Ok(payload)
}

/// Decodes a complete transaction payload and rejects truncation or trailing bytes.
pub(super) fn decode_delta_payload(payload: &[u8]) -> Result<Vec<Edit>, JournalStatus> {
    if payload.len() < 4 {
        return Err(JournalStatus::InvalidPayload("missing edit count"));
    }
    let count = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    let count = usize::try_from(count)
        .map_err(|_| JournalStatus::InvalidPayload("edit count exceeds address space"))?;
    let max_count = payload.len().saturating_sub(4) / EDIT_FIXED_BYTES;
    if count > max_count {
        return Err(JournalStatus::InvalidPayload(
            "edit count exceeds the payload bounds",
        ));
    }
    let mut edits = Vec::new();
    edits
        .try_reserve(count)
        .map_err(|_| JournalStatus::InvalidPayload("edit vector allocation failed"))?;
    let mut at = 4_usize;
    for _ in 0..count {
        let header_end = at
            .checked_add(EDIT_FIXED_BYTES)
            .ok_or(JournalStatus::InvalidPayload("edit offset overflow"))?;
        let header = payload
            .get(at..header_end)
            .ok_or(JournalStatus::InvalidPayload("truncated edit header"))?;
        let start = read_u64(header, 0);
        let end = read_u64(header, 8);
        let length = u32::from_le_bytes([header[16], header[17], header[18], header[19]]);
        let length = usize::try_from(length)
            .map_err(|_| JournalStatus::InvalidPayload("edit length exceeds address space"))?;
        at = header_end;
        let data_end = at
            .checked_add(length)
            .ok_or(JournalStatus::InvalidPayload("edit payload overflow"))?;
        let data = payload
            .get(at..data_end)
            .ok_or(JournalStatus::InvalidPayload("truncated edit payload"))?;
        let replacement = std::str::from_utf8(data)
            .map_err(|_| JournalStatus::InvalidPayload("edit payload is not UTF-8"))?;
        edits.push(Edit::new(ByteOffset(start), ByteOffset(end), replacement));
        at = data_end;
    }
    if at != payload.len() {
        return Err(JournalStatus::InvalidPayload("trailing transaction bytes"));
    }
    Ok(edits)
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
