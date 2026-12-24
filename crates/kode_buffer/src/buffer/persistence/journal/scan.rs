// @author kongweiguang
#![deny(unsafe_code)]

//! Streaming KODEJ03 scanner with independent physical and committed cursors.

use std::collections::HashSet;
use std::fs::File;
use std::io;

use crate::buffer::mmap_paged::FileFingerprint;

use super::frame::{
    HEADER_BYTES, KIND_CHECKPOINT, KIND_TX_SHARD, RECORD_HEADER_BYTES, RecordHeader, TX_END,
    TX_START, decode_header, decode_record_header, frame_end, payload_crc_matches, read_exact_at,
};
use super::resync::{
    Following, GroupExpectation, RESYNC_WINDOW_BYTES, analyze_following, find_next_valid_frame,
};
use super::status::JournalStatus;

/// Classification of everything after the last completely committed group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScanOutcome {
    /// Every physical byte belongs to committed groups.
    Clean,
    /// Only a partial or uncommitted tail follows the committed prefix.
    TruncatedTail {
        committed_group_end: u64,
        discarded_tail_bytes: u64,
    },
    /// Corruption is not confined to a disposable trailing group.
    InteriorCorruption {
        valid_prefix_end: u64,
        corrupt_offset: u64,
    },
}

/// Result of one read-only streaming scan.
#[derive(Clone, Debug)]
pub(crate) struct ScanReport {
    pub(crate) outcome: ScanOutcome,
    pub(crate) physical_valid_end: u64,
    pub(crate) committed_group_end: u64,
    pub(crate) committed_sequence: u64,
    pub(crate) committed_doc_rev: u64,
    pub(crate) doc_group_count: u64,
    pub(crate) max_tx_group_id: u64,
}

#[derive(Clone, Copy, Debug)]
struct OpenGroup {
    kind: u8,
    doc_rev: u64,
    group_id: u64,
    next_shard: u32,
}

#[derive(Clone, Copy, Debug)]
struct Progress {
    physical_valid_end: u64,
    committed_group_end: u64,
    committed_sequence: u64,
    committed_doc_rev: u64,
    doc_group_count: u64,
    max_tx_group_id: u64,
}

impl Progress {
    fn new() -> Self {
        Self {
            physical_valid_end: HEADER_BYTES as u64,
            committed_group_end: HEADER_BYTES as u64,
            committed_sequence: 0,
            committed_doc_rev: 0,
            doc_group_count: 0,
            max_tx_group_id: 0,
        }
    }

    fn report(self, outcome: ScanOutcome) -> ScanReport {
        ScanReport {
            outcome,
            physical_valid_end: self.physical_valid_end,
            committed_group_end: self.committed_group_end,
            committed_sequence: self.committed_sequence,
            committed_doc_rev: self.committed_doc_rev,
            doc_group_count: self.doc_group_count,
            max_tx_group_id: self.max_tx_group_id,
        }
    }

    fn truncated(self, file_len: u64) -> ScanReport {
        let discarded_tail_bytes = file_len.saturating_sub(self.committed_group_end);
        self.report(ScanOutcome::TruncatedTail {
            committed_group_end: self.committed_group_end,
            discarded_tail_bytes,
        })
    }

    fn interior(self, corrupt_offset: u64) -> ScanReport {
        self.report(ScanOutcome::InteriorCorruption {
            valid_prefix_end: self.committed_group_end,
            corrupt_offset,
        })
    }
}

/// Scans an open journal and validates its source fingerprint.
pub(crate) fn scan_file(
    file: &File,
    expected_source: Option<FileFingerprint>,
) -> io::Result<ScanReport> {
    let file_len = file.metadata()?.len();
    let header_len = usize::try_from(file_len.min(HEADER_BYTES as u64))
        .map_err(|_| io::Error::other("journal header exceeds address space"))?;
    let mut header_bytes = vec![0_u8; header_len];
    if !header_bytes.is_empty() {
        read_exact_at(file, 0, &mut header_bytes)?;
    }
    let header = decode_header(&header_bytes).map_err(JournalStatus::into_io)?;
    if header.source != expected_source {
        return Err(JournalStatus::SourceMismatch.into_io());
    }
    scan_records(file, file_len)
}

fn scan_records(file: &File, file_len: u64) -> io::Result<ScanReport> {
    let mut progress = Progress::new();
    let mut expected_seq = 1_u64;
    let mut open: Option<OpenGroup> = None;
    let mut seen_groups = HashSet::new();
    let mut position = HEADER_BYTES as u64;
    loop {
        if position == file_len {
            return Ok(if open.is_some() {
                progress.truncated(file_len)
            } else {
                progress.report(ScanOutcome::Clean)
            });
        }
        if file_len - position < RECORD_HEADER_BYTES as u64 {
            return Ok(progress.truncated(file_len));
        }
        let mut raw = [0_u8; RECORD_HEADER_BYTES];
        read_exact_at(file, position, &mut raw)?;
        let header = match decode_record_header(&raw, position) {
            Ok(header) => header,
            Err(JournalStatus::HeaderChecksumMismatch) => {
                return classify_header_crc(file, file_len, position, open, progress);
            }
            Err(JournalStatus::FrameTooLarge { payload_len, .. }) => {
                return Err(JournalStatus::FrameTooLarge {
                    offset: position,
                    payload_len,
                }
                .into_io());
            }
            Err(_) => return Ok(progress.interior(position)),
        };
        if header.journal_seq != expected_seq
            || !valid_group_header(&header, open, &seen_groups, &progress)
        {
            return Ok(progress.interior(position));
        }
        let Some(end) = frame_end(position, &header) else {
            return Ok(progress.interior(position));
        };
        if end > file_len {
            return Ok(progress.truncated(file_len));
        }
        let payload_offset = position
            .checked_add(RECORD_HEADER_BYTES as u64)
            .ok_or_else(|| io::Error::other("journal payload offset overflow"))?;
        if !payload_crc_matches(file, &raw, &header, payload_offset)? {
            return classify_payload_crc(file, file_len, position, end, &header, open, progress);
        }
        if accept_frame(&header, end, &mut open, &mut seen_groups, &mut progress).is_err() {
            return Ok(progress.interior(position));
        }
        let Some(next_seq) = expected_seq.checked_add(1) else {
            return Ok(progress.interior(position));
        };
        expected_seq = next_seq;
        position = end;
    }
}

fn valid_group_header(
    header: &RecordHeader,
    open: Option<OpenGroup>,
    seen_groups: &HashSet<u64>,
    progress: &Progress,
) -> bool {
    if let Some(group) = open {
        return header.tx_flags & TX_START == 0
            && header.record_kind == group.kind
            && header.tx_group_id == group.group_id
            && header.doc_rev == group.doc_rev
            && header.shard_index == group.next_shard;
    }
    if header.tx_flags & TX_START == 0
        || header.shard_index != 0
        || seen_groups.contains(&header.tx_group_id)
    {
        return false;
    }
    match header.record_kind {
        KIND_CHECKPOINT => progress.doc_group_count == 0,
        KIND_TX_SHARD => {
            if progress.doc_group_count == 0 {
                header.doc_rev != 0
            } else {
                progress.committed_doc_rev.checked_add(1) == Some(header.doc_rev)
            }
        }
        _ => true,
    }
}

fn accept_frame(
    header: &RecordHeader,
    end: u64,
    open: &mut Option<OpenGroup>,
    seen_groups: &mut HashSet<u64>,
    progress: &mut Progress,
) -> Result<(), ()> {
    progress.physical_valid_end = end;
    let completes = header.tx_flags & TX_END != 0;
    if let Some(group) = open.as_mut() {
        if completes {
            commit(header, end, progress);
            *open = None;
        } else {
            group.next_shard = group.next_shard.checked_add(1).ok_or(())?;
        }
        return Ok(());
    }
    seen_groups.insert(header.tx_group_id);
    progress.max_tx_group_id = progress.max_tx_group_id.max(header.tx_group_id);
    if completes {
        commit(header, end, progress);
    } else {
        *open = Some(OpenGroup {
            kind: header.record_kind,
            doc_rev: header.doc_rev,
            group_id: header.tx_group_id,
            next_shard: 1,
        });
    }
    Ok(())
}

fn commit(header: &RecordHeader, end: u64, progress: &mut Progress) {
    progress.committed_group_end = end;
    progress.committed_sequence = header.journal_seq;
    if header.record_kind == KIND_CHECKPOINT || header.record_kind == KIND_TX_SHARD {
        progress.committed_doc_rev = header.doc_rev;
        progress.doc_group_count += 1;
    }
}

fn classify_payload_crc(
    file: &File,
    file_len: u64,
    position: u64,
    end: u64,
    header: &RecordHeader,
    open: Option<OpenGroup>,
    progress: Progress,
) -> io::Result<ScanReport> {
    if end == file_len {
        return Ok(progress.truncated(file_len));
    }
    let uncommitted = open.is_some() || header.tx_flags & TX_END == 0;
    if !uncommitted {
        return Ok(progress.interior(position));
    }
    let expected = match open {
        Some(group) => {
            if header.tx_flags & TX_END != 0 {
                None
            } else {
                let Some(next_shard) = header.shard_index.checked_add(1) else {
                    return Ok(progress.interior(position));
                };
                Some(GroupExpectation {
                    group_id: group.group_id,
                    kind: group.kind,
                    doc_rev: group.doc_rev,
                    next_shard,
                })
            }
        }
        None => Some(GroupExpectation {
            group_id: header.tx_group_id,
            kind: header.record_kind,
            doc_rev: header.doc_rev,
            next_shard: 1,
        }),
    };
    let Some(first_seq) = header.journal_seq.checked_add(1) else {
        return Ok(progress.interior(position));
    };
    let following = analyze_following(file, file_len, end, expected, None, Some(first_seq))?;
    Ok(if following_is_interior(&following) {
        progress.interior(position)
    } else {
        progress.truncated(file_len)
    })
}

fn classify_header_crc(
    file: &File,
    file_len: u64,
    position: u64,
    open: Option<OpenGroup>,
    progress: Progress,
) -> io::Result<ScanReport> {
    let probe = find_next_valid_frame(file, file_len, position.saturating_add(1))?;
    let Some(probe) = probe else {
        if file_len.saturating_sub(position) <= RESYNC_WINDOW_BYTES {
            return Ok(progress.truncated(file_len));
        }
        return Ok(progress.interior(position));
    };
    let header = probe.header;
    let expected = match open {
        Some(group) => {
            if header.tx_flags & TX_START != 0
                || header.record_kind != group.kind
                || header.tx_group_id != group.group_id
                || header.doc_rev != group.doc_rev
                || header.shard_index <= group.next_shard
            {
                return Ok(progress.interior(position));
            }
            GroupExpectation {
                group_id: group.group_id,
                kind: group.kind,
                doc_rev: group.doc_rev,
                next_shard: header.shard_index,
            }
        }
        None => {
            if header.tx_flags & TX_START != 0 || header.shard_index == 0 {
                return Ok(progress.interior(position));
            }
            GroupExpectation {
                group_id: header.tx_group_id,
                kind: header.record_kind,
                doc_rev: header.doc_rev,
                next_shard: header.shard_index,
            }
        }
    };
    let following = analyze_following(
        file,
        file_len,
        probe.offset,
        Some(expected),
        Some(probe),
        None,
    )?;
    Ok(if following_is_interior(&following) {
        progress.interior(position)
    } else {
        progress.truncated(file_len)
    })
}

fn following_is_interior(following: &Following) -> bool {
    following.different_group || following.sequence_broken || following.trailing_invalid
}
