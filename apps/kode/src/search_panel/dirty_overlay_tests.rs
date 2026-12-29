// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for dirty-buffer, untitled-document, and `RegistrySearchSource` search overlays.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kode_core::search::{GlobalSearchEngine, RegistrySearchSource, SearchQuery};
use kode_core::services::{DocumentRegistry, ResourceKey};
use kode_core::workspace::{StdWorkspaceFs, WorkspaceFs, WorkspaceTree};

use super::{DirtyOverlayHandle, DirtyOverlaySearchSource};

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "kode-dd13-overlay-{label}-{}-{nanos}",
        std::process::id()
    ));
    let _ = fs::create_dir_all(&dir);
    fs::canonicalize(&dir).unwrap_or(dir)
}

#[test]
fn dirty_overlay_finds_unsaved_token_and_exact_line_col() {
    let root = temp_dir("dirty");
    let file = root.join("foo.rs");
    fs::write(&file, "fn main() {\n    let saved = 1;\n}\n")
        .unwrap_or_else(|e| panic!("write: {e}"));
    let mut reg = DocumentRegistry::new();
    let entry = reg
        .open_file(&file, "foo.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let doc_id = entry.document_id();
    let doc = reg
        .document_mut(doc_id)
        .unwrap_or_else(|| panic!("missing doc"));
    let rev = doc.buffer().revision();
    let tx = kode_buffer::EditTransaction::new(
        rev,
        vec![kode_buffer::Edit::new(
            kode_buffer::ByteOffset(16),
            kode_buffer::ByteOffset(16),
            "let x = UNSAVED_TOKEN_99;\n    ",
        )],
        None,
        None,
    );
    doc.buffer_mut()
        .apply_transaction(&tx)
        .unwrap_or_else(|e| panic!("edit: {e}"));
    assert!(doc.buffer().is_dirty());

    let overlay = DirtyOverlayHandle::new();
    overlay.sync_from_registry(&reg, &root);
    let disk = Arc::new(StdWorkspaceFs::new(root.clone()));
    let tree = WorkspaceTree::new("ws", disk).unwrap_or_else(|e| panic!("tree: {e}"));
    let source = Arc::new(DirtyOverlaySearchSource::new(
        tree.search_source(),
        overlay,
        Some(root.clone()),
    ));
    let engine = GlobalSearchEngine::from_source(source, 2);
    let sub = engine
        .start_search(SearchQuery::new("UNSAVED_TOKEN_99"))
        .unwrap_or_else(|e| panic!("start: {e}"));
    let mut hits = Vec::new();
    while let Ok(Some(batch)) = sub.recv_timeout(Duration::from_secs(3)) {
        hits.extend(batch.hits);
        if batch.complete {
            break;
        }
    }
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "foo.rs");
    assert_eq!(hits[0].line, 2);
    assert_eq!(hits[0].column, 13);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn registry_search_source_and_untitled_overlay_both_match() {
    let root = temp_dir("regsrc");
    let file = root.join("bar.rs");
    fs::write(&file, "let disk = 1;\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut reg = DocumentRegistry::new();
    let entry = reg
        .open_file(&file, "bar.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let doc_id = entry.document_id();
    let doc = reg
        .document_mut(doc_id)
        .unwrap_or_else(|| panic!("missing doc"));
    let rev = doc.buffer().revision();
    doc.buffer_mut()
        .apply_transaction(&kode_buffer::EditTransaction::new(
            rev,
            vec![kode_buffer::Edit::new(
                kode_buffer::ByteOffset(4),
                kode_buffer::ByteOffset(8),
                "UNSAVED_REG",
            )],
            None,
            None,
        ))
        .unwrap_or_else(|e| panic!("edit: {e}"));
    let untitled = reg
        .open_untitled(99, "fn hello() { let t = UNSAVED_UNTITLED; }\n")
        .unwrap_or_else(|e| panic!("untitled: {e}"));
    let untitled_doc_id = untitled.document_id();
    let untitled_key = reg
        .document(untitled_doc_id)
        .map(|d| d.resource_key().clone());
    assert!(matches!(untitled_key, Some(ResourceKey::Untitled(99))));

    let overlay = DirtyOverlayHandle::new();
    overlay.sync_from_registry(&reg, &root);
    let reg_arc = Arc::new(Mutex::new(reg));
    let disk = Arc::new(StdWorkspaceFs::new(root.clone()));
    let reg_src = Arc::new(RegistrySearchSource::new(reg_arc, disk, &root));
    let source = Arc::new(DirtyOverlaySearchSource::with_registry_source(
        reg_src,
        overlay.clone(),
    ));
    let bytes = source
        .read_file("bar.rs")
        .unwrap_or_else(|e| panic!("read: {e}"));
    assert!(String::from_utf8_lossy(&bytes).contains("UNSAVED_REG"));
    let untitled_hits = overlay.search_untitled_hits(&SearchQuery::new("UNSAVED_UNTITLED"));
    assert_eq!(untitled_hits.len(), 1);
    assert_eq!(untitled_hits[0].path, "Untitled-99");
    assert_eq!(untitled_hits[0].line, 1);
    let _ = fs::remove_dir_all(&root);
}
