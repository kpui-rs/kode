// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic KODEJ03 framing, crash-recovery, and fault-injection matrix.

use std::fs::{self, File};
use std::io;

use crate::buffer::piece_table::PieceTable;
use crate::{
    ByteOffset, DocumentId, DocumentRevision, Edit, RecoveryError, RecoveryId, RecoveryStream,
    SaveFaults, SaveOutcome, TextBuffer,
};

use super::crc32c::{Crc32c, crc32c};
use super::frame::{
    HEADER_BYTES, KIND_CHECKPOINT, KIND_TX_SHARD, RECORD_HEADER_BYTES, RecordHeader, TX_END,
    TX_START, decode_record_header, encode_header, write_record,
};
use super::scan::{ScanOutcome, scan_file};
use super::status::JournalStatus;
use super::test_support::*;
use super::{
    AppendBasis, AppendHooks, CheckpointDegradedError, append_wal, append_wal_file_with_base,
    append_wal_with, clear_wal, journal_path, load_wal, rewrite_checkpoint_for_save,
    rewrite_checkpoint_for_save_with,
};

#[test]
fn crc32c_rfc_vector_and_streaming_match() {
    assert_eq!(crc32c(b"123456789"), 0xE306_9283);
    assert_eq!(crc32c(b""), 0);
    let mut hasher = Crc32c::new();
    hasher.update(b"1234");
    hasher.update(b"56789");
    assert_eq!(hasher.finalize(), 0xE306_9283);
}

#[test]
fn wire_incomplete_initial_header_is_preserved_and_rejected() {
    let directory = TempDir::new();
    let doc = directory.file("doc.txt");
    let id = DocumentId::new(9_001);
    let journal = ok(journal_path(&doc, id));
    let header = encode_header(None);
    for length in [0_usize, 1, 7, 8, 20, HEADER_BYTES - 1] {
        write(&journal, &header[..length]);
        let before = read(&journal);
        let mut table = ok(PieceTable::from_text(""));
        let error = io_err(load_wal(&doc, id, None, &mut table));
        assert_eq!(status_of(&error), Some(JournalStatus::IncompleteHeader));
        let current = ok(PieceTable::from_text("x"));
        let error = io_err(append_wal(
            &doc,
            id,
            None,
            DocumentRevision::new(1),
            &[Edit::new(ByteOffset(0), ByteOffset(0), "x")],
            &current,
        ));
        assert_eq!(status_of(&error), Some(JournalStatus::IncompleteHeader));
        assert_eq!(read(&journal), before);
    }
}

#[test]
fn legacy_kodej02_is_detected_and_never_overwritten() {
    let directory = TempDir::new();
    let doc = directory.file("doc.txt");
    let id = DocumentId::new(9_002);
    let journal = ok(journal_path(&doc, id));
    let mut bytes = b"KODEJ02\0".to_vec();
    bytes.extend_from_slice(&[0_u8; 44]);
    write(&journal, &bytes);
    let before = read(&journal);
    let file = ok(File::open(&journal));
    let error = io_err(scan_file(&file, None));
    assert_eq!(status_of(&error), Some(JournalStatus::LegacyV2Detected));
    let mut table = ok(PieceTable::from_text(""));
    let error = io_err(load_wal(&doc, id, None, &mut table));
    assert_eq!(status_of(&error), Some(JournalStatus::LegacyV2Detected));
    let current = ok(PieceTable::from_text("x"));
    let error = io_err(append_wal(
        &doc,
        id,
        None,
        DocumentRevision::new(1),
        &[Edit::new(ByteOffset(0), ByteOffset(0), "x")],
        &current,
    ));
    assert_eq!(status_of(&error), Some(JournalStatus::LegacyV2Detected));
    let error = io_err(rewrite_checkpoint_for_save(
        &doc,
        id,
        None,
        DocumentRevision::new(1),
        "replacement",
    ));
    assert_eq!(status_of(&error), Some(JournalStatus::LegacyV2Detected));
    let error = io_err(clear_wal(&doc, id));
    assert_eq!(status_of(&error), Some(JournalStatus::LegacyV2Detected));
    assert_eq!(read(&journal), before);
}

fn assert_corrupt_shard_rolls_back(id: DocumentId, shard: usize) {
    let (_directory, doc, journal, _huge) = large_case(id, Some(shard));
    let before = read(&journal);
    let report = scan(&journal);
    assert!(matches!(report.outcome, ScanOutcome::TruncatedTail { .. }));
    assert_eq!(load_text(&doc, id, "base"), ("base".to_string(), 1));
    assert_eq!(read(&journal), before);
}

#[test]
fn j02_corrupt_first_shard_rolls_back_to_committed_baseline() {
    assert_corrupt_shard_rolls_back(DocumentId::new(9_101), 0);
}

#[test]
fn j03_corrupt_middle_shard_rolls_back_to_committed_baseline() {
    assert_corrupt_shard_rolls_back(DocumentId::new(9_102), 1);
}

#[test]
fn j04_corrupt_final_shard_rolls_back_to_committed_baseline() {
    assert_corrupt_shard_rolls_back(DocumentId::new(9_103), 2);
}

#[test]
fn j05_complete_multi_shard_transaction_replays_intact() {
    let (_directory, doc, journal, huge) = large_case(DocumentId::new(9_104), None);
    let report = scan(&journal);
    assert_eq!(report.outcome, ScanOutcome::Clean);
    assert_eq!(report.doc_group_count, 2);
    assert_eq!(load_text(&doc, DocumentId::new(9_104), "base"), (huge, 2));
}

#[test]
fn j06_truncated_tail_group_never_resurrects_after_new_append() {
    let directory = TempDir::new();
    let doc = directory.file("doc.txt");
    let id = DocumentId::new(9_105);
    let journal = ok(journal_path(&doc, id));
    let mut bytes = encode_header(None).to_vec();
    let seq = append_group(&mut bytes, KIND_CHECKPOINT, 1, 1, 1, b"base");
    let abandoned = delta(0, 4, "ABANDONED");
    let header = RecordHeader {
        record_kind: KIND_TX_SHARD,
        tx_flags: TX_START,
        journal_seq: seq,
        doc_rev: 2,
        tx_group_id: 2,
        shard_index: 0,
        payload_len: abandoned.len() as u64,
    };
    ok(write_record(&mut bytes, &header, &abandoned));
    write(&journal, &bytes);
    let current = ok(PieceTable::from_text("fresh"));
    ok(append_wal(
        &doc,
        id,
        None,
        DocumentRevision::new(2),
        &[Edit::new(ByteOffset(0), ByteOffset(4), "fresh")],
        &current,
    ));
    assert_eq!(load_text(&doc, id, "base"), ("fresh".to_string(), 2));
    let after = read(&journal);
    assert!(!after.windows(9).any(|window| window == b"ABANDONED"));
}

#[test]
fn j11_checkpoint_replace_failure_preserves_old_journal() {
    let directory = TempDir::new();
    let doc = directory.file("doc.txt");
    let id = DocumentId::new(9_106);
    let journal = ok(journal_path(&doc, id));
    ok(rewrite_checkpoint_for_save(
        &doc,
        id,
        None,
        DocumentRevision::new(1),
        "old",
    ));
    let before = read(&journal);
    let error = io_err(rewrite_checkpoint_for_save_with(
        &doc,
        id,
        None,
        DocumentRevision::new(2),
        "new",
        &fail_replace,
    ));
    assert_eq!(error.kind(), io::ErrorKind::Other);
    assert_eq!(read(&journal), before);
    let parent = ok(journal.parent().ok_or("journal has no parent"));
    for entry in ok(fs::read_dir(parent)) {
        let name = ok(entry).file_name().to_string_lossy().into_owned();
        assert!(!name.contains(".kode-j03-"), "leftover temp file {name}");
    }
}

#[test]
fn j12_delta_survives_checkpoint_failure() {
    let directory = TempDir::new();
    let doc = directory.file("doc.txt");
    let id = DocumentId::new(9_107);
    let journal = ok(journal_path(&doc, id));
    let current = ok(PieceTable::from_text("changed"));
    ok(append_wal_with(
        &doc,
        id,
        None,
        DocumentRevision::new(1),
        &[Edit::new(ByteOffset(0), ByteOffset(3), "changed")],
        &current,
        AppendHooks {
            compaction_threshold_bytes: 1,
            replace: &fail_replace,
        },
    ));
    assert!(journal.exists());
    assert_eq!(load_text(&doc, id, "old"), ("changed".to_string(), 1));
}

#[test]
fn j12b_checkpoint_failure_is_typed_after_the_delta_is_durable() {
    let directory = TempDir::new();
    let doc = directory.file("doc.txt");
    let id = DocumentId::new(9_107);
    let journal = ok(journal_path(&doc, id));
    let current = ok(PieceTable::from_text("changed"));
    let error = io_err(append_wal_file_with_base(
        journal,
        None,
        AppendBasis {
            base_revision: Some(DocumentRevision::INITIAL),
            strict_checkpoint: true,
        },
        DocumentRevision::new(1),
        &[Edit::new(ByteOffset(0), ByteOffset(3), "changed")],
        &current,
        AppendHooks {
            compaction_threshold_bytes: 1,
            replace: &fail_replace,
        },
    ));
    assert!(
        error
            .get_ref()
            .and_then(|source| source.downcast_ref::<CheckpointDegradedError>())
            .is_some()
    );
    assert_eq!(load_text(&doc, id, "old"), ("changed".to_string(), 1));
}

#[test]
fn j15_production_recovery_requires_manual_decision_and_preserves_artifact() {
    let directory = TempDir::new();
    let doc = directory.file("doc.txt");
    let root = directory.file("recovery");
    let id = DocumentId::new(9_108);
    let stream = ok(RecoveryStream::open_with_root(
        &root,
        &doc,
        id,
        RecoveryId::from_bytes([0x15; 16]),
    ));
    let journal = stream.journal_path();
    let mut bytes = encode_header(None).to_vec();
    let mut seq = append_group(&mut bytes, KIND_CHECKPOINT, 1, 1, 1, b"base");
    seq = append_group(&mut bytes, KIND_TX_SHARD, 2, 2, seq, &delta(0, 4, "two"));
    let _ = append_group(&mut bytes, KIND_TX_SHARD, 3, 3, seq, &delta(0, 3, "three"));
    write(&journal, &bytes);
    let spans = spans(&bytes);
    flip(&journal, spans[1].0 + RECORD_HEADER_BYTES);
    let before = read(&journal);
    let report = scan(&journal);
    assert!(matches!(
        report.outcome,
        ScanOutcome::InteriorCorruption { .. }
    ));

    let mut table = ok(PieceTable::from_text("base"));
    let error = match stream.recover_report(&mut table) {
        Ok(report) => panic!("unexpected partial recovery: {report:?}"),
        Err(error) => error,
    };
    match error {
        RecoveryError::ManualRecoveryRequired {
            artifact,
            valid_prefix_end,
            corrupt_offset,
        } => {
            assert_eq!(artifact, journal);
            assert_eq!(valid_prefix_end, spans[0].1 as u64);
            assert_eq!(corrupt_offset, spans[1].0 as u64);
        }
        other => panic!("expected manual recovery, got {other:?}"),
    }
    assert_eq!(ok(table.read_text()), "base");

    let current = ok(PieceTable::from_text("four"));
    let error = match stream.append_transaction(
        DocumentRevision::new(4),
        &[Edit::new(ByteOffset(0), ByteOffset(4), "four")],
        &current,
    ) {
        Ok(_) => panic!("corrupt journal accepted an append"),
        Err(error) => error,
    };
    assert!(matches!(
        error,
        RecoveryError::ManualRecoveryRequired { .. }
    ));
    assert_eq!(read(&journal), before);
}

#[test]
fn j16_forged_huge_lengths_are_rejected_before_allocation() {
    for payload_len in [u64::MAX, 1_u64 << 40] {
        let directory = TempDir::new();
        let doc = directory.file("doc.txt");
        let id = DocumentId::new(9_109);
        let journal = ok(journal_path(&doc, id));
        let mut bytes = encode_header(None).to_vec();
        let header = RecordHeader {
            record_kind: KIND_TX_SHARD,
            tx_flags: TX_START | TX_END,
            journal_seq: 1,
            doc_rev: 1,
            tx_group_id: 1,
            shard_index: 0,
            payload_len,
        };
        bytes.extend_from_slice(&header.encode());
        write(&journal, &bytes);
        let before = read(&journal);
        let file = ok(File::open(&journal));
        let error = io_err(scan_file(&file, None));
        assert!(matches!(
            status_of(&error),
            Some(JournalStatus::FrameTooLarge {
                payload_len: found,
                ..
            }) if found == payload_len
        ));
        let mut table = ok(PieceTable::from_text(""));
        let error = io_err(load_wal(&doc, id, None, &mut table));
        assert!(matches!(
            status_of(&error),
            Some(JournalStatus::FrameTooLarge { .. })
        ));
        assert_eq!(read(&journal), before);
    }
}

#[test]
fn wire_large_payload_shards_share_one_group() {
    let id = DocumentId::new(9_110);
    let (_directory, doc, journal, huge) = large_case(id, None);
    let bytes = read(&journal);
    let spans = spans(&bytes);
    assert!(spans.len() >= 4);
    for (expected_shard, (index, (start, _))) in spans.iter().enumerate().skip(1).enumerate() {
        let mut raw = [0_u8; RECORD_HEADER_BYTES];
        raw.copy_from_slice(&bytes[*start..*start + RECORD_HEADER_BYTES]);
        let header = ok(decode_record_header(&raw, *start as u64));
        assert_eq!(header.record_kind, KIND_TX_SHARD);
        assert_eq!(header.tx_group_id, 2);
        assert_eq!(header.doc_rev, 2);
        assert_eq!(header.shard_index, ok(u32::try_from(expected_shard)));
        if index == 1 {
            assert_ne!(header.tx_flags & TX_START, 0);
        }
        if index + 1 == spans.len() {
            assert_ne!(header.tx_flags & TX_END, 0);
        }
    }
    let report = scan(&journal);
    assert_eq!(report.doc_group_count, 2);
    assert_eq!(load_text(&doc, id, "base"), (huge, 2));
}

#[test]
fn p14_large_checkpoint_replays_through_bounded_pieces() {
    let directory = TempDir::new();
    let doc = directory.file("doc.txt");
    let root = directory.file("recovery");
    let stream = ok(RecoveryStream::open_with_root(
        &root,
        &doc,
        DocumentId::new(9_111),
        RecoveryId::from_bytes([0x14; 16]),
    ));
    let journal = stream.journal_path();
    let huge = "a🦀".repeat(1_000_000);
    let table = ok(PieceTable::from_text(&huge));
    ok(super::checkpoint::write_checkpoint_table(
        &journal,
        None,
        DocumentRevision::new(1),
        &table,
        &super::checkpoint::replace_journal,
    ));

    let mut recovered = ok(PieceTable::from_text(""));
    let report = ok(stream.recover_report(&mut recovered));
    assert_eq!(report.revision().raw(), 1);
    assert_eq!(ok(recovered.read_text()), huge);
}

#[test]
fn p02_edit_after_completed_save_replays() {
    let directory = TempDir::new();
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(9_201);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    assert!(matches!(ok(buffer.save()), SaveOutcome::Committed { .. }));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "c"));
    drop(buffer);
    let recovered = ok(TextBuffer::open_recovering(&path, id));
    assert_eq!(ok(recovered.read_text()), "c");
    assert_eq!(recovered.revision().raw(), 2);
}

#[test]
fn p02_post_save_checkpoint_then_delta_replays() {
    let directory = TempDir::new();
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(9_202);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    let session = ok(buffer.begin_save());
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "c"));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "d"));
    let completion = session.publish(&SaveFaults::default());
    assert!(matches!(
        ok(buffer.complete_save(completion)),
        SaveOutcome::Committed { .. }
    ));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "e"));
    drop(buffer);
    let recovered = ok(TextBuffer::open_recovering(&path, id));
    assert_eq!(ok(recovered.read_text()), "e");
    assert_eq!(recovered.revision().raw(), 4);
}

#[test]
fn p03_truncated_record_header_never_skips_unvalidated_bytes() {
    let directory = TempDir::new();
    let doc = directory.file("doc.txt");
    let id = DocumentId::new(9_203);
    let journal = ok(journal_path(&doc, id));
    let mut bytes = encode_header(None).to_vec();
    let _ = append_group(&mut bytes, KIND_TX_SHARD, 1, 1, 1, &delta(0, 1, "xyz"));
    write(&journal, &bytes);
    let full = read(&journal);
    let first_end = spans(&full)[0].1;
    for cut in HEADER_BYTES + 1..first_end {
        write(&journal, &full[..cut]);
        let report = scan(&journal);
        match report.outcome {
            ScanOutcome::TruncatedTail {
                committed_group_end,
                discarded_tail_bytes,
            } => {
                assert_eq!(committed_group_end, HEADER_BYTES as u64);
                assert_eq!(discarded_tail_bytes, (cut - HEADER_BYTES) as u64);
            }
            other => panic!("cut {cut} produced {other:?}"),
        }
        assert!(report.physical_valid_end <= cut as u64);
    }
}
