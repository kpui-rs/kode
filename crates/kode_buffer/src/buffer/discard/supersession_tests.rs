// @author kongweiguang
#![deny(unsafe_code)]

//! Interruption-safety regression tests for durable lineage supersession.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use super::tests::{dirty_with_dead_worker, ok, temp_file};
use crate::buffer::persistence::manifest::{RecoveryManifest, RecoveryPaths, write_manifest};
use crate::buffer::persistence::{RecoveryCandidate, RecoveryError, RecoveryId, RecoveryStream};
use crate::buffer::piece_table::PieceTable;
use crate::{BufferError, ByteOffset, DocumentId, DocumentRevision, Edit, TextBuffer};

fn open_superseded_successor(
    file: &Path,
    id: DocumentId,
    buffer: &mut TextBuffer,
    old_stream: &Arc<RecoveryStream>,
    replacement: &str,
) -> Arc<RecoveryStream> {
    ok(
        buffer
            .table
            .replace(ByteOffset(0), ByteOffset(buffer.table.len()), replacement),
        "table edit failed",
    );
    let next_rev = buffer
        .revision
        .next()
        .unwrap_or_else(|| panic!("revision overflow"));
    let saved_state = buffer.saved_state.unwrap_or(buffer.current_state);
    let successor = Arc::new(ok(
        RecoveryStream::open_fresh_with_savepoint(
            file,
            id,
            buffer.saved_revision,
            saved_state,
            buffer.external_fingerprint,
        ),
        "open successor failed",
    ));
    ok(
        successor.persist_checkpoint(next_rev, &buffer.table),
        "persist successor checkpoint failed",
    );
    ok(
        successor.record_supersedes(old_stream.recovery_id()),
        "record supersedes failed",
    );
    successor
}

#[test]
fn crash_after_supersedes_before_old_discard_recovers_only_successor() {
    let id = DocumentId::new(88_012);
    let (dir, file, mut buffer, old_wal, dead_worker) =
        dirty_with_dead_worker("crash-before-old-discard", id);
    let old_stream = buffer
        .recovery_stream
        .as_ref()
        .cloned()
        .unwrap_or_else(|| panic!("expected predecessor stream"));
    let new_stream =
        open_superseded_successor(&file, id, &mut buffer, &old_stream, "successor-baseline");
    assert!(old_wal.exists());
    assert!(!old_stream.is_discarded());
    assert_eq!(
        new_stream.manifest().supersedes_recovery_id(),
        Some(old_stream.recovery_id())
    );
    drop(new_stream);
    drop(old_stream);
    drop(dead_worker);
    drop(buffer);
    let recovered = ok(
        TextBuffer::open_recovering(&file, id),
        "superseded predecessor must not trigger RecoveryRequired",
    );
    assert!(recovered.is_dirty());
    assert_eq!(ok(recovered.read_text(), "read"), "successor-baseline");
    drop(recovered);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn discard_successor_with_undiscarded_predecessor_does_not_resurrect_old_lineage() {
    let id = DocumentId::new(88_013);
    let (dir, file, mut buffer, old_wal, dead_worker) =
        dirty_with_dead_worker("no-resurrection", id);
    let old_stream = buffer
        .recovery_stream
        .as_ref()
        .cloned()
        .unwrap_or_else(|| panic!("expected predecessor stream"));
    let new_stream =
        open_superseded_successor(&file, id, &mut buffer, &old_stream, "successor-baseline");
    ok(new_stream.discard(), "discard successor failed");
    assert!(old_wal.exists());
    assert!(!old_stream.is_discarded());
    drop(new_stream);
    drop(old_stream);
    drop(dead_worker);
    drop(buffer);
    let reopened = ok(TextBuffer::open_recovering(&file, id), "reopen failed");
    assert!(!reopened.is_dirty());
    assert_eq!(ok(reopened.read_text(), "read"), "saved-baseline");
    drop(reopened);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn failure_before_supersedes_leaves_predecessor_recoverable() {
    let id = DocumentId::new(88_016);
    let (dir, file, buffer, old_wal, dead_worker) =
        dirty_with_dead_worker("fail-before-supersedes", id);
    let old_stream = buffer
        .recovery_stream
        .as_ref()
        .cloned()
        .unwrap_or_else(|| panic!("expected predecessor stream"));
    let saved_state = buffer.saved_state.unwrap_or(buffer.current_state);
    let successor = Arc::new(ok(
        RecoveryStream::open_fresh_with_savepoint(
            &file,
            id,
            buffer.saved_revision,
            saved_state,
            buffer.external_fingerprint,
        ),
        "open successor failed",
    ));
    // Calling record_supersedes before checkpoint durability must fail and leave predecessor intact.
    assert!(
        successor
            .record_supersedes(old_stream.recovery_id())
            .is_err()
    );
    assert_eq!(successor.manifest().supersedes_recovery_id(), None);
    assert!(old_wal.exists());
    assert!(!old_stream.is_discarded());
    drop(successor);
    drop(old_stream);
    drop(dead_worker);
    drop(buffer);
    let recovered = ok(
        TextBuffer::open_recovering(&file, id),
        "predecessor must remain recoverable after failure before supersedes",
    );
    assert!(recovered.is_dirty());
    assert_eq!(ok(recovered.read_text(), "read"), "draft-baseline");
    drop(recovered);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn independent_concurrent_stream_still_triggers_recovery_required() {
    let id = DocumentId::new(88_014);
    let (dir, file, mut buffer, old_wal, dead_worker) =
        dirty_with_dead_worker("independent-ambiguity", id);
    let old_stream = buffer
        .recovery_stream
        .as_ref()
        .cloned()
        .unwrap_or_else(|| panic!("expected predecessor stream"));
    let new_stream =
        open_superseded_successor(&file, id, &mut buffer, &old_stream, "successor-baseline");
    let mut concurrent = ok(TextBuffer::open_with_id(&file, id), "open concurrent");
    ok(
        concurrent.apply_edit(ByteOffset(0), ByteOffset(5), "other"),
        "concurrent edit failed",
    );
    ok(concurrent.flush_recovery(), "concurrent flush failed");
    let concurrent_id = concurrent
        .recovery_stream
        .as_ref()
        .map(|s| s.recovery_id())
        .unwrap_or_else(|| panic!("expected concurrent stream"));
    let new_id = new_stream.recovery_id();
    assert!(old_wal.exists());
    drop(concurrent);
    drop(new_stream);
    drop(old_stream);
    drop(dead_worker);
    drop(buffer);
    let candidates = ok(RecoveryStream::discover(&file, id), "discover failed");
    let ids: Vec<_> = candidates
        .iter()
        .map(RecoveryCandidate::recovery_id)
        .collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&new_id));
    assert!(ids.contains(&concurrent_id));
    let err = TextBuffer::open_recovering(&file, id)
        .err()
        .unwrap_or_else(|| panic!("expected RecoveryRequired"));
    assert_eq!(err, BufferError::RecoveryRequired);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn failed_predecessor_discard_is_retained_and_retried_on_next_discard() {
    let id = DocumentId::new(88_015);
    let (dir, _file, mut buffer, old_wal, dead_worker) =
        dirty_with_dead_worker("deferred-retire", id);
    let old_stream = buffer
        .recovery_stream
        .as_ref()
        .cloned()
        .unwrap_or_else(|| panic!("expected predecessor stream"));
    old_stream.fail_next_manifest_reread();
    assert!(buffer.restore_recovery_after_aborted_discard().is_err());
    let installed = buffer
        .recovery_stream
        .as_ref()
        .cloned()
        .unwrap_or_else(|| panic!("expected installed successor stream"));
    assert_ne!(installed.recovery_id(), old_stream.recovery_id());
    assert_eq!(
        installed.manifest().supersedes_recovery_id(),
        Some(old_stream.recovery_id())
    );
    assert_eq!(installed.pending_retired_count(), 1);
    assert!(old_wal.exists());
    ok(buffer.discard_recovery(), "retry discard failed");
    assert_eq!(installed.pending_retired_count(), 0);
    assert!(!old_wal.exists());
    drop(installed);
    drop(old_stream);
    drop(dead_worker);
    drop(buffer);
    let _ = fs::remove_dir_all(dir);
}

fn append_stream(stream: &RecoveryStream, revision: u64, before: &str, after: &str) {
    let mut current = ok(PieceTable::from_text(before), "table");
    let edit = Edit::new(ByteOffset(0), ByteOffset(before.len() as u64), after);
    ok(
        current.replace(edit.start(), edit.end(), edit.replacement()),
        "replace",
    );
    ok(
        stream.append_transaction(DocumentRevision::new(revision), &[edit], &current),
        "append",
    );
}

#[test]
fn self_supersession_and_missing_checkpoint_are_rejected_on_stream() {
    let (dir, file) = temp_file("stream-supersedes-precond");
    let root = dir.join("recovery");
    let doc_id = DocumentId::new(88_017);
    let id = RecoveryId::from_bytes([0x55; 16]);
    let pred = RecoveryId::from_bytes([0x56; 16]);
    let successor = ok(
        RecoveryStream::open_with_root(&root, &file, doc_id, id),
        "open successor",
    );
    assert!(successor.record_supersedes(id).is_err());
    assert!(successor.record_supersedes(pred).is_err());
    assert_eq!(successor.manifest().supersedes_recovery_id(), None);
    append_stream(&successor, 1, "saved-baseline", "next-baseline");
    ok(successor.record_supersedes(pred), "record supersedes");
    assert_eq!(successor.manifest().supersedes_recovery_id(), Some(pred));
    ok(successor.record_supersedes(pred), "idempotent supersedes");
    drop(successor);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn atomic_superseding_open_recovers_only_successor_after_checkpoint() {
    let id = DocumentId::new(88_018);
    let (dir, file, mut buffer, old_wal, dead_worker) =
        dirty_with_dead_worker("atomic-superseding-checkpoint", id);
    let old_stream = buffer
        .recovery_stream
        .as_ref()
        .cloned()
        .unwrap_or_else(|| panic!("expected predecessor stream"));
    ok(
        buffer
            .table
            .replace(ByteOffset(0), ByteOffset(buffer.table.len()), "atomic-next"),
        "table edit failed",
    );
    let next_rev = buffer
        .revision
        .next()
        .unwrap_or_else(|| panic!("revision overflow"));
    let saved_state = buffer.saved_state.unwrap_or(buffer.current_state);
    let successor = Arc::new(ok(
        RecoveryStream::open_fresh_superseding_with_savepoint(
            &file,
            id,
            buffer.saved_revision,
            saved_state,
            buffer.external_fingerprint,
            Some(old_stream.recovery_id()),
        ),
        "open superseding successor failed",
    ));
    assert_eq!(
        successor.manifest().supersedes_recovery_id(),
        Some(old_stream.recovery_id())
    );
    ok(
        successor.persist_checkpoint(next_rev, &buffer.table),
        "persist successor checkpoint failed",
    );
    assert!(old_wal.exists());
    assert!(!old_stream.is_discarded());
    // Crash immediately after checkpoint without calling record_supersedes or old_stream.discard().
    drop(successor);
    drop(old_stream);
    drop(dead_worker);
    drop(buffer);
    let recovered = ok(
        TextBuffer::open_recovering(&file, id),
        "atomic successor must be the sole recovery candidate",
    );
    assert!(recovered.is_dirty());
    assert_eq!(ok(recovered.read_text(), "read"), "atomic-next");
    drop(recovered);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn atomic_superseding_open_dropped_before_checkpoint_recovers_predecessor() {
    let id = DocumentId::new(88_019);
    let (dir, file, buffer, old_wal, dead_worker) =
        dirty_with_dead_worker("atomic-superseding-unestablished", id);
    let old_stream = buffer
        .recovery_stream
        .as_ref()
        .cloned()
        .unwrap_or_else(|| panic!("expected predecessor stream"));
    let saved_state = buffer.saved_state.unwrap_or(buffer.current_state);
    let successor = Arc::new(ok(
        RecoveryStream::open_fresh_superseding_with_savepoint(
            &file,
            id,
            buffer.saved_revision,
            saved_state,
            buffer.external_fingerprint,
            Some(old_stream.recovery_id()),
        ),
        "open superseding successor failed",
    ));
    assert_eq!(
        successor.manifest().supersedes_recovery_id(),
        Some(old_stream.recovery_id())
    );
    assert!(old_wal.exists());
    // Drop both before writing any WAL checkpoint on successor.
    drop(successor);
    drop(old_stream);
    drop(dead_worker);
    drop(buffer);
    let recovered = ok(
        TextBuffer::open_recovering(&file, id),
        "unestablished successor must never hide predecessor",
    );
    assert!(recovered.is_dirty());
    assert_eq!(ok(recovered.read_text(), "read"), "draft-baseline");
    drop(recovered);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn record_supersedes_rejects_cyclic_lineage() {
    let (dir, file) = temp_file("reject-cycle-record");
    let root = dir.join("recovery");
    let doc_id = DocumentId::new(88_020);
    let id_a = RecoveryId::from_bytes([0x61; 16]);
    let id_b = RecoveryId::from_bytes([0x62; 16]);
    let stream_a = ok(
        RecoveryStream::open_with_root(&root, &file, doc_id, id_a),
        "open A",
    );
    let stream_b = ok(
        RecoveryStream::open_with_root(&root, &file, doc_id, id_b),
        "open B",
    );
    append_stream(&stream_a, 1, "saved-baseline", "draft-a");
    append_stream(&stream_b, 1, "saved-baseline", "draft-b");
    ok(stream_a.record_supersedes(id_b), "A -> B");
    let err = stream_b
        .record_supersedes(id_a)
        .err()
        .unwrap_or_else(|| panic!("expected cycle rejection"));
    assert!(matches!(err, RecoveryError::InvalidState(_)));
    assert_eq!(stream_b.manifest().supersedes_recovery_id(), None);
    drop(stream_b);
    drop(stream_a);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn discover_returns_invalid_state_on_cyclic_manifests_and_preserves_artifacts() {
    let (dir, file) = temp_file("discover-cycle-artifacts");
    let root = dir.join("recovery");
    let doc_id = DocumentId::new(88_021);
    let id_a = RecoveryId::from_bytes([0x71; 16]);
    let id_b = RecoveryId::from_bytes([0x72; 16]);
    let stream_a = ok(
        RecoveryStream::open_with_root(&root, &file, doc_id, id_a),
        "open A",
    );
    let stream_b = ok(
        RecoveryStream::open_with_root(&root, &file, doc_id, id_b),
        "open B",
    );
    append_stream(&stream_a, 1, "saved-baseline", "draft-a");
    append_stream(&stream_b, 1, "saved-baseline", "draft-b");
    let wal_a = stream_a.journal_path();
    let wal_b = stream_b.journal_path();
    let paths_a = ok(
        RecoveryPaths::for_stream(&root, &file, doc_id, id_a),
        "paths A",
    );
    let paths_b = ok(
        RecoveryPaths::for_stream(&root, &file, doc_id, id_b),
        "paths B",
    );
    let manifest_a = RecoveryManifest::new(id_a, stream_a.manifest().baseline())
        .with_supersedes_recovery_id(id_b);
    let manifest_b = RecoveryManifest::new(id_b, stream_b.manifest().baseline())
        .with_supersedes_recovery_id(id_a);
    drop(stream_b);
    drop(stream_a);
    ok(
        write_manifest(&paths_a.manifest_path(), &manifest_a, doc_id),
        "write cyclic manifest A",
    );
    ok(
        write_manifest(&paths_b.manifest_path(), &manifest_b, doc_id),
        "write cyclic manifest B",
    );
    let err = RecoveryStream::discover_with_root(&root, &file, doc_id)
        .err()
        .unwrap_or_else(|| panic!("expected InvalidState for cyclic lineage"));
    assert!(matches!(err, RecoveryError::InvalidState(_)));
    assert!(paths_a.manifest_path().exists());
    assert!(paths_b.manifest_path().exists());
    assert!(wal_a.exists());
    assert!(wal_b.exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn concurrent_reciprocal_supersession_never_creates_cycle() {
    let (dir, file) = temp_file("concurrent-reciprocal-cycle");
    let root = dir.join("recovery");
    let doc_id = DocumentId::new(88_022);
    let id_a = RecoveryId::from_bytes([0x81; 16]);
    let id_b = RecoveryId::from_bytes([0x82; 16]);
    let stream_a = Arc::new(ok(
        RecoveryStream::open_with_root(&root, &file, doc_id, id_a),
        "open A",
    ));
    let stream_b = Arc::new(ok(
        RecoveryStream::open_with_root(&root, &file, doc_id, id_b),
        "open B",
    ));
    append_stream(&stream_a, 1, "saved-baseline", "draft-a");
    append_stream(&stream_b, 1, "saved-baseline", "draft-b");
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let (sa, ba) = (Arc::clone(&stream_a), Arc::clone(&barrier));
    let (sb, bb) = (Arc::clone(&stream_b), Arc::clone(&barrier));
    let ta = std::thread::Builder::new()
        .name("supersede-a".to_owned())
        .spawn(move || {
            ba.wait();
            sa.record_supersedes(id_b)
        })
        .unwrap_or_else(|e| panic!("spawn A: {e}"));
    let tb = std::thread::Builder::new()
        .name("supersede-b".to_owned())
        .spawn(move || {
            bb.wait();
            sb.record_supersedes(id_a)
        })
        .unwrap_or_else(|e| panic!("spawn B: {e}"));
    let ra = ta.join().unwrap_or_else(|_| panic!("join A"));
    let rb = tb.join().unwrap_or_else(|_| panic!("join B"));
    assert!(
        ra.is_ok() ^ rb.is_ok(),
        "expected one winner: {ra:?}/{rb:?}"
    );
    let found = ok(
        RecoveryStream::discover_with_root(&root, &file, doc_id),
        "discover",
    );
    assert_eq!(found.len(), 1);
    let _ = fs::remove_dir_all(dir);
}
