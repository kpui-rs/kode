// @author kongweiguang
#![deny(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::ByteOffset;

use super::*;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

struct TempDirectory {
    path: PathBuf,
}

impl TempDirectory {
    fn new() -> Self {
        let sequence = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-registry-{}-{sequence}", std::process::id()));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("temp directory creation failed: {error}"));
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn opened(result: Result<OpenDocument, DocumentRegistryError>) -> OpenDocument {
    result.unwrap_or_else(|error| panic!("registry open failed: {error}"))
}

#[test]
fn independent_allocators_are_nonzero_and_monotonic() {
    let mut registry = DocumentRegistry::new();
    assert_eq!(registry.allocate_document_id().raw(), 1);
    assert_eq!(registry.allocate_document_id().raw(), 2);
    assert_eq!(registry.allocate_resource_id().raw(), 1);
    assert_eq!(registry.allocate_view_id().raw(), 1);
}

#[test]
fn shared_views_keep_the_same_dirty_document_alive() {
    let mut registry = DocumentRegistry::new();
    let welcome = opened(registry.open_welcome("welcome"));
    let untitled = opened(registry.open_untitled(7, "draft"));
    assert_ne!(welcome.document_id(), untitled.document_id());
    assert!(welcome.view_id().is_defined());
    assert!(welcome.resource_id().is_defined());

    let second = opened(registry.open_welcome("ignored replacement"));
    assert!(!second.was_created());
    assert_eq!(second.document_id(), welcome.document_id());
    assert_eq!(registry.views_for_document(welcome.document_id()).len(), 2);
    {
        let entry = registry
            .document_mut(welcome.document_id())
            .unwrap_or_else(|| panic!("welcome document missing"));
        entry
            .buffer_mut()
            .apply_edit(ByteOffset(0), ByteOffset(0), "!")
            .unwrap_or_else(|error| panic!("test edit failed: {error}"));
    }

    assert_eq!(registry.close_view(second.view_id()), Ok(1));
    let entry = registry
        .document(welcome.document_id())
        .unwrap_or_else(|| panic!("shared document was dropped"));
    assert!(entry.buffer().is_dirty());
    assert_eq!(entry.view_count(), 1);
    assert_eq!(registry.active_document_id(), Some(welcome.document_id()));
}

#[test]
fn canonical_duplicate_open_and_rebind_preserve_identity() {
    let temp = TempDirectory::new();
    let first_path = temp.path().join("main.rs");
    let second_path = temp.path().join("renamed.rs");
    std::fs::write(&first_path, "fn main() {}\n")
        .unwrap_or_else(|error| panic!("fixture write failed: {error}"));
    std::fs::write(&second_path, "fn renamed() {}\n")
        .unwrap_or_else(|error| panic!("fixture write failed: {error}"));
    let mut registry = DocumentRegistry::new();
    let first = opened(registry.open_file(&first_path, "main.rs"));
    let duplicate = opened(registry.open_file(&first_path, "alias.rs"));
    assert!(first.was_created());
    assert!(!duplicate.was_created());
    assert_eq!(duplicate.document_id(), first.document_id());
    assert_eq!(registry.document_count(), 1);
    assert_eq!(registry.view_count(), 2);

    let rebound = registry
        .rebind_file_path(first.resource_id(), &second_path, "renamed.rs")
        .unwrap_or_else(|error| panic!("rebind failed: {error}"));
    assert_eq!(rebound, first.document_id());
    let canonical = std::fs::canonicalize(&second_path)
        .unwrap_or_else(|error| panic!("canonicalization failed: {error}"));
    let entry = registry
        .document_for_key(&ResourceKey::File(canonical))
        .unwrap_or_else(|| panic!("rebound resource missing"));
    assert_eq!(entry.resource_id(), first.resource_id());
    assert_eq!(entry.document_id(), first.document_id());
    assert_eq!(entry.display_path(), "renamed.rs");
}

#[test]
fn rebind_after_rename_saves_only_to_the_new_path() {
    let temp = TempDirectory::new();
    let original_path = temp.path().join("original.rs");
    let renamed_path = temp.path().join("renamed.rs");
    std::fs::write(&original_path, "before\n")
        .unwrap_or_else(|error| panic!("fixture write failed: {error}"));
    let mut registry = DocumentRegistry::new();
    let opened = opened(registry.open_file(&original_path, "original.rs"));
    let original_revision = registry
        .document(opened.document_id())
        .map(|entry| entry.buffer().revision())
        .unwrap_or_else(|| panic!("opened document missing"));
    let original_history = registry
        .document(opened.document_id())
        .map(|entry| entry.buffer().history_state_id())
        .unwrap_or_else(|| panic!("opened history missing"));
    std::fs::rename(&original_path, &renamed_path)
        .unwrap_or_else(|error| panic!("fixture rename failed: {error}"));

    let rebound = registry
        .rebind_file_path(opened.resource_id(), &renamed_path, "renamed.rs")
        .unwrap_or_else(|error| panic!("rebind failed: {error}"));
    assert_eq!(rebound, opened.document_id());
    {
        let entry = registry
            .document_mut(rebound)
            .unwrap_or_else(|| panic!("rebound document missing"));
        assert_eq!(entry.buffer().revision(), original_revision);
        assert_eq!(entry.buffer().history_state_id(), original_history);
        assert!(!entry.buffer().is_dirty());
        let end = entry.buffer().len();
        entry
            .buffer_mut()
            .apply_edit(ByteOffset(end), ByteOffset(end), "after\n")
            .unwrap_or_else(|error| panic!("post-rebind edit failed: {error}"));
        let outcome = entry
            .buffer_mut()
            .save()
            .unwrap_or_else(|error| panic!("post-rebind save failed: {error}"));
        match outcome {
            kode_buffer::SaveOutcome::Committed { .. } => {}
            other => panic!("post-rebind save did not commit: {other:?}"),
        }
    }

    assert_eq!(
        std::fs::read(&renamed_path).unwrap_or_default(),
        b"before\nafter\n"
    );
    assert!(!original_path.exists(), "the old path was recreated");
}
