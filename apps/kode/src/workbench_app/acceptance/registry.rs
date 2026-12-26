// @author kongweiguang
#![deny(unsafe_code)]

use kode_core::services::ResourceKey;

use super::{append_active, startup_workbench};

#[test]
fn welcome_never_shadows_the_real_main_rs() {
    let (workspace, workbench) = startup_workbench();
    let registry = workbench.document_registry();
    let welcome = registry
        .document_for_key(&ResourceKey::Welcome)
        .unwrap_or_else(|| panic!("welcome resource was not registered"));
    let canonical = std::fs::canonicalize(workspace.root().join("src/main.rs"))
        .unwrap_or_else(|error| panic!("main.rs canonicalization failed: {error}"));
    let file = registry
        .document_for_key(&ResourceKey::File(canonical))
        .unwrap_or_else(|| panic!("real main.rs resource was not registered"));

    assert_eq!(welcome.display_path(), "Welcome");
    assert_ne!(welcome.document_id(), file.document_id());
    assert_ne!(welcome.resource_id(), file.resource_id());
    assert_ne!(welcome.resource_key(), file.resource_key());
    assert_eq!(welcome.buffer().id().raw(), welcome.document_id().raw());
    assert_eq!(file.buffer().id().raw(), file.document_id().raw());
    let welcome_text = welcome
        .buffer()
        .read_text()
        .unwrap_or_else(|error| panic!("welcome read failed: {error}"));
    assert!(
        welcome_text.is_empty() && !welcome_text.contains("let project"),
        "welcome tab must stay empty instead of exposing a fake Rust snippet"
    );
    assert!(
        file.buffer()
            .read_text()
            .unwrap_or_else(|error| panic!("main.rs read failed: {error}"))
            .contains("pub fn main()")
    );
}

#[test]
fn closing_one_shared_view_preserves_document_and_dirty_state() {
    let (_workspace, mut workbench) = startup_workbench();
    let document_id = workbench
        .document_registry()
        .active_document_id()
        .unwrap_or_else(|| panic!("active document missing"));
    let first_view = workbench
        .document_registry()
        .active_view()
        .unwrap_or_else(|| panic!("active view missing"));
    append_active(&mut workbench, "\n// shared dirty state\n");

    let second = workbench
        .open_shared_view_for_test("src/main.rs")
        .unwrap_or_else(|error| panic!("shared open failed: {error}"));
    assert!(!second.was_created());
    assert_eq!(second.document_id(), document_id);
    assert_ne!(second.view_id(), first_view);
    assert_eq!(
        workbench
            .document_registry()
            .views_for_document(document_id)
            .len(),
        2
    );

    workbench
        .close_view(second.view_id())
        .unwrap_or_else(|error| panic!("shared view close failed: {error}"));
    let registry = workbench.document_registry();
    let document = registry
        .document(document_id)
        .unwrap_or_else(|| panic!("document was dropped with one view remaining"));
    assert!(document.buffer().is_dirty());
    assert_eq!(document.view_count(), 1);
    assert_eq!(registry.views_for_document(document_id).len(), 1);
    assert_eq!(registry.active_document_id(), Some(document_id));
}

#[test]
fn duplicate_canonical_open_focuses_without_allocating_a_buffer() {
    let (_workspace, mut workbench) = startup_workbench();
    let (document_id, buffer_count, view_count) = {
        let registry = workbench.document_registry();
        (
            registry
                .active_document_id()
                .unwrap_or_else(|| panic!("active document missing")),
            registry.document_count(),
            registry.view_count(),
        )
    };
    let duplicate = workbench
        .open_file("src/main.rs")
        .unwrap_or_else(|error| panic!("duplicate open failed: {error}"));
    let registry = workbench.document_registry();
    assert!(!duplicate.was_created());
    assert_eq!(duplicate.document_id(), document_id);
    assert_eq!(registry.active_document_id(), Some(document_id));
    assert_eq!(registry.document_count(), buffer_count);
    assert_eq!(registry.view_count(), view_count);
}

#[test]
fn edit_active_marks_git_dirty_without_mutating_git_state() {
    let (_workspace, mut workbench) = startup_workbench();
    workbench.refresh_git_for_test();
    let before = workbench.git_summary();
    assert!(!workbench.git_refresh_dirty());
    append_active(&mut workbench, "\n// no synchronous Git refresh\n");
    assert!(workbench.git_refresh_dirty());
    assert_eq!(workbench.git_summary(), before);
}
