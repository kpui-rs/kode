// @author kongweiguang
#![deny(unsafe_code)]

//! Close-negotiation regression tests for recoverable multi-document discard.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::ByteOffset;
use kpui::CloseDecision;

use crate::workbench_app::controller::KodeWorkbench;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct ManifestBlocker {
    #[cfg(windows)]
    _handle: fs::File,
    #[cfg(not(windows))]
    path: PathBuf,
}

impl Drop for ManifestBlocker {
    fn drop(&mut self) {
        #[cfg(not(windows))]
        if let Ok(meta) = fs::metadata(&self.path) {
            let mut perms = meta.permissions();
            perms.set_readonly(false);
            let _ = fs::set_permissions(&self.path, perms);
        }
    }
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
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let _handle = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&manifest)
            .unwrap_or_else(|e| panic!("lock manifest: {e}"));
        ManifestBlocker { _handle }
    }
    #[cfg(not(windows))]
    {
        let mut perms = fs::metadata(&manifest)
            .unwrap_or_else(|e| panic!("stat manifest: {e}"))
            .permissions();
        perms.set_readonly(true);
        fs::set_permissions(&manifest, perms).unwrap_or_else(|e| panic!("chmod manifest: {e}"));
        ManifestBlocker { path: manifest }
    }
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

#[test]
fn discard_and_approve_close_restores_prior_buffers_when_later_discard_fails() {
    let dir = temp_workspace("rollback");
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

    // Document A was discarded first, then rolled back: it must stay dirty, have a live WAL,
    // and allow ordinary `save()` cleanly.
    let entry_a = wb
        .registry
        .document_mut(doc_a)
        .unwrap_or_else(|| panic!("missing A after rollback"));
    assert!(entry_a.buffer().is_dirty());
    let wal_a = entry_a
        .buffer()
        .recovery_path()
        .unwrap_or_else(|e| panic!("wal a path after rollback: {e}"))
        .unwrap_or_else(|| panic!("expected live WAL for A after rollback"));
    assert!(wal_a.exists());
    entry_a
        .buffer_mut()
        .save()
        .unwrap_or_else(|e| panic!("save A after aborted multi-discard failed: {e}"));
    assert_eq!(
        fs::read_to_string(dir.join("a.txt")).unwrap_or_default(),
        "ALPHA-saved"
    );

    drop(blocker);
    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}
