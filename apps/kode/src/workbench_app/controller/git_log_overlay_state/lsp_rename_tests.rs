// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for DD-11 cross-file safe rename across active tabs, background open tabs,
//! and closed files verified with `(fnv1a_64, byte_len)` disk fingerprints.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_lsp::{TextEdit, Utf8Position, Utf8Range};

use super::{
    apply_pending_rename_safe, compute_disk_fingerprint, summarize_plan,
};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::lsp::real_ops::PendingRenamePlan;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn temp_ws(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kode-dd11-rename-{tag}-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    std::fs::canonicalize(&dir).unwrap_or(dir)
}

fn replace_edit(line: usize, start_col: usize, end_col: usize, new_text: &str) -> TextEdit {
    TextEdit::new(
        Utf8Range::new(
            Utf8Position::new(line, start_col),
            Utf8Position::new(line, end_col),
        )
        .unwrap_or_else(|e| panic!("invalid range: {e:?}")),
        new_text,
    )
}

#[test]
fn rename_updates_active_background_and_closed_files_safely_and_is_undoable() {
    let root = temp_ws("multi");
    let a = root.join("a.rs");
    let b = root.join("b.rs");
    let c = root.join("c.rs");
    std::fs::write(&a, "fn old_name() {}\n").unwrap_or_else(|e| panic!("write a: {e}"));
    std::fs::write(&b, "fn call_b() { old_name(); }\n").unwrap_or_else(|e| panic!("write b: {e}"));
    std::fs::write(&c, "fn call_c() { old_name(); }\n").unwrap_or_else(|e| panic!("write c: {e}"));

    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("new wb: {e}"));
    wb.open_file("b.rs").unwrap_or_else(|e| panic!("open b: {e}"));
    let b_doc_id = wb
        .registry
        .active_document_id()
        .unwrap_or_else(|| panic!("b doc id"));
    wb.open_file("a.rs").unwrap_or_else(|e| panic!("open a: {e}"));
    let a_doc_id = wb
        .registry
        .active_document_id()
        .unwrap_or_else(|| panic!("a doc id"));
    assert_ne!(a_doc_id, b_doc_id);

    let plan = PendingRenamePlan {
        files: vec![
            (a.to_string_lossy().into_owned(), vec![replace_edit(0, 3, 11, "new_name")]),
            (b.to_string_lossy().into_owned(), vec![replace_edit(0, 14, 22, "new_name")]),
            (c.to_string_lossy().into_owned(), vec![replace_edit(0, 14, 22, "new_name")]),
        ],
    };

    let summary = summarize_plan(&wb, &plan);
    assert_eq!(summary.file_count, 3);
    assert_eq!(summary.edit_count, 3);
    assert_eq!(summary.open_buffer_files, 2);
    assert_eq!(summary.closed_disk_files, 1);

    let count = wb
        .lsp_apply_pending_rename(&plan)
        .unwrap_or_else(|e| panic!("rename failed: {e}"));
    assert_eq!(count, 3);

    // Active buffer A and background buffer B are updated in memory (dirty, undoable) and NOT clobbered on disk.
    let a_mem = wb
        .registry
        .document(a_doc_id)
        .unwrap_or_else(|| panic!("doc a"))
        .buffer()
        .read_text()
        .unwrap_or_else(|e| panic!("read a: {e}"));
    let b_mem = wb
        .registry
        .document(b_doc_id)
        .unwrap_or_else(|| panic!("doc b"))
        .buffer()
        .read_text()
        .unwrap_or_else(|e| panic!("read b: {e}"));
    assert_eq!(a_mem, "fn new_name() {}\n");
    assert_eq!(b_mem, "fn call_b() { new_name(); }\n");
    assert!(
        wb.registry
            .document(b_doc_id)
            .unwrap_or_else(|| panic!("doc b"))
            .buffer()
            .is_dirty(),
        "background open tab B must be marked dirty through UndoTree"
    );
    assert_eq!(
        std::fs::read_to_string(&b).unwrap_or_else(|e| panic!("disk b: {e}")),
        "fn call_b() { old_name(); }\n",
        "background open tab B must NOT bypass memory buffer by writing straight to disk"
    );

    // Closed file C is written atomically on disk.
    assert_eq!(
        std::fs::read_to_string(&c).unwrap_or_else(|e| panic!("disk c: {e}")),
        "fn call_c() { new_name(); }\n"
    );

    // Active tab A rename is undoable via UndoTree.
    assert!(wb.undo_active().unwrap_or_else(|e| panic!("undo a: {e}")));
    let a_after_undo = wb
        .registry
        .document(a_doc_id)
        .unwrap_or_else(|| panic!("doc a"))
        .buffer()
        .read_text()
        .unwrap_or_else(|e| panic!("read a after undo: {e}"));
    assert_eq!(a_after_undo, "fn old_name() {}\n");

    drop(wb);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn rename_rejects_stale_disk_fingerprint_and_leaves_open_buffers_untouched() {
    let root = temp_ws("stale");
    let a = root.join("a.rs");
    let c = root.join("c.rs");
    std::fs::write(&a, "fn old_name() {}\n").unwrap_or_else(|e| panic!("write a: {e}"));
    std::fs::write(&c, "fn use_it() { old_name(); }\n").unwrap_or_else(|e| panic!("write c: {e}"));

    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("new wb: {e}"));
    wb.open_file("a.rs").unwrap_or_else(|e| panic!("open a: {e}"));
    let a_doc_id = wb
        .registry
        .active_document_id()
        .unwrap_or_else(|| panic!("a doc id"));

    // Record a stale fingerprint before an external disk modification.
    let stale_fp = compute_disk_fingerprint(b"fn different() {}\n");
    let mut fps = BTreeMap::new();
    fps.insert(
        super::normalized_path_key(&root, &c.to_string_lossy()),
        stale_fp,
    );
    let plan = PendingRenamePlan {
        files: vec![
            (a.to_string_lossy().into_owned(), vec![replace_edit(0, 3, 11, "new_name")]),
            (c.to_string_lossy().into_owned(), vec![replace_edit(0, 14, 22, "new_name")]),
        ],
    };

    let res = apply_pending_rename_safe(&mut wb, &plan, &fps);
    assert!(res.is_err(), "stale disk fingerprint must be rejected");
    let a_mem = wb
        .registry
        .document(a_doc_id)
        .unwrap_or_else(|| panic!("doc a"))
        .buffer()
        .read_text()
        .unwrap_or_else(|e| panic!("read a: {e}"));
    assert_eq!(a_mem, "fn old_name() {}\n", "open buffer A must stay untouched on rejection");
    assert_eq!(
        std::fs::read_to_string(&c).unwrap_or_else(|e| panic!("disk c: {e}")),
        "fn use_it() { old_name(); }\n"
    );

    drop(wb);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn decode_file_uri_handles_windows_drives_percent_encoding_and_rejects_non_file() {
    assert_eq!(
        super::decode_file_uri_to_path("file:///C:/my%20repo/src/lib.rs").as_deref(),
        Some("C:/my repo/src/lib.rs")
    );
    assert_eq!(
        super::decode_file_uri_to_path("https://example.com/lib.rs"),
        None
    );
}

#[test]
fn rename_rolls_back_open_buffer_when_closed_disk_file_is_missing() {
    let root = temp_ws("rollback");
    let a = root.join("a.rs");
    let missing = root.join("gone.rs");
    std::fs::write(&a, "fn old_name() {}\n").unwrap_or_else(|e| panic!("write a: {e}"));

    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("new wb: {e}"));
    wb.open_file("a.rs").unwrap_or_else(|e| panic!("open a: {e}"));
    let a_doc_id = wb
        .registry
        .active_document_id()
        .unwrap_or_else(|| panic!("a doc id"));

    let plan = PendingRenamePlan {
        files: vec![
            (a.to_string_lossy().into_owned(), vec![replace_edit(0, 3, 11, "new_name")]),
            (missing.to_string_lossy().into_owned(), vec![replace_edit(0, 0, 1, "x")]),
        ],
    };
    let summary = wb.lsp_rename_preview_summary(&plan);
    assert_eq!(summary.open_buffer_files, 1);
    assert_eq!(summary.closed_disk_files, 1);
    assert!(wb.lsp_apply_pending_rename(&plan).is_err());
    let a_mem = wb
        .registry
        .document(a_doc_id)
        .unwrap_or_else(|| panic!("doc a"))
        .buffer()
        .read_text()
        .unwrap_or_else(|e| panic!("read a: {e}"));
    assert_eq!(a_mem, "fn old_name() {}\n");

    drop(wb);
    let _ = std::fs::remove_dir_all(&root);
}
