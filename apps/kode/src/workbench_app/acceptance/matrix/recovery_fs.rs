// @author kongweiguang

//! A02-A12 acceptance tests for buffer recovery, save conflicts, undo, rename, Trash, and move.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::{
    ByteOffset, DocumentId, Edit, EditTransaction, ExternalChange, SaveFaultPoint, SaveFaults,
    SaveOutcome, TextBuffer, UndoTree,
};
use kode_core::services::DocumentRegistry;
use kode_core::workspace::{
    DeleteMode, FileKind, FileOpError, FileOpInterceptor, FileOpLifecycle, MoveOutcome,
};
use kpui::TrashOutcome;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(label: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-u1b-{label}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap_or_else(|error| panic!("scratch dir failed: {error}"));
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug)]
struct FailTrashInterceptor;

impl FileOpInterceptor for FailTrashInterceptor {
    fn trash(&self, _path: &Path) -> Option<TrashOutcome> {
        Some(TrashOutcome::Unavailable)
    }
}

#[derive(Debug)]
struct CrossVolumeRemoveFailInterceptor {
    src: PathBuf,
    dst: PathBuf,
}

impl FileOpInterceptor for CrossVolumeRemoveFailInterceptor {
    fn before_remove(&self, _path: &Path, _kind: FileKind) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "injected retained-source remove failure",
        ))
    }

    fn before_rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        // Trigger cross-volume fallback only on the initial src -> dst rename.
        if from == self.src && to == self.dst {
            #[cfg(windows)]
            return Err(io::Error::from_raw_os_error(17));
            #[cfg(not(windows))]
            return Err(io::Error::from_raw_os_error(18));
        }
        Ok(())
    }
}

/// A02: two independently edited files recover with exact identities in reversed order.
#[test]
fn a02_out_of_order_recovery_preserves_latest_content() {
    let dir = ScratchDir::new("a02");
    let path_a = dir.file("first.txt");
    let path_b = dir.file("second.txt");
    fs::write(&path_a, b"alpha").unwrap_or_else(|error| panic!("{error}"));
    fs::write(&path_b, b"one").unwrap_or_else(|error| panic!("{error}"));
    let id_a = DocumentId::new(10_002);
    let id_b = DocumentId::new(10_022);
    let mut buf_a =
        TextBuffer::open_with_id(&path_a, id_a).unwrap_or_else(|error| panic!("{error}"));
    let mut buf_b =
        TextBuffer::open_with_id(&path_b, id_b).unwrap_or_else(|error| panic!("{error}"));
    buf_a
        .apply_edit(ByteOffset(0), ByteOffset(5), "beta")
        .unwrap_or_else(|error| panic!("{error}"));
    buf_b
        .apply_edit(ByteOffset(0), ByteOffset(3), "two")
        .unwrap_or_else(|error| panic!("{error}"));
    let session_a = buf_a.begin_save().unwrap_or_else(|error| panic!("{error}"));
    buf_a
        .apply_edit(ByteOffset(0), ByteOffset(4), "gamma")
        .unwrap_or_else(|error| panic!("{error}"));
    let completion = session_a.publish(&SaveFaults::at(SaveFaultPoint::BeforeManifestRotation));
    let outcome = buf_a
        .complete_save(completion)
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(outcome, SaveOutcome::RecoveryRequired { .. }));
    buf_b
        .flush_recovery()
        .unwrap_or_else(|error| panic!("{error}"));
    drop(buf_a);
    drop(buf_b);

    // Recover in reversed registration order with swapped session IDs to prove path-keyed recovery.
    let rec_b =
        TextBuffer::open_recovering(&path_b, id_a).unwrap_or_else(|error| panic!("{error}"));
    let rec_a =
        TextBuffer::open_recovering(&path_a, id_b).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(rec_b.id(), id_a);
    assert_eq!(rec_a.id(), id_b);
    assert_eq!(rec_b.read_text().unwrap_or_else(|e| panic!("{e}")), "two");
    assert_eq!(rec_a.read_text().unwrap_or_else(|e| panic!("{e}")), "gamma");
}

/// A03: edit-save-edit followed by reopen recovers the post-save edit cleanly.
#[test]
fn a03_edit_save_edit_crash_recovery() {
    let dir = ScratchDir::new("a03");
    let path = dir.file("doc.txt");
    fs::write(&path, b"v0").unwrap_or_else(|error| panic!("{error}"));
    let id = DocumentId::new(10_003);
    let mut buffer = TextBuffer::open_with_id(&path, id).unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(2), "v1")
        .unwrap_or_else(|error| panic!("{error}"));
    let saved = buffer.save().unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(saved, SaveOutcome::Committed { .. }));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(2), "v2")
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
        .flush_recovery()
        .unwrap_or_else(|error| panic!("{error}"));
    drop(buffer);
    let recovered = TextBuffer::open_recovering(&path, id)
        .unwrap_or_else(|error| panic!("post-save recovery failed: {error}"));
    assert_eq!(
        recovered
            .read_text()
            .unwrap_or_else(|error| panic!("{error}")),
        "v2"
    );
}

/// A04: truncated WAL recovers known committed prefix, accepts second edit, and recovers second crash.
#[test]
fn a04_truncated_wal_recovers_without_panic() {
    let dir = ScratchDir::new("a04");
    let path = dir.file("doc.txt");
    fs::write(&path, b"seed").unwrap_or_else(|error| panic!("{error}"));
    let id = DocumentId::new(10_004);
    let mut buffer = TextBuffer::open_with_id(&path, id).unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(4), ByteOffset(4), "-first")
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
        .flush_recovery()
        .unwrap_or_else(|error| panic!("{error}"));
    let wal = buffer
        .recovery_path()
        .unwrap_or_else(|error| panic!("{error}"))
        .unwrap_or_else(|| panic!("expected WAL path"));
    let prefix_len = fs::metadata(&wal).unwrap_or_else(|e| panic!("{e}")).len();
    buffer
        .apply_edit(ByteOffset(10), ByteOffset(10), "-corrupt")
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
        .flush_recovery()
        .unwrap_or_else(|error| panic!("{error}"));
    drop(buffer);

    let bytes = fs::read(&wal).unwrap_or_else(|error| panic!("{error}"));
    let cut =
        (prefix_len as usize).saturating_add(bytes.len().saturating_sub(prefix_len as usize) / 2);
    let cut = cut.min(bytes.len().saturating_sub(1));
    fs::write(&wal, &bytes[..cut]).unwrap_or_else(|error| panic!("{error}"));

    let mut recovered = TextBuffer::open_recovering(&path, id)
        .unwrap_or_else(|error| panic!("truncated WAL open failed: {error}"));
    let first_text = recovered
        .read_text()
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(first_text, "seed-first");

    let end = ByteOffset(recovered.len());
    recovered
        .apply_edit(end, end, "-second")
        .unwrap_or_else(|error| panic!("{error}"));
    recovered
        .flush_recovery()
        .unwrap_or_else(|error| panic!("{error}"));
    drop(recovered);

    let recovered_again = TextBuffer::open_recovering(&path, id)
        .unwrap_or_else(|error| panic!("second crash recovery failed: {error}"));
    assert_eq!(
        recovered_again
            .read_text()
            .unwrap_or_else(|error| panic!("{error}")),
        "seed-first-second"
    );
}

/// A05: pre-existing temp artifact matching live candidate pattern is never clobbered on save.
#[test]
fn a05_temp_collision_never_overwrites_existing_file() {
    let dir = ScratchDir::new("a05");
    let path = dir.file("doc.txt");
    fs::write(&path, b"before").unwrap_or_else(|error| panic!("{error}"));
    let pid = std::process::id();
    let doc_id = DocumentId::new(10_005);
    let mut decoys = Vec::new();
    for serial in 0..32_u64 {
        for attempt in 0..4_u32 {
            let p = dir.file(&format!(
                ".doc.txt.kode-{}-{pid}-{serial}-{attempt}.tmp",
                doc_id.raw()
            ));
            fs::write(&p, b"keep-me").unwrap_or_else(|error| panic!("{error}"));
            decoys.push(p);
        }
    }
    let mut buffer =
        TextBuffer::open_with_id(&path, doc_id).unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(6), "after")
        .unwrap_or_else(|error| panic!("{error}"));
    let outcome = buffer.save().unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(outcome, SaveOutcome::Committed { .. }));
    assert_eq!(fs::read(&path).unwrap_or_default(), b"after");
    for decoy in decoys {
        assert_eq!(fs::read(&decoy).unwrap_or_default(), b"keep-me");
    }
}

/// A06: concurrent edit while save publishes keeps document dirty with latest text.
#[test]
fn a06_concurrent_edit_during_save_stays_dirty() {
    let dir = ScratchDir::new("a06");
    let path = dir.file("doc.txt");
    fs::write(&path, b"start").unwrap_or_else(|error| panic!("{error}"));
    let mut buffer = TextBuffer::open_with_id(&path, DocumentId::new(10_006))
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(5), "saved")
        .unwrap_or_else(|error| panic!("{error}"));
    let session = buffer
        .begin_save()
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(5), ByteOffset(5), "+extra")
        .unwrap_or_else(|error| panic!("{error}"));
    let completion = session.publish(&SaveFaults::default());
    let outcome = buffer
        .complete_save(completion)
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(outcome, SaveOutcome::Committed { .. }));
    assert!(buffer.is_dirty());
    assert_eq!(
        buffer.read_text().unwrap_or_else(|error| panic!("{error}")),
        "saved+extra"
    );
}

/// A07: adjacent non-overlapping deletions in ONE transaction invert cleanly with ONE Undo.
#[test]
fn a07_adjacent_deletion_undo_is_exact() {
    let mut buffer = TextBuffer::new("abcdef").unwrap_or_else(|error| panic!("{error}"));
    let mut history = UndoTree::new();
    let tx = EditTransaction::new(
        buffer.revision(),
        vec![
            Edit::new(ByteOffset(2), ByteOffset(3), ""),
            Edit::new(ByteOffset(3), ByteOffset(4), ""),
        ],
        None,
        None,
    );
    history
        .apply(&mut buffer, tx)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        buffer.read_text().unwrap_or_else(|error| panic!("{error}")),
        "abef"
    );
    assert!(
        history
            .undo(&mut buffer)
            .unwrap_or_else(|error| panic!("{error}"))
    );
    assert_eq!(
        buffer.read_text().unwrap_or_else(|error| panic!("{error}")),
        "abcdef"
    );
}

/// A08: undoing back to the saved revision clears the dirty flag cleanly.
#[test]
fn a08_undo_to_savepoint_clears_dirty() {
    let dir = ScratchDir::new("a08");
    let path = dir.file("doc.txt");
    fs::write(&path, b"base").unwrap_or_else(|error| panic!("{error}"));
    let mut buffer = TextBuffer::open_with_id(&path, DocumentId::new(10_008))
        .unwrap_or_else(|error| panic!("{error}"));
    let mut history = UndoTree::new();
    let saved_state = buffer.history_state_id();
    history.mark_saved(saved_state);
    let tx = EditTransaction::new(
        buffer.revision(),
        vec![Edit::new(ByteOffset(4), ByteOffset(4), "123")],
        None,
        None,
    );
    history
        .apply(&mut buffer, tx)
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(buffer.is_dirty());
    assert!(
        history
            .undo(&mut buffer)
            .unwrap_or_else(|error| panic!("{error}"))
    );
    assert_eq!(buffer.history_state_id(), saved_state);
    assert!(!buffer.is_dirty());
    assert_eq!(
        buffer.read_text().unwrap_or_else(|error| panic!("{error}")),
        "base"
    );
}

/// A09: same-size external modification triggers explicit conflict detection.
#[test]
fn a09_same_size_external_modification_detects_conflict() {
    let dir = ScratchDir::new("a09");
    let path = dir.file("doc.txt");
    fs::write(&path, b"123456").unwrap_or_else(|error| panic!("{error}"));
    let mut buffer = TextBuffer::open_with_id(&path, DocumentId::new(10_009))
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(6), "abcdef")
        .unwrap_or_else(|error| panic!("{error}"));
    fs::write(&path, b"654321").unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(
        buffer
            .check_external_change()
            .unwrap_or_else(|error| panic!("{error}")),
        ExternalChange::Conflict { .. }
    ));
}

/// A10: registry-backed file and directory rename preserves identity, dirty state, save target, and Undo.
#[test]
fn a10_rename_preserves_buffer_and_undo() {
    let dir = ScratchDir::new("a10");
    fs::create_dir_all(dir.file("old_dir")).unwrap_or_else(|error| panic!("{error}"));
    let old_rel = Path::new("old_dir/old.txt");
    let new_rel = Path::new("old_dir/new.txt");
    let dir_renamed_rel = Path::new("new_dir/new.txt");
    let old_full = dir.file("old_dir/old.txt");
    let new_full = dir.file("old_dir/new.txt");
    let dir_renamed_full = dir.file("new_dir/new.txt");
    fs::write(&old_full, b"hello").unwrap_or_else(|error| panic!("{error}"));

    let mut registry = DocumentRegistry::new();
    let opened = registry
        .open_file(&old_full, "old_dir/old.txt")
        .unwrap_or_else(|error| panic!("{error}"));
    let mut history = UndoTree::new();
    {
        let entry = registry
            .document_mut(opened.document_id())
            .unwrap_or_else(|| panic!("document missing"));
        let tx = EditTransaction::new(
            entry.buffer().revision(),
            vec![Edit::new(ByteOffset(5), ByteOffset(5), " world")],
            None,
            None,
        );
        history
            .apply(entry.buffer_mut(), tx)
            .unwrap_or_else(|error| panic!("{error}"));
    }

    let ops = FileOpLifecycle::new(dir.path());
    ops.rename(old_rel, new_rel)
        .unwrap_or_else(|error| panic!("file rename failed: {error}"));
    let rebound_id = registry
        .rebind_file_path(opened.resource_id(), &new_full, "old_dir/new.txt")
        .unwrap_or_else(|error| panic!("rebind failed: {error}"));
    assert_eq!(rebound_id, opened.document_id());

    ops.rename(Path::new("old_dir"), Path::new("new_dir"))
        .unwrap_or_else(|error| panic!("dir rename failed: {error}"));
    registry
        .rebind_file_path(opened.resource_id(), &dir_renamed_full, "new_dir/new.txt")
        .unwrap_or_else(|error| panic!("dir rebind failed: {error}"));

    let entry = registry
        .document_mut(opened.document_id())
        .unwrap_or_else(|| panic!("document missing after rename"));
    assert!(entry.buffer().is_dirty());
    assert_eq!(entry.display_path(), "new_dir/new.txt");
    let saved = entry.buffer_mut().save().unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(saved, SaveOutcome::Committed { .. }));
    assert_eq!(
        fs::read(&dir_renamed_full).unwrap_or_default(),
        b"hello world"
    );
    assert!(!old_full.exists());
    let _ = history
        .undo(entry.buffer_mut())
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        entry.buffer().read_text().unwrap_or_else(|e| panic!("{e}")),
        "hello"
    );
    let _ = dir_renamed_rel;
}

/// A11: Trash failure returns typed error and never silently hard-deletes the file.
#[test]
fn a11_trash_failure_never_silently_hard_deletes() {
    let dir = ScratchDir::new("a11");
    let rel = Path::new("keep.txt");
    let full = dir.path().join(rel);
    fs::write(&full, b"important").unwrap_or_else(|error| panic!("{error}"));
    let ops = FileOpLifecycle::new(dir.path()).with_interceptor(Arc::new(FailTrashInterceptor));
    let target = ops
        .delete_target(rel)
        .unwrap_or_else(|error| panic!("{error}"));
    let err = ops
        .delete(&[target], DeleteMode::Trash)
        .expect_err("Trash failure must return error");
    assert!(matches!(err, FileOpError::TrashFailed { .. }));
    assert!(full.exists());
    assert_eq!(fs::read(&full).unwrap_or_default(), b"important");
}

/// A12: cross-volume move fallback keeps destination and retained source with identical payloads.
#[test]
fn a12_cross_volume_move_preserves_both_on_delete_failure() {
    let dir = ScratchDir::new("a12");
    let src_rel = Path::new("src.txt");
    let dst_rel = Path::new("dst.txt");
    let src_full = dir.path().join(src_rel);
    let dst_full = dir.path().join(dst_rel);
    fs::write(&src_full, b"payload").unwrap_or_else(|error| panic!("{error}"));
    let ops = FileOpLifecycle::new(dir.path()).with_interceptor(Arc::new(
        CrossVolumeRemoveFailInterceptor {
            src: src_full,
            dst: dst_full.clone(),
        },
    ));
    let outcome = ops
        .move_path(src_rel, dst_rel)
        .unwrap_or_else(|error| panic!("cross-volume move failed: {error}"));
    match outcome {
        MoveOutcome::PartialSourceRetained(retention) => {
            assert!(dst_full.exists());
            assert!(retention.retained_source_path().exists());
            assert_eq!(fs::read(&dst_full).unwrap_or_default(), b"payload");
            assert_eq!(
                fs::read(retention.retained_source_path()).unwrap_or_default(),
                b"payload"
            );
        }
        other => panic!("expected PartialSourceRetained, got {other:?}"),
    }
}
