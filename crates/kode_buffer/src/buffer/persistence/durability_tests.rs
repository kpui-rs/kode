// @author kongweiguang
#![deny(unsafe_code)]

//! Round 3 production-path regression tests for discovery and durability.

use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;

use super::durability_support::*;
use crate::buffer::persistence::save::{is_recovery_required, is_target_mismatch};
use crate::{
    BufferError, ByteOffset, DiscardIntent, DocumentId, RecoveryError, RecoveryId, RecoveryStream,
    SaveFaultPoint, SaveFaults, SaveOutcome, SavePhase, TextBuffer, TextEncoding, UndoTree,
};

#[test]
fn p0a_dual_crash_candidates_are_all_surfaced() {
    let directory = TestDir::new("dual-discovery");
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(9_001);
    let first_id = RecoveryId::from_bytes([1; 16]);
    let second_id = RecoveryId::from_bytes([2; 16]);
    let first = ok(RecoveryStream::open(&target, id, first_id));
    let second = ok(RecoveryStream::open(&target, id, second_id));
    append(&first, 1, "a", "b");
    append(&second, 1, "a", "c");
    drop(first);
    drop(second);

    let candidates = ok(RecoveryStream::discover(&target, id));
    assert_eq!(candidates.len(), 2);
    assert!(
        candidates
            .iter()
            .any(|candidate| candidate.recovery_id() == first_id)
    );
    assert!(
        candidates
            .iter()
            .any(|candidate| candidate.recovery_id() == second_id)
    );
    assert!(candidates.iter().all(|candidate| !candidate.is_locked()));
    assert!(matches!(
        RecoveryStream::open_existing(&target, id),
        Err(RecoveryError::RecoveryRequired)
    ));
    assert!(matches!(
        TextBuffer::open_recovering(&target, id),
        Err(BufferError::RecoveryRequired)
    ));
}

#[test]
fn p0b_streaming_sync_failure_is_indeterminate_then_exact_retry() {
    let directory = TestDir::new("streaming-indeterminate");
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(9_002);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    let stream = ok(buffer.ensure_recovery());
    stream.fail_next_append_sync();
    let huge = "a🦀".repeat(1_000_000);
    let expected = format!("{huge}a");

    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(0), &huge));
    assert_eq!(buffer.revision().raw(), 1);
    assert_eq!(ok(buffer.read_text()), expected);
    assert_eq!(buffer.durable_revision().raw(), 0);
    assert!(buffer.checkpoint_degraded());
    assert!(buffer.pending_streaming_retry.is_some());
    assert!(buffer.flush_recovery().is_err());
    let journal = stream.journal_path();
    let committed_len = ok(fs::metadata(&journal)).len();

    ok(buffer.retry_recovery());
    assert_eq!(buffer.durable_revision().raw(), 1);
    assert!(!buffer.checkpoint_degraded());
    assert!(buffer.pending_streaming_retry.is_none());
    assert_eq!(ok(fs::metadata(&journal)).len(), committed_len);
    drop(buffer);
    drop(stream);

    let mut recovered = ok(TextBuffer::open_recovering(&path, id));
    assert_eq!(ok(recovered.read_text()), expected);
    let mut history = UndoTree::new();
    assert!(ok(history.undo_recovered(&mut recovered)));
    assert_eq!(ok(recovered.read_text()), "a");
    assert!(!recovered.is_dirty());
}

#[test]
fn p0c_substitution_is_caught_and_backup_mismatch_is_preserved() {
    let directory = TestDir::new("publication-substitution");
    let target = directory.file("doc.txt");
    let substituted = directory.file("substituted.txt");
    ok(fs::write(&target, b"old"));
    let expected = ok(super::save::target_identity(&target));
    let candidate = directory.file("candidate.tmp");
    let mut owner = ok(super::save::OwnedTempFile::create_at(&candidate));
    ok(owner.file_mut().and_then(|file| file.write_all(b"new")));

    let result = owner.publish_with(&target, expected, |target, source, expected| {
        fs::rename(target, &substituted)?;
        fs::write(target, b"foreign")?;
        crate::buffer::mmap_win32::replace_file(target, source, expected)
    });
    assert!(
        result.as_ref().err().is_some_and(is_target_mismatch),
        "result: {result:?}"
    );
    assert_eq!(ok(fs::read(&target)), b"foreign");
    assert_eq!(ok(fs::read(&substituted)), b"old");

    let target = directory.file("backup.txt");
    ok(fs::write(&target, b"old-backup"));
    let expected = ok(super::save::target_identity(&target));
    let candidate = directory.file("backup-candidate.tmp");
    let mut owner = ok(super::save::OwnedTempFile::create_at(&candidate));
    ok(owner
        .file_mut()
        .and_then(|file| file.write_all(b"new-backup")));
    let mut publication = ok(owner.publish(&target, super::save::PublishMode::Replace, expected));
    let backup = publication
        .backup_path()
        .map(PathBuf::from)
        .unwrap_or_default();
    ok(fs::write(&backup, b"foreign-backup"));
    let result = publication.commit();
    assert!(result.as_ref().err().is_some_and(is_recovery_required));
    assert_eq!(ok(fs::read(&backup)), b"foreign-backup");
}

#[test]
fn p0c_editable_snapshot_keeps_handle_and_logical_target() {
    let directory = TestDir::new("snapshot-handle");
    let path = directory.file("live.txt");
    ok(fs::write(&path, b"live"));
    let mut buffer = ok(TextBuffer::open_live_read_only(&path));
    let created = ok(buffer.create_editable_snapshot());
    let backing = buffer
        .backing_fingerprint()
        .unwrap_or_else(|| panic!("missing backing ID"));
    assert_eq!(buffer.backing_path(), Some(created.as_path()));
    let moved = directory.file("moved.base");
    ok(fs::rename(&created, &moved));
    ok(fs::write(&created, b"foreign"));

    assert_eq!(ok(buffer.read_text()), "live");
    assert_eq!(buffer.backing_fingerprint(), Some(backing));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(4), "new"));
    assert!(matches!(ok(buffer.save()), SaveOutcome::Committed { .. }));
    assert_eq!(ok(fs::read(&path)), b"new");
    assert_eq!(ok(fs::read(&created)), b"foreign");
    assert_eq!(ok(fs::read(&moved)), b"live");
}

#[test]
fn p0d_wal_only_discard_never_resurrects() {
    let directory = TestDir::new("wal-only-discard");
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(9_004);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    ok(buffer.flush_recovery());
    let stream = buffer
        .recovery_stream
        .as_ref()
        .map(std::sync::Arc::clone)
        .unwrap_or_else(|| panic!("missing stream"));
    let old_id = stream.recovery_id();
    let manifest = stream.manifest();
    let intent = DiscardIntent::new(
        old_id,
        ok(stream.next_operation()),
        manifest.active_generation(),
        manifest.saved_rev(),
        manifest.saved_history_state(),
    );
    ok(stream.invalidate_append_cache());
    ok(super::journal::append_discard_intent_file_with_source(
        &stream.journal_path(),
        &intent,
        manifest.baseline(),
    ));
    drop(buffer);
    drop(stream);

    assert!(matches!(
        RecoveryStream::open(&path, id, old_id),
        Err(RecoveryError::Discarded)
    ));
    let mut recovered = ok(TextBuffer::open_recovering(&path, id));
    let fresh_id = recovered
        .recovery_stream
        .as_ref()
        .map(|stream| stream.recovery_id())
        .unwrap_or_else(|| panic!("missing fresh stream"));
    assert_ne!(fresh_id, old_id);
    assert_eq!(ok(recovered.read_text()), "a");
    assert!(matches!(
        ok(recovered.save()),
        SaveOutcome::Committed { .. }
    ));
    ok(recovered.apply_edit(ByteOffset(0), ByteOffset(1), "c"));
    assert!(matches!(
        ok(recovered.save()),
        SaveOutcome::Committed { .. }
    ));
    drop(recovered);

    let restarted = ok(TextBuffer::open_recovering(&path, id));
    assert_eq!(ok(restarted.read_text()), "c");
}

#[test]
fn p0g_external_reload_rejects_stale_history() {
    let directory = TestDir::new("reload-history");
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let mut buffer = ok(TextBuffer::open(&path));
    let mut history = UndoTree::new();
    let transaction =
        crate::EditTransaction::single(buffer.revision(), ByteOffset(1), ByteOffset(1), "b");
    ok(history.apply(&mut buffer, transaction));
    let _ = buffer.mark_saved_current();
    ok(fs::write(&path, b"XY"));
    let _ = ok(buffer.check_external_change());
    let before = (
        buffer.revision(),
        ok(buffer.read_text()),
        buffer.is_dirty(),
        buffer.source_generation(),
    );

    assert!(matches!(
        history.undo(&mut buffer),
        Err(BufferError::StaleHistory)
    ));
    let transaction =
        crate::EditTransaction::single(buffer.revision(), ByteOffset(0), ByteOffset(0), "z");
    assert!(matches!(
        history.apply(&mut buffer, transaction),
        Err(BufferError::StaleHistory)
    ));
    assert_eq!(
        (
            buffer.revision(),
            ok(buffer.read_text()),
            buffer.is_dirty(),
            buffer.source_generation(),
        ),
        before
    );
}

#[test]
fn p0h_manifest_failures_reconcile_authoritative_disk_state() {
    let directory = TestDir::new("manifest-phases");
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(9_007);
    let stream = ok(RecoveryStream::open(
        &target,
        id,
        RecoveryId::from_bytes([7; 16]),
    ));
    append(&stream, 1, "a", "b");
    let expected = directory.file("expected.txt");
    ok(fs::write(&expected, b"b"));
    let intent = make_intent(&stream, 1, digest(&expected));

    stream.fail_next_manifest_dir_sync();
    let guard = ok(stream.begin_publication());
    let result = guard.persist_save_intent(&intent);
    assert!(matches!(
        result,
        Err(RecoveryError::ManifestDurabilityUncertain)
    ));
    drop(guard);
    let disk = ok(super::manifest::read_manifest(
        &stream.paths().manifest_path(),
    ))
    .unwrap_or_else(|| panic!("missing manifest"));
    assert_eq!(stream.manifest(), disk);
    assert!(disk.pending_save().is_some());

    let next = make_intent(&stream, 1, digest(&expected));
    stream.fail_next_manifest_backup_cleanup();
    let guard = ok(stream.begin_publication());
    let result = guard.persist_save_intent(&next);
    assert!(matches!(
        result,
        Err(RecoveryError::ManifestBackupCleanup(_))
    ));
    drop(guard);
    let disk = ok(super::manifest::read_manifest(
        &stream.paths().manifest_path(),
    ))
    .unwrap_or_else(|| panic!("missing manifest"));
    assert_eq!(stream.manifest(), disk);
    assert!(ok(stream.next_operation()).raw() > next.save_operation_id().raw());
}

#[test]
fn p03_uncertain_dirty_includes_metadata_changes() {
    let directory = TestDir::new("uncertain-metadata");
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let mut buffer = ok(TextBuffer::open(&path));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    let session = ok(buffer.begin_save());
    buffer.set_encoding(TextEncoding::Utf16Le);
    buffer.set_has_bom(true);
    let completion = session.publish(&SaveFaults::at(SaveFaultPoint::AfterReplaceBeforeDirSync));
    let outcome = ok(buffer.complete_save(completion));

    match outcome {
        SaveOutcome::CommittedDurabilityUncertain { dirty, .. } => assert!(dirty),
        other => panic!("unexpected outcome: {other:?}"),
    }
    assert!(buffer.is_dirty());
    assert_eq!(buffer.save_phase(), SavePhase::RemapPending);
}

/// Verifies the WAL handle boundary at the synchronous or asynchronous platform boundary.
#[test]
fn p04_wal_handle_guarantee_precedes_durable_ack() {
    let directory = TestDir::new("wal-handle-guarantee");
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let mut buffer = ok(TextBuffer::open(&path));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    ok(buffer.apply_edit(ByteOffset(1), ByteOffset(1), "c"));
    ok(buffer.flush_recovery());
    let stream = buffer
        .recovery_stream
        .as_ref()
        .map(std::sync::Arc::clone)
        .unwrap_or_else(|| panic!("missing stream"));
    let journal = stream.journal_path();
    let before = buffer.durable_revision();
    let mut options = OpenOptions::new();
    options.write(true);
    let mutation = options.open(&journal).and_then(|mut file| {
        file.seek(SeekFrom::Start(60))?;
        file.write_all(b"Z")
    });

    #[cfg(windows)]
    {
        assert!(mutation.is_err());
        assert_eq!(buffer.durable_revision(), before);
        ok(buffer.apply_edit(ByteOffset(2), ByteOffset(2), "d"));
        ok(buffer.flush_recovery());
        assert!(buffer.durable_revision().raw() > before.raw());
    }
    #[cfg(unix)]
    {
        ok(mutation);
        let corrupted = ok(fs::read(&journal));
        ok(buffer.apply_edit(ByteOffset(2), ByteOffset(2), "d"));
        wait_degraded(&buffer);
        assert!(buffer.flush_recovery().is_err());
        assert_eq!(buffer.durable_revision(), before);
        assert_eq!(ok(fs::read(&journal)), corrupted);
    }
}

#[test]
fn p07_checkpoint_dir_sync_blocks_dependent_appends() {
    let directory = TestDir::new("checkpoint-dir-sync");
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let mut buffer = ok(TextBuffer::open(&path));
    let stream = ok(buffer.ensure_recovery());
    stream.set_compaction_threshold_for_test(1);
    stream.fail_next_checkpoint_dir_sync();
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    wait_degraded(&buffer);
    assert_eq!(buffer.durable_revision().raw(), 0);
    assert!(matches!(
        buffer.apply_edit(ByteOffset(1), ByteOffset(1), "c"),
        Err(BufferError::CheckpointDegraded)
    ));
    assert_eq!(buffer.revision().raw(), 1);

    ok(buffer.retry_recovery());
    assert_eq!(buffer.durable_revision().raw(), 1);
    assert!(!buffer.checkpoint_degraded());
    ok(buffer.apply_edit(ByteOffset(1), ByteOffset(1), "c"));
    ok(buffer.flush_recovery());
    assert_eq!(buffer.durable_revision().raw(), 2);
}

#[test]
fn foreign_completion_is_rejected_before_mutation() {
    let directory = TestDir::new("foreign-completion");
    let path_a = directory.file("a.txt");
    let path_b = directory.file("b.txt");
    ok(fs::write(&path_a, b"a"));
    ok(fs::write(&path_b, b"b"));
    let mut a = ok(TextBuffer::open(&path_a));
    let mut b = ok(TextBuffer::open(&path_b));
    let session_a = ok(a.begin_save());
    let _session_b = ok(b.begin_save());
    let completion = session_a.publish(&SaveFaults::default());
    let before = (
        b.revision(),
        ok(b.read_text()),
        b.is_dirty(),
        b.save_phase(),
        b.pending_completion.is_none(),
        b.is_remap_pending(),
    );

    assert!(matches!(
        b.complete_save(completion),
        Err(BufferError::CompletionIdentityMismatch)
    ));
    assert!(matches!(
        b.retry_remap(),
        Err(BufferError::CompletionIdentityMismatch)
    ));
    assert_eq!(
        (
            b.revision(),
            ok(b.read_text()),
            b.is_dirty(),
            b.save_phase(),
            b.pending_completion.is_none(),
            b.is_remap_pending(),
        ),
        before
    );
}
