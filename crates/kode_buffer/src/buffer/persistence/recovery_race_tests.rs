// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 4 closure regressions for undo, budgets, snapshots, and recovery races.

use std::fs;
use std::path::Path;

use super::manifest::ContentDigest;
use super::durability_support::{TestDir, ok, wait_degraded};
#[cfg(unix)]
use crate::buffer::persistence::save::{is_recovery_required, target_identity};
use crate::{
    BufferError, ByteOffset, DocumentId, DocumentRevision, Edit, EditTransaction, RecoveryId,
    RecoveryStream, SaveFaultPoint, SaveFaults, SaveIntent, SaveOutcome, SavePhase, TextBuffer,
    TextEncoding, UndoTree,
};

fn digest(path: &Path) -> ContentDigest {
    let encoded = super::save::file_hash(path).unwrap_or_else(|| panic!("missing digest"));
    ContentDigest::new(encoded.hash, encoded.length)
}

fn typed(history: &mut UndoTree, buffer: &mut TextBuffer, at: u64, text: &str) {
    let transaction =
        EditTransaction::single(buffer.revision(), ByteOffset(at), ByteOffset(at), text);
    ok(history.apply(buffer, transaction));
}

#[test]
fn rw4_multi_transaction_undo_keeps_intermediate_state_dirty() {
    let directory = TestDir::new("multi-undo");
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(9_401);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    ok(buffer.apply_edit(ByteOffset(1), ByteOffset(1), "b"));
    ok(buffer.apply_edit(ByteOffset(2), ByteOffset(2), "c"));
    ok(buffer.flush_recovery());
    assert_eq!(ok(buffer.read_text()), "abc");
    drop(buffer);

    let mut recovered = ok(TextBuffer::open_recovering(&path, id));
    assert_eq!(recovered.revision().raw(), 2);
    assert!(recovered.is_dirty());
    assert_eq!(ok(recovered.read_text()), "abc");
    assert!(ok(recovered.undo_recovered()));
    assert_eq!(ok(recovered.read_text()), "ab");
    assert!(recovered.is_dirty());
    assert!(!ok(recovered.undo_recovered()));
    drop(recovered);

    let directory = TestDir::new("multi-undo-tree");
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(9_408);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    ok(buffer.apply_edit(ByteOffset(1), ByteOffset(1), "b"));
    ok(buffer.apply_edit(ByteOffset(2), ByteOffset(2), "c"));
    ok(buffer.flush_recovery());
    drop(buffer);
    let mut recovered = ok(TextBuffer::open_recovering(&path, id));
    let mut history = UndoTree::new();
    assert!(ok(history.undo_recovered(&mut recovered)));
    assert_eq!(ok(recovered.read_text()), "ab");
    assert!(recovered.is_dirty());
    assert!(ok(history.redo(&mut recovered)));
    assert_eq!(ok(recovered.read_text()), "abc");
    assert!(recovered.is_dirty());
    assert!(ok(history.undo(&mut recovered)));
    assert_eq!(ok(recovered.read_text()), "ab");
    assert!(recovered.is_dirty());
}

#[test]
fn rw4_over_budget_transaction_never_touches_wal() {
    let count = super::journal::MAX_TRANSACTION_EDITS + 1;
    let mut edits = Vec::with_capacity(count);
    edits.resize(count, Edit::new(ByteOffset(0), ByteOffset(0), ""));
    let directory = TestDir::new("budget");
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(9_402);
    let stream = ok(RecoveryStream::open_with_root(
        &directory.0,
        &target,
        id,
        RecoveryId::from_bytes([0x41; 16]),
    ));
    let journal = stream.journal_path();
    let current = ok(crate::buffer::piece_table::PieceTable::from_text("a"));
    assert!(
        stream
            .append_transaction(DocumentRevision::new(1), &edits, &current)
            .is_err()
    );
    assert!(!journal.exists());
    drop(stream);

    let mut buffer = ok(TextBuffer::open_with_id(&target, id));
    assert_eq!(
        buffer.apply_transaction(&EditTransaction::new(buffer.revision(), edits, None, None)),
        Err(BufferError::QueueFull)
    );
    assert!(buffer.recovery_stream.is_none());
    assert_eq!(buffer.revision().raw(), 0);
    assert_eq!(ok(buffer.read_text()), "a");
}

#[test]
fn rw4_utf16le_snapshot_decodes_and_preserves_logical_metadata() {
    let directory = TestDir::new("snapshot-utf16");
    let path = directory.file("live.txt");
    let text = "hi\r\nthere";
    let mut bytes = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    ok(fs::write(&path, &bytes));
    let mut buffer = ok(TextBuffer::open_live_read_only(&path));
    assert_eq!(buffer.metadata().encoding(), TextEncoding::Utf16Le);
    assert!(buffer.metadata().has_bom());
    assert_eq!(ok(buffer.read_text()), text);
    let snapshot = ok(buffer.create_editable_snapshot());
    assert_eq!(buffer.metadata().path(), Some(path.as_path()));
    assert_eq!(buffer.metadata().encoding(), TextEncoding::Utf16Le);
    assert!(buffer.metadata().has_bom());
    assert_eq!(ok(buffer.read_text()), text);
    assert_eq!(ok(fs::read(&snapshot)), bytes);
    let len = buffer.len();
    ok(buffer.apply_edit(ByteOffset(len), ByteOffset(len), "!"));
    assert!(matches!(ok(buffer.save()), SaveOutcome::Committed { .. }));
    let saved = ok(fs::read(&path));
    assert!(saved.starts_with(&[0xff, 0xfe]));
    let reloaded = ok(TextBuffer::open(&path));
    assert_eq!(reloaded.metadata().encoding(), TextEncoding::Utf16Le);
    assert!(reloaded.metadata().has_bom());
    assert_eq!(ok(reloaded.read_text()), "hi\r\nthere!");
}

#[test]
fn rw4_save_reconciliation_preserves_undo_history() {
    let directory = TestDir::new("save-history");
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b""));
    let mut buffer = ok(TextBuffer::open(&path));
    let mut history = UndoTree::new();
    typed(&mut history, &mut buffer, 0, "a");
    let session = ok(buffer.begin_save());
    typed(&mut history, &mut buffer, 1, "b");
    let completion = session.publish(&SaveFaults::default());
    assert!(matches!(
        ok(buffer.complete_save(completion)),
        SaveOutcome::Committed { .. }
    ));
    assert_eq!(ok(buffer.read_text()), "ab");
    assert!(ok(history.undo(&mut buffer)));
    assert_eq!(ok(buffer.read_text()), "a");
    assert!(!buffer.is_dirty());
    assert!(ok(history.redo(&mut buffer)));
    assert_eq!(ok(buffer.read_text()), "ab");
    assert!(buffer.is_dirty());
}

#[test]
fn rw4_checkpoint_retry_compares_logical_streams_across_chunks() {
    let directory = TestDir::new("checkpoint-chunks");
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(9_403);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    let stream = ok(buffer.ensure_recovery());
    stream.set_compaction_threshold_for_test(1);
    stream.fail_next_checkpoint_dir_sync();
    let mut content = "a".repeat(65_535);
    content.push('é');
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), &content));
    wait_degraded(&buffer);
    assert_eq!(buffer.durable_revision().raw(), 0);
    ok(buffer.retry_recovery());
    assert_eq!(buffer.durable_revision().raw(), 1);
    assert!(!buffer.checkpoint_degraded());
    assert_eq!(ok(buffer.read_text()), content);
}

#[test]
fn rw4_overlapping_begin_save_is_rejected_then_recovers() {
    let directory = TestDir::new("save-overlap");
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let mut buffer = ok(TextBuffer::open(&path));
    let first = ok(buffer.begin_save());
    assert_eq!(buffer.begin_save().err(), Some(BufferError::SaveInProgress));
    let completion = first.publish(&SaveFaults::default());
    assert!(matches!(
        ok(buffer.complete_save(completion)),
        SaveOutcome::Committed { .. }
    ));
    let second = ok(buffer.begin_save());
    let completion = second.publish(&SaveFaults::default());
    assert!(matches!(
        ok(buffer.complete_save(completion)),
        SaveOutcome::Committed { .. }
    ));
}

#[cfg(unix)]
#[test]
fn rw4_unix_failed_rename_preserves_backup_ambiguity() {
    let directory = TestDir::new("unix-backup");
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"old"));
    let expected = ok(target_identity(&target));
    let missing = directory.file("missing.tmp");
    let result = crate::buffer::mmap_win32::replace_file(&target, &missing, expected);
    assert!(
        result.as_ref().err().is_some_and(is_recovery_required),
        "result: {result:?}"
    );
    assert_eq!(ok(fs::read(&target)), b"old");
    let backups: Vec<_> = ok(fs::read_dir(&directory.0))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".kode-backup-"))
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(ok(fs::read(&backups[0])), b"old");
}

#[test]
fn rw4_retry_remap_reconstructs_cleared_pending_rotation() {
    let directory = TestDir::new("retry-rotation");
    let path = directory.file("doc.txt");
    ok(fs::write(&path, b"a"));
    let id = DocumentId::new(9_404);
    let mut buffer = ok(TextBuffer::open_with_id(&path, id));
    ok(buffer.apply_edit(ByteOffset(0), ByteOffset(1), "b"));
    let session = ok(buffer.begin_save());
    let completion = session.publish(&SaveFaults::at(SaveFaultPoint::BeforeManifestRotation));
    let old_generation = completion.old_generation();
    assert!(matches!(
        ok(buffer.complete_save(completion)),
        SaveOutcome::RecoveryRequired { .. }
    ));
    let stream = buffer
        .recovery_stream
        .as_ref()
        .map(std::sync::Arc::clone)
        .unwrap_or_else(|| panic!("missing stream"));
    let identity = ok(crate::buffer::mmap_win32::fingerprint(&path));
    let digest = digest(&path);
    let guard = ok(stream.begin_publication());
    let rotation = ok(guard.rotate(identity, digest));
    drop(guard);
    assert_eq!(rotation.old_generation, old_generation);
    ok(buffer.retry_remap());
    assert_eq!(buffer.save_phase(), SavePhase::Idle);
    assert_eq!(ok(buffer.read_text()), "b");
    assert!(!buffer.is_remap_pending());
    assert_ne!(stream.manifest().active_generation(), old_generation);
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "The crash, repair, save, rotation, and cleanup stages form one artifact-preservation scenario."
)]
fn rw4_damaged_artifacts_survive_repair_save_and_cleanup() {
    let directory = TestDir::new("quarantine-persist");
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(9_405);
    let stream = ok(RecoveryStream::open_with_root(
        &directory.0,
        &target,
        id,
        RecoveryId::from_bytes([0x42; 16]),
    ));
    let mut table = ok(crate::buffer::piece_table::PieceTable::from_text("a"));
    let edit = Edit::new(ByteOffset(0), ByteOffset(1), "b");
    ok(table.replace(edit.start(), edit.end(), edit.replacement()));
    ok(stream.append_transaction(
        DocumentRevision::new(1),
        std::slice::from_ref(&edit),
        &table,
    ));
    let mut next = ok(crate::buffer::piece_table::PieceTable::from_text("b"));
    let edit = Edit::new(ByteOffset(0), ByteOffset(1), "c");
    ok(next.replace(edit.start(), edit.end(), edit.replacement()));
    ok(stream.append_transaction(DocumentRevision::new(2), std::slice::from_ref(&edit), &next));
    ok(fs::write(&target, b"b"));
    let manifest = stream.manifest();
    let intent = SaveIntent::new(
        manifest.recovery_id(),
        ok(stream.next_operation()),
        manifest.baseline(),
        DocumentRevision::new(1),
        manifest.saved_history_state(),
        digest(&target),
        manifest.active_generation(),
    );
    let guard = ok(stream.begin_publication());
    ok(guard.persist_save_intent(&intent));
    let identity = ok(crate::buffer::mmap_win32::fingerprint(&target));
    ok(guard.mark_published(identity));
    let rotation = ok(guard.rotate(identity, digest(&target)));
    let damaged = rotation.new_path.clone();
    let original = ok(fs::read(&damaged));
    ok(fs::write(&damaged, &original[..20]));
    let damaged_bytes = ok(fs::read(&damaged));
    drop(guard);
    drop(stream);

    let reopened = ok(RecoveryStream::open_existing_with_root(
        &directory.0,
        &target,
        id,
    ));
    let mut table = ok(crate::buffer::piece_table::PieceTable::from_text("b"));
    let report = ok(reopened.recover_report(&mut table));
    assert!(
        report
            .manifest()
            .quarantined_generations()
            .contains(&rotation.new_generation.raw())
    );
    assert_eq!(ok(table.read_text()), "c");
    drop(reopened);

    let repaired = ok(RecoveryStream::open_existing_with_root(
        &directory.0,
        &target,
        id,
    ));
    let mut next = ok(crate::buffer::piece_table::PieceTable::from_text("c"));
    let edit = Edit::new(ByteOffset(0), ByteOffset(1), "d");
    ok(next.replace(edit.start(), edit.end(), edit.replacement()));
    ok(repaired.append_transaction(DocumentRevision::new(3), std::slice::from_ref(&edit), &next));
    ok(fs::write(&target, b"d"));
    let manifest = repaired.manifest();
    let intent = SaveIntent::new(
        manifest.recovery_id(),
        ok(repaired.next_operation()),
        manifest.baseline(),
        DocumentRevision::new(3),
        manifest.saved_history_state(),
        digest(&target),
        manifest.active_generation(),
    );
    let guard = ok(repaired.begin_publication());
    ok(guard.persist_save_intent(&intent));
    let identity = ok(crate::buffer::mmap_win32::fingerprint(&target));
    ok(guard.mark_published(identity));
    let rotated = ok(guard.rotate(identity, digest(&target)));
    assert!(rotated.new_generation.raw() > rotation.new_generation.raw());
    drop(guard);
    let manifest = repaired.manifest();
    assert!(
        manifest
            .quarantined_generations()
            .contains(&rotation.new_generation.raw())
    );
    drop(repaired);

    let directory_path = damaged.parent().map(Path::to_path_buf).unwrap_or_default();
    let _ = ok(super::cleanup_stale_directory(&directory_path));
    assert_eq!(ok(fs::read(&damaged)), damaged_bytes);
}

#[test]
fn rw4_recovery_rebuilds_stale_table_from_published_baseline() {
    let directory = TestDir::new("baseline-race");
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(9_406);
    let stream = ok(RecoveryStream::open_with_root(
        &directory.0,
        &target,
        id,
        RecoveryId::from_bytes([0x43; 16]),
    ));
    let mut table = ok(crate::buffer::piece_table::PieceTable::from_text("a"));
    let insert_b = Edit::new(ByteOffset(1), ByteOffset(1), "b");
    ok(table.replace(insert_b.start(), insert_b.end(), insert_b.replacement()));
    ok(stream.append_transaction(
        DocumentRevision::new(1),
        std::slice::from_ref(&insert_b),
        &table,
    ));
    let insert_c = Edit::new(ByteOffset(2), ByteOffset(2), "c");
    ok(table.replace(insert_c.start(), insert_c.end(), insert_c.replacement()));
    ok(stream.append_transaction(
        DocumentRevision::new(2),
        std::slice::from_ref(&insert_c),
        &table,
    ));
    ok(fs::write(&target, b"ab"));
    let manifest = stream.manifest();
    let intent = SaveIntent::new(
        manifest.recovery_id(),
        ok(stream.next_operation()),
        manifest.baseline(),
        DocumentRevision::new(1),
        manifest.saved_history_state(),
        digest(&target),
        manifest.active_generation(),
    );
    let guard = ok(stream.begin_publication());
    ok(guard.persist_save_intent(&intent));
    drop(guard);
    drop(stream);

    let stream = ok(RecoveryStream::open_existing_with_root(
        &directory.0,
        &target,
        id,
    ));
    let mut stale = ok(crate::buffer::piece_table::PieceTable::from_text("a"));
    let report = ok(stream.recover_report(&mut stale));
    assert_eq!(report.revision().raw(), 2);
    assert_eq!(report.saved_revision().raw(), 1);
    assert_eq!(ok(stale.read_text()), "abc");
}

#[test]
fn rw4_manifest_unresolved_blocks_until_reread_reconciles() {
    let directory = TestDir::new("manifest-unresolved");
    let target = directory.file("doc.txt");
    ok(fs::write(&target, b"a"));
    let id = DocumentId::new(9_407);
    let stream = ok(RecoveryStream::open_with_root(
        &directory.0,
        &target,
        id,
        RecoveryId::from_bytes([0x44; 16]),
    ));
    let manifest = stream.manifest();
    let intent = SaveIntent::new(
        manifest.recovery_id(),
        ok(stream.next_operation()),
        manifest.baseline(),
        DocumentRevision::INITIAL,
        manifest.saved_history_state(),
        digest(&target),
        manifest.active_generation(),
    );
    stream.fail_next_manifest_reread();
    let result = ok(stream.begin_publication()).persist_save_intent(&intent);
    assert!(matches!(
        result,
        Err(super::RecoveryError::ManifestDurabilityUncertain)
    ));
    assert!(stream.manifest_unresolved());
    let manifest_path = stream.paths().manifest_path();
    let authoritative = ok(fs::read(&manifest_path));
    ok(fs::write(&manifest_path, b"corrupt"));
    let table = ok(crate::buffer::piece_table::PieceTable::from_text("a"));
    assert!(matches!(
        stream.append_transaction(DocumentRevision::INITIAL, &[], &table),
        Err(super::RecoveryError::ManifestDurabilityUncertain)
    ));
    assert!(stream.manifest_unresolved());
    ok(fs::write(&manifest_path, &authoritative));
    let guard = ok(stream.begin_publication());
    assert!(!stream.manifest_unresolved());
    drop(guard);
    assert!(stream.manifest().pending_save().is_some());
}
