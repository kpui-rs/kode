// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded resynchronization used only after a physical CRC failure.

use std::fs::File;
use std::io;

use super::frame::{
    KIND_CHECKPOINT, KIND_DISCARD_INTENT, KIND_SAVE_INTENT, KIND_TX_SHARD, MAX_FRAME_PAYLOAD_BYTES,
    MIN_FRAME_BYTES, RECORD_HEADER_BYTES, RecordHeader, TX_END, TX_START, decode_record_header,
    frame_end, payload_crc_matches, read_exact_at,
};

/// Maximum byte distance searched for the next fully valid frame.
pub(super) const RESYNC_WINDOW_BYTES: u64 = MAX_FRAME_PAYLOAD_BYTES + MIN_FRAME_BYTES + 4096;

/// A fully CRC-valid physical frame discovered during resynchronization.
#[derive(Clone, Copy, Debug)]
pub(super) struct Probe {
    pub(super) offset: u64,
    pub(super) header: RecordHeader,
    pub(super) end: u64,
}

/// Expected identity of the next shard in an uncommitted group.
#[derive(Clone, Copy, Debug)]
pub(super) struct GroupExpectation {
    pub(super) group_id: u64,
    pub(super) kind: u8,
    pub(super) doc_rev: u64,
    pub(super) next_shard: u32,
}

/// Facts collected while walking valid frames after a corrupt one.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Following {
    pub(super) different_group: bool,
    pub(super) sequence_broken: bool,
    pub(super) trailing_invalid: bool,
}

/// Returns a fully valid frame exactly at `offset`, or `None` when it is not one.
pub(super) fn probe_at(file: &File, file_len: u64, offset: u64) -> io::Result<Option<Probe>> {
    let Some(minimum_end) = offset.checked_add(MIN_FRAME_BYTES) else {
        return Ok(None);
    };
    if minimum_end > file_len {
        return Ok(None);
    }
    let mut raw = [0_u8; RECORD_HEADER_BYTES];
    read_exact_at(file, offset, &mut raw)?;
    let header = match decode_record_header(&raw, offset) {
        Ok(header) => header,
        Err(_) => return Ok(None),
    };
    let Some(end) = frame_end(offset, &header) else {
        return Ok(None);
    };
    if end > file_len {
        return Ok(None);
    }
    let payload_offset = offset
        .checked_add(RECORD_HEADER_BYTES as u64)
        .ok_or_else(|| io::Error::other("journal probe offset overflow"))?;
    if !payload_crc_matches(file, &raw, &header, payload_offset)? {
        return Ok(None);
    }
    Ok(Some(Probe {
        offset,
        header,
        end,
    }))
}

/// Searches a bounded window for the first fully valid frame at or after `start`.
pub(super) fn find_next_valid_frame(
    file: &File,
    file_len: u64,
    start: u64,
) -> io::Result<Option<Probe>> {
    let Some(max_start) = file_len.checked_sub(MIN_FRAME_BYTES) else {
        return Ok(None);
    };
    if start > max_start {
        return Ok(None);
    }
    let window_end = start.saturating_add(RESYNC_WINDOW_BYTES).min(max_start);
    let read_len = window_end
        .saturating_sub(start)
        .saturating_add(MIN_FRAME_BYTES)
        .min(file_len.saturating_sub(start));
    let read_len = usize::try_from(read_len)
        .map_err(|_| io::Error::other("journal resync window exceeds address space"))?;
    let mut bytes = vec![0_u8; read_len];
    read_exact_at(file, start, &mut bytes)?;
    let mut candidate = start;
    while candidate <= window_end {
        let index = usize::try_from(candidate - start)
            .map_err(|_| io::Error::other("journal resync index exceeds address space"))?;
        if bytes
            .get(index..index.saturating_add(RECORD_HEADER_BYTES))
            .is_some_and(|raw| plausible_header(raw, candidate, file_len))
            && let Some(probe) = probe_at(file, file_len, candidate)?
        {
            return Ok(Some(probe));
        }
        candidate = candidate
            .checked_add(1)
            .ok_or_else(|| io::Error::other("journal resync offset overflow"))?;
    }
    Ok(None)
}

/// Rejects impossible headers before paying for header and payload CRC32C reads.
fn plausible_header(raw: &[u8], offset: u64, file_len: u64) -> bool {
    if raw.len() != RECORD_HEADER_BYTES
        || !matches!(
            raw[0],
            KIND_CHECKPOINT | KIND_TX_SHARD | KIND_SAVE_INTENT | KIND_DISCARD_INTENT
        )
        || raw[2] != 0
        || raw[3] != 0
        || raw[1] & !(TX_START | TX_END) != 0
    {
        return false;
    }
    let shard_index = u32::from_le_bytes([raw[28], raw[29], raw[30], raw[31]]);
    if (shard_index == 0) != (raw[1] & TX_START != 0) {
        return false;
    }
    let payload_len = u64::from_le_bytes([
        raw[32], raw[33], raw[34], raw[35], raw[36], raw[37], raw[38], raw[39],
    ]);
    if payload_len > MAX_FRAME_PAYLOAD_BYTES {
        return false;
    }
    offset
        .checked_add(RECORD_HEADER_BYTES as u64)
        .and_then(|value| value.checked_add(payload_len))
        .and_then(|value| value.checked_add(4))
        .is_some_and(|end| end <= file_len)
}

/// Walks contiguous valid frames and reports whether they stay in one expected group.
pub(super) fn analyze_following(
    file: &File,
    file_len: u64,
    mut offset: u64,
    mut expected: Option<GroupExpectation>,
    first_probe: Option<Probe>,
    first_seq: Option<u64>,
) -> io::Result<Following> {
    let mut result = Following::default();
    let mut next_probe = first_probe;
    let mut expected_seq = first_seq;
    loop {
        let probe = match next_probe.take() {
            Some(probe) => probe,
            None => {
                if offset >= file_len {
                    break;
                }
                match probe_at(file, file_len, offset)? {
                    Some(probe) => probe,
                    None => {
                        result.trailing_invalid = true;
                        break;
                    }
                }
            }
        };
        if let Some(wanted) = expected_seq
            && probe.header.journal_seq != wanted
        {
            result.sequence_broken = true;
            break;
        }
        let Some(next_seq) = probe.header.journal_seq.checked_add(1) else {
            result.sequence_broken = true;
            break;
        };
        expected_seq = Some(next_seq);
        match expected {
            Some(group) => {
                if probe.header.tx_flags & TX_START != 0
                    || probe.header.tx_group_id != group.group_id
                    || probe.header.record_kind != group.kind
                    || probe.header.doc_rev != group.doc_rev
                    || probe.header.shard_index != group.next_shard
                {
                    result.different_group = true;
                    break;
                }
                if probe.header.tx_flags & TX_END != 0 {
                    expected = None;
                } else {
                    let Some(next_shard) = probe.header.shard_index.checked_add(1) else {
                        result.sequence_broken = true;
                        break;
                    };
                    expected = Some(GroupExpectation {
                        next_shard,
                        ..group
                    });
                }
            }
            None => {
                result.different_group = true;
                break;
            }
        }
        offset = probe.end;
    }
    Ok(result)
}
