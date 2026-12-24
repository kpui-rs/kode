// @author kongweiguang
#![deny(unsafe_code)]

//! Streaming replay of committed groups with baseline-aware revision filtering.

use std::fs::File;
use std::io;

use crate::DocumentRevision;
use crate::buffer::piece_table::PieceTable;

use super::delta::decode_delta_payload;
use super::frame::{
    HEADER_BYTES, KIND_CHECKPOINT, KIND_TX_SHARD, RECORD_HEADER_BYTES, RecordHeader, TX_END,
    TX_START, decode_record_header, frame_end, payload_crc, read_exact_at,
};
use super::scan::ScanReport;
use super::status::JournalStatus;
use super::{buffer_to_io, invalid_data};

/// One completely validated logical group, owned only for the current visitor call.
#[derive(Debug)]
pub(super) struct Group {
    pub(super) kind: u8,
    pub(super) doc_rev: u64,
    pub(super) payload: Vec<u8>,
}

#[derive(Debug)]
struct PendingGroup {
    kind: u8,
    doc_rev: u64,
    group_id: u64,
    next_shard: u32,
    payload: Vec<u8>,
}

#[derive(Debug)]
struct Frame {
    header: RecordHeader,
    payload: Vec<u8>,
    end: u64,
}

/// Replays the complete committed history from the captured initial baseline.
#[cfg(test)]
pub(super) fn replay_committed(
    file: &File,
    report: &ScanReport,
    table: &mut PieceTable,
) -> io::Result<Option<DocumentRevision>> {
    replay_inner(file, report, table, 0, true)
}

/// Replays only groups newer than the revision already present on disk.
pub(super) fn replay_committed_filtered(
    file: &File,
    report: &ScanReport,
    table: &mut PieceTable,
    skip_through: DocumentRevision,
) -> io::Result<Option<DocumentRevision>> {
    replay_inner(file, report, table, skip_through.raw(), false)
}

fn replay_inner(
    file: &File,
    report: &ScanReport,
    table: &mut PieceTable,
    skip_through: u64,
    allow_sparse_initial: bool,
) -> io::Result<Option<DocumentRevision>> {
    if report.doc_group_count == 0 {
        return Ok(None);
    }
    let mut candidate = table.clone();
    let mut last_rev = skip_through;
    let mut doc_groups = 0_u64;
    let mut replayed = false;
    walk_committed_groups(file, report, &mut |group| {
        finalize_group(
            group,
            &mut candidate,
            &mut last_rev,
            &mut doc_groups,
            &mut replayed,
            skip_through,
            allow_sparse_initial,
        )
    })?;
    if doc_groups != report.doc_group_count {
        return Err(invalid_data("committed replay state changed during scan"));
    }
    if replayed && report.committed_doc_rev > skip_through && last_rev != report.committed_doc_rev {
        return Err(invalid_data(
            "committed replay revision changed during scan",
        ));
    }
    if replayed {
        *table = candidate;
        return Ok(Some(DocumentRevision::new(last_rev)));
    }
    Ok(None)
}

/// Visits each complete group in sequence order without retaining the whole journal.
pub(super) fn walk_committed_groups(
    file: &File,
    report: &ScanReport,
    visitor: &mut dyn FnMut(Group) -> io::Result<()>,
) -> io::Result<()> {
    let mut position = HEADER_BYTES as u64;
    let mut expected_seq = 1_u64;
    let mut pending: Option<PendingGroup> = None;
    while position < report.committed_group_end {
        let frame = read_frame(
            file,
            position,
            report.committed_group_end,
            &mut expected_seq,
        )?;
        if push_frame(&mut pending, &frame)? {
            let group = pending
                .take()
                .ok_or_else(|| invalid_data("missing completed committed group"))?;
            visitor(Group {
                kind: group.kind,
                doc_rev: group.doc_rev,
                payload: group.payload,
            })?;
        }
        position = frame.end;
    }
    if pending.is_some() {
        return Err(invalid_data("committed prefix ends inside a group"));
    }
    Ok(())
}

fn read_frame(file: &File, position: u64, limit: u64, expected_seq: &mut u64) -> io::Result<Frame> {
    let mut raw = [0_u8; RECORD_HEADER_BYTES];
    read_exact_at(file, position, &mut raw)?;
    let header = decode_record_header(&raw, position).map_err(JournalStatus::into_io)?;
    if header.journal_seq != *expected_seq {
        return Err(invalid_data("journal sequence changed during replay"));
    }
    *expected_seq = expected_seq
        .checked_add(1)
        .ok_or_else(|| invalid_data("journal sequence overflow during replay"))?;
    let end = frame_end(position, &header)
        .ok_or_else(|| invalid_data("journal frame offset overflow during replay"))?;
    if end > limit {
        return Err(invalid_data("committed prefix ends inside a frame"));
    }
    let payload_len = usize::try_from(header.payload_len)
        .map_err(|_| invalid_data("journal payload exceeds address space"))?;
    let payload_offset = position
        .checked_add(RECORD_HEADER_BYTES as u64)
        .ok_or_else(|| invalid_data("journal payload offset overflow"))?;
    let mut payload = Vec::new();
    payload
        .try_reserve_exact(payload_len)
        .map_err(|_| io::Error::other("journal payload allocation failed"))?;
    payload.resize(payload_len, 0);
    read_exact_at(file, payload_offset, &mut payload)?;
    let trailer_offset = payload_offset
        .checked_add(header.payload_len)
        .ok_or_else(|| invalid_data("journal trailer offset overflow"))?;
    let mut trailer = [0_u8; 4];
    read_exact_at(file, trailer_offset, &mut trailer)?;
    if payload_crc(&raw, &payload) != u32::from_le_bytes(trailer) {
        return Err(invalid_data("journal payload CRC changed during replay"));
    }
    Ok(Frame {
        header,
        payload,
        end,
    })
}

fn push_frame(pending: &mut Option<PendingGroup>, frame: &Frame) -> io::Result<bool> {
    let header = &frame.header;
    match pending.as_ref() {
        None => {
            if header.tx_flags & TX_START == 0 || header.shard_index != 0 {
                return Err(invalid_data("committed group does not start at shard zero"));
            }
            *pending = Some(PendingGroup {
                kind: header.record_kind,
                doc_rev: header.doc_rev,
                group_id: header.tx_group_id,
                next_shard: 0,
                payload: Vec::new(),
            });
        }
        Some(group) => {
            if header.tx_flags & TX_START != 0
                || header.record_kind != group.kind
                || header.tx_group_id != group.group_id
                || header.doc_rev != group.doc_rev
                || header.shard_index != group.next_shard
            {
                return Err(invalid_data("committed group shards are inconsistent"));
            }
        }
    }
    let group = pending
        .as_mut()
        .ok_or_else(|| invalid_data("missing open committed group"))?;
    group
        .payload
        .try_reserve(frame.payload.len())
        .map_err(|_| io::Error::other("journal group allocation failed"))?;
    group.payload.extend_from_slice(&frame.payload);
    if header.tx_flags & TX_END != 0 {
        return Ok(true);
    }
    group.next_shard = group
        .next_shard
        .checked_add(1)
        .ok_or_else(|| invalid_data("journal shard index overflow"))?;
    Ok(false)
}

#[allow(
    clippy::too_many_lines,
    reason = "The group finalizer keeps checkpoint and delta validation in one transaction boundary."
)]
fn finalize_group(
    group: Group,
    candidate: &mut PieceTable,
    last_rev: &mut u64,
    doc_groups: &mut u64,
    replayed: &mut bool,
    skip_through: u64,
    allow_sparse_initial: bool,
) -> io::Result<()> {
    match group.kind {
        KIND_CHECKPOINT => {
            if *doc_groups != 0 {
                return Err(invalid_data("checkpoint follows document history"));
            }
            let text = std::str::from_utf8(&group.payload)
                .map_err(|_| invalid_data("checkpoint payload is not UTF-8"))?;
            *doc_groups += 1;
            if skip_through > 0 && group.doc_rev <= skip_through {
                return Ok(());
            }
            *candidate = PieceTable::from_text(text)?;
            *last_rev = group.doc_rev;
            *replayed = true;
        }
        KIND_TX_SHARD => {
            let edits = decode_delta_payload(&group.payload).map_err(JournalStatus::into_io)?;
            let first_document = *doc_groups == 0;
            *doc_groups += 1;
            if skip_through > 0 && group.doc_rev <= skip_through {
                return Ok(());
            }
            let needs_continuation = !first_document || skip_through > 0 || !allow_sparse_initial;
            if group.doc_rev == 0
                || (needs_continuation && last_rev.checked_add(1) != Some(group.doc_rev))
            {
                return Err(invalid_data("delta revision does not continue history"));
            }
            for edit in edits.iter().rev() {
                let _ = candidate
                    .replace(edit.start(), edit.end(), edit.replacement())
                    .map_err(buffer_to_io)?;
            }
            *last_rev = group.doc_rev;
            *replayed = true;
        }
        _ => {}
    }
    Ok(())
}
