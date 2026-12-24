// @author kongweiguang
#![deny(unsafe_code)]

//! Durable save/discard intent frames and validated intent payload reading.

use std::fs::{self, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::persistence::manifest::{
    DiscardIntent, SaveIntent, decode_discard_intent, decode_save_intent, encode_discard_intent,
    encode_save_intent,
};

use super::frame::{
    KIND_DISCARD_INTENT, KIND_SAVE_INTENT, RecordHeader, encode_header, read_exact_at,
    write_payload_shards,
};
use super::invalid_data;
use super::scan::ScanOutcome;
use super::scan_file_any;
use super::status::JournalStatus;

/// A validated intent attached to a committed scanner prefix.
#[derive(Clone, Debug)]
pub(super) enum IntentRecord {
    Save(SaveIntent),
    Discard(DiscardIntent),
}

/// Appends a save intent to an exact generation file and syncs it before returning.
pub(crate) fn append_save_intent_file(journal: &Path, intent: &SaveIntent) -> io::Result<PathBuf> {
    if intent.save_operation_id().raw() == 0 || intent.saved_history_state().raw() == 0 {
        return Err(invalid_data(
            "save intent contains a reserved zero identity",
        ));
    }
    let payload = encode_save_intent(intent);
    append_intent(
        journal,
        intent.old_baseline(),
        KIND_SAVE_INTENT,
        intent.saved_rev().raw(),
        &payload,
    )?;
    Ok(journal.to_path_buf())
}

/// Appends a discard barrier with the baseline needed for a newly created generation.
pub(crate) fn append_discard_intent_file_with_source(
    journal: &Path,
    intent: &DiscardIntent,
    source: Option<FileFingerprint>,
) -> io::Result<PathBuf> {
    if intent.save_operation_id().raw() == 0 || intent.saved_history_state().raw() == 0 {
        return Err(invalid_data(
            "discard intent contains a reserved zero identity",
        ));
    }
    let payload = encode_discard_intent(intent);
    append_intent(
        journal,
        source,
        KIND_DISCARD_INTENT,
        intent.saved_rev().raw(),
        &payload,
    )?;
    Ok(journal.to_path_buf())
}

fn append_intent(
    journal: &Path,
    source: Option<FileFingerprint>,
    kind: u8,
    doc_rev: u64,
    payload: &[u8],
) -> io::Result<()> {
    if let Some(parent) = journal.parent() {
        fs::create_dir_all(parent)?;
    }
    if journal.exists() {
        let mut file = OpenOptions::new().read(true).write(true).open(journal)?;
        let report = scan_file_any(&file)?;
        if report.source != source && kind == KIND_SAVE_INTENT {
            return Err(JournalStatus::SourceMismatch.into_io());
        }
        if report.last_discard_intent.is_some() {
            return Err(JournalStatus::DiscardedGeneration.into_io());
        }
        let (offset, truncate) = write_point(&report)?;
        let sequence = report
            .committed_sequence
            .checked_add(1)
            .ok_or_else(|| JournalStatus::InvalidRecord("journal sequence exhausted").into_io())?;
        let group = report.max_tx_group_id.checked_add(1).ok_or_else(|| {
            JournalStatus::InvalidRecord("journal group identifier exhausted").into_io()
        })?;
        if truncate {
            file.set_len(offset)?;
            file.sync_all()?;
        }
        file.seek(SeekFrom::Start(offset))?;
        write_payload_shards(&mut file, kind, doc_rev, group, sequence, payload)?;
        file.sync_all()
            .map_err(|_| JournalStatus::DurabilityUncertain.into_io())?;
        return Ok(());
    }
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(journal)?;
    file.write_all(&encode_header(source))?;
    write_payload_shards(&mut file, kind, doc_rev, 1, 1, payload)?;
    file.sync_all()
        .map_err(|_| JournalStatus::DurabilityUncertain.into_io())?;
    crate::buffer::mmap_win32::sync_parent_dir(journal)
        .map_err(|_| JournalStatus::DurabilityUncertain.into_io())
}

fn write_point(report: &super::scan::ScanReport) -> io::Result<(u64, bool)> {
    match report.outcome {
        ScanOutcome::Clean => Ok((report.committed_group_end, false)),
        ScanOutcome::TruncatedTail {
            committed_group_end,
            ..
        } => Ok((committed_group_end, true)),
        ScanOutcome::InteriorCorruption {
            valid_prefix_end,
            corrupt_offset,
        } => Err(JournalStatus::ManualRecoveryRequired {
            valid_prefix_end,
            corrupt_offset,
        }
        .into_io()),
    }
}

/// Reads and decodes one single-frame intent after its physical CRC was verified.
pub(super) fn read_intent(
    file: &fs::File,
    header: &RecordHeader,
    payload_offset: u64,
) -> io::Result<IntentRecord> {
    let length = usize::try_from(header.payload_len)
        .map_err(|_| invalid_data("intent payload exceeds address space"))?;
    if length > 64 * 1024 {
        return Err(invalid_data("intent payload exceeds the fixed ceiling"));
    }
    let mut payload = Vec::new();
    payload
        .try_reserve_exact(length)
        .map_err(|_| io::Error::other("intent payload allocation failed"))?;
    payload.resize(length, 0);
    read_exact_at(file, payload_offset, &mut payload)?;
    match header.record_kind {
        KIND_SAVE_INTENT => decode_save_intent(&payload).map(IntentRecord::Save),
        KIND_DISCARD_INTENT => decode_discard_intent(&payload).map(IntentRecord::Discard),
        _ => Err(invalid_data("record is not an intent")),
    }
}
