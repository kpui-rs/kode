// @author kongweiguang
#![deny(unsafe_code)]

//! E4 persistence regression tests: external-conflict resolution and failure-injected saves.

use std::fs;
use std::path::PathBuf;

use kode_buffer::{ByteOffset, SaveFaultPoint, SaveFaults, SaveOutcome};

use crate::workbench_app::controller::KodeWorkbench;

fn temp_ws(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-e4-{tag}-{}-{nanos}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

#[test]
fn external_conflict_keep_mine_then_ctrl_s_recovers() {
    let dir = temp_ws("keep-mine");
    fs::write(dir.join("a.txt"), "abc").unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let opened = wb
        .open_file("a.txt")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let doc = opened.document_id();
    wb.edit_active(ByteOffset(0), ByteOffset(3), "mine")
        .unwrap_or_else(|e| panic!("edit: {e}"));
    fs::write(dir.join("a.txt"), "external").unwrap_or_else(|e| panic!("ext: {e}"));

    assert!(
        !wb.poll_active_external_reload(),
        "dirty conflict must not auto-reload"
    );
    let (conflict_doc, _) = wb
        .active_external_conflict()
        .unwrap_or_else(|| panic!("conflict must be recorded"));
    assert_eq!(conflict_doc, doc);
    let (mine, disk) = wb
        .external_conflict_compare(doc)
        .unwrap_or_else(|| panic!("compare must be available"));
    assert_eq!(mine, "mine");
    assert_eq!(disk, "external");

    // Keep Mine (Overwrite) writes the buffer and clears the conflict.
    wb.resolve_external_conflict_keep_mine(doc)
        .unwrap_or_else(|e| panic!("keep mine: {e}"));
    assert!(wb.external_conflict(doc).is_none());
    assert_eq!(
        fs::read_to_string(dir.join("a.txt")).unwrap_or_default(),
        "mine"
    );
    assert!(
        wb.registry
            .document(doc)
            .is_some_and(|t| !t.buffer().is_dirty())
    );

    // Ctrl+S is never deadlocked: a fresh edit saves normally afterwards.
    wb.edit_active(ByteOffset(0), ByteOffset(4), "again")
        .unwrap_or_else(|e| panic!("edit2: {e}"));
    let outcome = wb.save_active().unwrap_or_else(|e| panic!("save: {e}"));
    assert!(
        matches!(outcome, SaveOutcome::Committed { .. }),
        "unexpected save outcome: {outcome:?}"
    );
    assert_eq!(
        fs::read_to_string(dir.join("a.txt")).unwrap_or_default(),
        "again"
    );
    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn external_conflict_reload_disk_applies_disk_version() {
    let dir = temp_ws("reload");
    fs::write(dir.join("b.txt"), "abc").unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let opened = wb
        .open_file("b.txt")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let doc = opened.document_id();
    wb.edit_active(ByteOffset(0), ByteOffset(3), "mine")
        .unwrap_or_else(|e| panic!("edit: {e}"));
    fs::write(dir.join("b.txt"), "external").unwrap_or_else(|e| panic!("ext: {e}"));
    assert!(!wb.poll_active_external_reload());
    wb.resolve_external_conflict_reload_disk(doc)
        .unwrap_or_else(|e| panic!("reload: {e}"));
    assert!(wb.external_conflict(doc).is_none());
    assert_eq!(
        wb.registry
            .document(doc)
            .and_then(|t| t.buffer().read_text().ok())
            .unwrap_or_default(),
        "external"
    );
    assert!(
        wb.registry
            .document(doc)
            .is_some_and(|t| !t.buffer().is_dirty())
    );
    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn external_conflict_save_as_writes_new_path_and_clears_conflict() {
    let dir = temp_ws("save-as");
    fs::write(dir.join("c.txt"), "abc").unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let opened = wb
        .open_file("c.txt")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let doc = opened.document_id();
    wb.edit_active(ByteOffset(0), ByteOffset(3), "mine")
        .unwrap_or_else(|e| panic!("edit: {e}"));
    fs::write(dir.join("c.txt"), "external").unwrap_or_else(|e| panic!("ext: {e}"));
    assert!(!wb.poll_active_external_reload());
    wb.resolve_external_conflict_save_as(doc, "copy.txt")
        .unwrap_or_else(|e| panic!("save as: {e}"));
    assert!(wb.external_conflict(doc).is_none());
    assert_eq!(
        fs::read_to_string(dir.join("copy.txt")).unwrap_or_default(),
        "mine"
    );
    assert_eq!(
        wb.registry
            .document(doc)
            .map(|t| t.display_path().to_owned()),
        Some("copy.txt".to_owned())
    );
    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn atomic_save_write_failure_preserves_disk_memory_and_dirty() {
    let dir = temp_ws("fault-write");
    fs::write(dir.join("d.txt"), "abc").unwrap_or_else(|e| panic!("write: {e}"));
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let opened = wb
        .open_file("d.txt")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let doc = opened.document_id();
    wb.edit_active(ByteOffset(0), ByteOffset(3), "mine")
        .unwrap_or_else(|e| panic!("edit: {e}"));
    let outcome = {
        let tab = wb
            .registry
            .document_mut(doc)
            .unwrap_or_else(|| panic!("tab"));
        tab.buffer_mut()
            .save_with_hooks(&SaveFaults::at(SaveFaultPoint::BeforeWrite))
            .unwrap_or_else(|e| panic!("save: {e}"))
    };
    assert!(matches!(outcome, SaveOutcome::Aborted { .. }));
    // Disk keeps the original bytes; memory keeps the edited text; the document stays dirty.
    assert_eq!(
        fs::read_to_string(dir.join("d.txt")).unwrap_or_default(),
        "abc"
    );
    assert_eq!(
        wb.registry
            .document(doc)
            .and_then(|t| t.buffer().read_text().ok())
            .unwrap_or_default(),
        "mine"
    );
    assert!(
        wb.registry
            .document(doc)
            .is_some_and(|t| t.buffer().is_dirty())
    );
    drop(wb);
    let _ = fs::remove_dir_all(&dir);
}
