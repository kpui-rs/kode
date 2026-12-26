// @author kongweiguang
#![deny(unsafe_code)]

//! Close-negotiation regression tests for recoverable multi-document discard.
//!
//! On POSIX targets, file read-only bits do not prevent `rename(2)` inside a writable directory,
//! so the manifest share-mode fault-injection tests run exclusively on Windows.

#![cfg(windows)]

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::{ByteOffset, DocumentId as BufDocId, TextBuffer};
use kpui::CloseDecision;

use crate::workbench_app::controller::KodeWorkbench;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

/// Fault injector that blocks manifest publication on Windows via an exclusive share-mode handle.
struct ManifestBlocker {
    _handle: fs::File,
}

fn block_manifest_for_wal(wal_path: &Path) -> ManifestBlocker {
    let wal_name = wal_path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_else(|| panic!("invalid WAL filename"));
    let prefix = wal_name
        .split(".gen-")
        .next()
        .unwrap_or_else(|| panic!("unexpected WAL format: {wal_name}"));
    let manifest = wal_path
        .parent()
        .unwrap_or_else(|| panic!("missing WAL parent"))
        .join(format!("{prefix}.manifest"));
    let _handle = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&manifest)
        .unwrap_or_else(|e| panic!("lock manifest: {e}"));
    ManifestBlocker { _handle }
}

fn temp_workspace(label: &str) -> PathBuf {
    let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-close-{label}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    fs::write(dir.join("a.txt"), "alpha-saved").unwrap_or_else(|e| panic!("write a: {e}"));
    fs::write(dir.join("b.txt"), "bravo-saved").unwrap_or_else(|e| panic!("write b: {e}"));
    dir
}

#[cfg(windows)]
fn setup_blocked_two_doc_discard(
    label: &str,
) -> (
    PathBuf,
    KodeWorkbench,
    kode_core::services::DocumentId,
    kode_core::services::DocumentId,
    ManifestBlocker,
) {
    let dir = temp_workspace(label);
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb init: {e}"));
    let doc_a = wb
        .open_file("a.txt")
        .unwrap_or_else(|e| panic!("open a: {e}"))
        .document_id();
    wb.edit_active(ByteOffset(0), ByteOffset(5), "ALPHA")
        .unwrap_or_else(|e| panic!("edit a: {e}"));
    let doc_b = wb
        .open_file("b.txt")
        .unwrap_or_else(|e| panic!("open b: {e}"))
        .document_id();
    wb.edit_active(ByteOffset(0), ByteOffset(5), "BRAVO")
        .unwrap_or_else(|e| panic!("edit b: {e}"));
    assert!(doc_a.raw() < doc_b.raw());

    let wal_b = {
        let entry_a = wb
            .registry
            .document(doc_a)
            .unwrap_or_else(|| panic!("missing A"));
        entry_a
            .buffer()
            .flush_recovery()
            .unwrap_or_else(|e| panic!("flush a: {e}"));
        let entry_b = wb
            .registry
            .document(doc_b)
            .unwrap_or_else(|| panic!("missing B"));
        entry_b
            .buffer()
            .flush_recovery()
            .unwrap_or_else(|e| panic!("flush b: {e}"));
        entry_b
            .buffer()
            .recovery_path()
            .unwrap_or_else(|e| panic!("wal b path: {e}"))
            .unwrap_or_else(|| panic!("expected WAL for B"))
    };
    let blocker = block_manifest_for_wal(&wal_b);
    assert_eq!(wb.resolve_close(false), CloseDecision::Veto);
    assert!(wb.discard_and_approve_close().is_err());
    assert!(wb.pending_close_report().is_some());
    (dir, wb, doc_a, doc_b, blocker)
}

#[cfg(windows)]
#[test]
fn discard_and_approve_close_restores_both_succeeded_and_failed_buffers() {
    let (dir, mut wb, doc_a, doc_b, blocker) = setup_blocked_two_doc_discard("rollback");

    // Both earlier succeeded document A and failed participant B must remain dirty, editable,
    // backed by live WAL files, and saveable via ordinary `save()`.
    for (doc_id, file_name, expected) in [
        (doc_a, "a.txt", "ALPHA!-saved"),
        (doc_b, "b.txt", "BRAVO!-saved"),
    ] {
        let entry = wb
            .registry
            .document_mut(doc_id)
            .unwrap_or_else(|| panic!("missing doc {} after rollback", doc_id.raw()));
        assert!(entry.buffer().is_dirty());
        let wal = entry
            .buffer()
            .recovery_path()
            .unwrap_or_else(|e| panic!("wal path after rollback: {e}"))
            .unwrap_or_else(|| panic!("expected live WAL after rollback"));
        assert!(wal.exists());
        entry
            .buffer_mut()
            .apply_edit(ByteOffset(5), ByteOffset(5), "!")
            .unwrap_or_else(|e| panic!("post-rollback edit failed: {e}"));
        entry
            .buffer_mut()
            .save()
            .unwrap_or_else(|e| panic!("save after aborted multi-discard failed: {e}"));
        assert_eq!(
            fs::read_to_string(dir.join(file_name)).unwrap_or_default(),
            expected
        );
    }

    drop(blocker);
    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn discard_rollback_keeps_both_participants_crash_recoverable() {
    let (dir, mut wb, doc_a, doc_b, blocker) = setup_blocked_two_doc_discard("crash-recover");
    let buf_id_a = wb
        .registry
        .document(doc_a)
        .unwrap_or_else(|| panic!("missing A"))
        .buffer()
        .id();
    let buf_id_b = wb
        .registry
        .document(doc_b)
        .unwrap_or_else(|| panic!("missing B"))
        .buffer()
        .id();
    for (doc_id, suffix) in [(doc_a, "+A"), (doc_b, "+B")] {
        let entry = wb
            .registry
            .document_mut(doc_id)
            .unwrap_or_else(|| panic!("missing doc {}", doc_id.raw()));
        entry
            .buffer_mut()
            .apply_edit(ByteOffset(5), ByteOffset(5), suffix)
            .unwrap_or_else(|e| panic!("edit after rollback failed: {e}"));
        entry
            .buffer_mut()
            .flush_recovery()
            .unwrap_or_else(|e| panic!("flush after rollback failed: {e}"));
    }
    drop(wb);
    drop(blocker);

    for (file_name, buf_id, expected) in [
        ("a.txt", buf_id_a, "ALPHA+A-saved"),
        ("b.txt", buf_id_b, "BRAVO+B-saved"),
    ] {
        let recovered =
            TextBuffer::open_recovering(dir.join(file_name), BufDocId::new(buf_id.raw()))
                .unwrap_or_else(|e| panic!("recover {file_name} failed: {e}"));
        assert!(recovered.is_dirty());
        assert_eq!(
            recovered
                .read_text()
                .unwrap_or_else(|e| panic!("read: {e}")),
            expected
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn evaluate_close_reports_filename_instead_of_numeric_document_id() {
    let dir = temp_workspace("display-name");
    let nested = dir.join("src").join("editor");
    fs::create_dir_all(&nested).unwrap_or_else(|e| panic!("mkdir nested: {e}"));
    fs::write(nested.join("cursor.rs"), "pub fn move_left() {}\n")
        .unwrap_or_else(|e| panic!("write cursor.rs: {e}"));

    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb init: {e}"));
    wb.open_file("src/editor/cursor.rs")
        .unwrap_or_else(|e| panic!("open cursor.rs: {e}"));
    wb.edit_active(ByteOffset(0), ByteOffset(0), "// dirty\n")
        .unwrap_or_else(|e| panic!("edit cursor.rs: {e}"));

    let report = wb.evaluate_close();
    assert_eq!(report.dirty_documents().len(), 1);
    let detail = report.dirty_documents()[0].detail();
    assert!(
        detail.contains("cursor.rs"),
        "expected filename cursor.rs in close blocker detail, got: {detail}"
    );
    assert!(
        !detail.contains("Dirty document"),
        "close blocker detail should not expose raw internal wording: {detail}"
    );

    assert_eq!(wb.resolve_close(false), CloseDecision::Veto);
    assert_eq!(
        wb.discard_and_approve_close(),
        Ok(CloseDecision::Allow)
    );
    assert_eq!(
        fs::read_to_string(nested.join("cursor.rs")).unwrap_or_default(),
        "pub fn move_left() {}\n"
    );

    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}
