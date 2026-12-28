// @author kongweiguang
#![deny(unsafe_code)]

//! A3 behavior tests for global replace analysis routing on open and unopened files.

use std::fs;
use std::time::{Duration, Instant};

use kode_buffer::ByteOffset;
use kode_core::search::ReplaceReloadAction;
use kode_core::services::ResourceKey;

use super::a3_tests::{
    TempWorkspace, active_text, assert_lsp_consistent, document_for_path, first_view_for,
    fold_ranges, outline_lines, spans_for, wait_idle,
};

#[test]
fn global_replace_on_clean_open_file_reloads_analysis_and_protects_dirty() {
    let ws = TempWorkspace::new("global-open");
    ws.write("clean.rs", "fn clean() {\n    let foo = 2;\n}\n");
    ws.write("dirty.rs", "fn dirty() {\n    let foo = 1;\n}\n");
    let mut wb = ws.open_workbench();
    wb.open_file("clean.rs")
        .unwrap_or_else(|error| panic!("open clean failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    wb.open_file("dirty.rs")
        .unwrap_or_else(|error| panic!("open dirty failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    wb.edit_active(ByteOffset(0), ByteOffset(0), "// dirty\n")
        .unwrap_or_else(|error| panic!("dirty edit failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    let dirty_doc = document_for_path(&wb, &ws, "dirty.rs");
    let clean_doc = document_for_path(&wb, &ws, "clean.rs");
    let dirty_view = first_view_for(&wb, dirty_doc);
    let clean_view = first_view_for(&wb, clean_doc);
    let clean_key = ResourceKey::File(
        fs::canonicalize(ws.path.join("clean.rs"))
            .unwrap_or_else(|error| panic!("canonicalize: {error}")),
    );
    let clean_text = wb
        .active_doc_text_for_key(&clean_key)
        .unwrap_or_else(|| panic!("clean text missing"));
    let dirty_text = active_text(&wb);
    let snapshots = wb.capture_global_replace_snapshots(
        wb.workspace_gen(),
        vec![
            ("clean.rs".to_owned(), spans_for(&clean_text, "foo")),
            ("dirty.rs".to_owned(), spans_for(&dirty_text, "foo")),
        ],
    );
    assert!(snapshots.1.is_empty());
    let (report, actions) = wb.execute_confirmed_global_replace_actions(&snapshots.0, "bar");
    assert_eq!(report.replaced_matches, 2, "report={report:?}");
    assert!(actions.contains(&ReplaceReloadAction::ReloadedClean("clean.rs".to_owned())));
    assert!(
        !actions.iter().any(|action| matches!(
            action,
            ReplaceReloadAction::ConflictDirtyBuffer { path, .. } if path == "dirty.rs"
        )),
        "dirty buffer must be applied through undo: {actions:?}"
    );
    wait_idle(&mut wb, Duration::from_secs(5));
    assert_eq!(
        active_text(&wb),
        "// dirty\nfn dirty() {\n    let bar = 1;\n}\n"
    );
    let dirty_after_first = active_text(&wb);

    wb.activate_view(clean_view)
        .unwrap_or_else(|error| panic!("activate clean failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    assert_eq!(active_text(&wb), "fn clean() {\n    let bar = 2;\n}\n");
    assert_eq!(outline_lines(&wb), vec![("clean".to_owned(), 0)]);
    assert!(fold_ranges(&wb).iter().any(|(start, _)| *start == 0));
    assert_lsp_consistent(&wb);

    wb.activate_view(dirty_view)
        .unwrap_or_else(|error| panic!("activate dirty failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    let dirty_snapshot = wb.capture_global_replace_snapshots(
        wb.workspace_gen(),
        vec![("dirty.rs".to_owned(), spans_for(&dirty_after_first, "bar"))],
    );
    assert!(dirty_snapshot.1.is_empty());
    let (report, reloaded) = wb.execute_confirmed_global_replace(&dirty_snapshot.0, "baz");
    assert_eq!(report.replaced_matches, 1, "report={report:?}");
    assert!(reloaded.is_empty());
    wait_idle(&mut wb, Duration::from_secs(5));
    assert_eq!(
        active_text(&wb),
        "// dirty\nfn dirty() {\n    let baz = 1;\n}\n"
    );
    assert_eq!(outline_lines(&wb), vec![("dirty".to_owned(), 1)]);
    assert!(fold_ranges(&wb).iter().any(|(start, _)| *start == 1));
    assert_lsp_consistent(&wb);
}

#[test]
fn global_replace_on_unopened_files_creates_no_editor_analysis_task() {
    let ws = TempWorkspace::new("global-unopened");
    ws.write("closed.rs", "fn closed() {\n    let foo = 1;\n}\n");
    let mut wb = ws.open_workbench();
    let text = "fn closed() {\n    let foo = 1;\n}\n";
    let snapshots = wb.capture_global_replace_snapshots(
        wb.workspace_gen(),
        vec![("closed.rs".to_owned(), spans_for(text, "foo"))],
    );
    assert!(snapshots.1.is_empty());
    let (report, actions) = wb.execute_confirmed_global_replace_actions(&snapshots.0, "bar");
    assert_eq!(report.replaced_matches, 1);
    assert!(
        actions
            .iter()
            .all(|action| !matches!(action, ReplaceReloadAction::ReloadedClean(_)))
    );
    let deadline = Instant::now() + Duration::from_millis(120);
    while Instant::now() < deadline {
        let _ = wb.poll_deferred_analysis(Instant::now());
        assert!(
            !wb.editor_composition().has_pending_analysis(),
            "unopened global replace must not spawn editor analysis"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        fs::read_to_string(ws.path.join("closed.rs"))
            .unwrap_or_else(|error| panic!("read closed: {error}")),
        "fn closed() {\n    let bar = 1;\n}\n"
    );
}
