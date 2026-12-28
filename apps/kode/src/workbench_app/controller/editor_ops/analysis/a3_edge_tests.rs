// @author kongweiguang
#![deny(unsafe_code)]

//! A3 boundary tests: split panes, rapid tab switches, document lifecycle, and encoding.

use std::time::Duration;

use kode_buffer::{ByteOffset, TextEncoding};

use super::a3_tests::{
    TempWorkspace, active_text, assert_lsp_consistent, document_for_path, first_view_for,
    fold_anchors, fold_ranges, outline_lines, outline_names, wait_idle,
};

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Single split-pane flow asserts shared analysis and independent pane state"
)]
fn split_view_shares_document_analysis_with_independent_panes() {
    let ws = TempWorkspace::new("split");
    ws.write(
        "main.rs",
        "fn first() {\n    let a = 1;\n}\nfn second() {\n    let b = 2;\n}\n",
    );
    let mut wb = ws.open_workbench();
    wb.open_file("main.rs")
        .unwrap_or_else(|error| panic!("open failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    let document_id = wb
        .registry
        .active_document_id()
        .unwrap_or_else(|| panic!("active document missing"));
    let primary_view = wb
        .registry
        .active_view()
        .unwrap_or_else(|| panic!("primary view missing"));
    wb.open_active_in_secondary_split()
        .unwrap_or_else(|error| panic!("split failed: {error}"));
    let secondary_view = wb
        .registry
        .active_view()
        .unwrap_or_else(|| panic!("secondary view missing"));
    assert_ne!(primary_view, secondary_view);
    assert_eq!(
        wb.registry
            .view(primary_view)
            .map(|view| view.document_id()),
        Some(document_id)
    );
    assert_eq!(
        wb.registry
            .view(secondary_view)
            .map(|view| view.document_id()),
        Some(document_id)
    );
    let shared_regions = fold_ranges(&wb);
    assert!(shared_regions.len() >= 2);
    let anchor = shared_regions[0].0;
    assert_eq!(wb.toggle_fold(anchor), Some(true));
    assert_eq!(fold_anchors(&wb), vec![anchor]);
    wb.place_cursor_at_byte(10, false);
    wb.scroll_active_vertical(1);
    let secondary_state = wb.active_view_state();

    wb.activate_view(primary_view)
        .unwrap_or_else(|error| panic!("activate primary failed: {error}"));
    assert!(
        fold_anchors(&wb).is_empty(),
        "collapsing in the secondary pane must not overwrite the primary pane"
    );
    assert_eq!(fold_ranges(&wb), shared_regions);
    wb.place_cursor_at_byte(4, false);
    wb.scroll_active_vertical(0);
    let primary_state = wb.active_view_state();
    assert_ne!(primary_state.offset, secondary_state.offset);

    let len = wb.active_buffer().map_or(0, |buffer| buffer.len());
    wb.edit_active(
        ByteOffset(len),
        ByteOffset(len),
        "\nfn added() {\n    let c = 3;\n}\n",
    )
    .unwrap_or_else(|error| panic!("split edit failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    assert!(active_text(&wb).contains("fn added"));
    let added_line = outline_lines(&wb)
        .into_iter()
        .find(|(name, _)| name == "added")
        .map(|(_, line)| line)
        .unwrap_or_else(|| panic!("added outline declaration missing"));
    assert!(
        fold_ranges(&wb)
            .iter()
            .any(|(start, _)| *start == added_line)
    );
    let secondary_after = wb
        .view_states
        .get(&secondary_view)
        .copied()
        .unwrap_or_default();
    assert_eq!(secondary_after.offset, secondary_state.offset);
    assert_eq!(secondary_after.scroll_line, secondary_state.scroll_line);
    let primary_regions = fold_ranges(&wb);
    assert_lsp_consistent(&wb);

    wb.activate_view(secondary_view)
        .unwrap_or_else(|error| panic!("activate secondary failed: {error}"));
    assert!(fold_anchors(&wb).contains(&anchor));
    assert_eq!(fold_ranges(&wb), primary_regions);
    assert_eq!(outline_names(&wb), vec!["first", "second", "added"]);
    assert_lsp_consistent(&wb);

    wb.activate_view(primary_view)
        .unwrap_or_else(|error| panic!("activate primary again failed: {error}"));
    assert!(!fold_anchors(&wb).contains(&anchor));
    assert!(!wb.editor_composition().has_pending_analysis());
}

#[test]
fn rapid_twenty_tab_switch_uses_cached_analysis_without_work() {
    let ws = TempWorkspace::new("rapid-tabs");
    let mut tabs = Vec::new();
    for index in 0..20_u64 {
        let rel = format!("t{index}.rs");
        ws.write(
            &rel,
            &format!("fn t{index}() {{\n    let v = {index};\n}}\n"),
        );
        tabs.push((rel, format!("t{index}")));
    }
    let mut wb = ws.open_workbench();
    let mut views = Vec::new();
    for (rel, name) in &tabs {
        wb.open_file(rel)
            .unwrap_or_else(|error| panic!("open {rel} failed: {error}"));
        wait_idle(&mut wb, Duration::from_secs(5));
        let document_id = document_for_path(&wb, &ws, rel);
        views.push((first_view_for(&wb, document_id), name.clone()));
    }
    let cached = wb.editor_composition().cached_analysis_document_count();
    assert!(cached >= 20);
    for _ in 0..2 {
        for (view_id, name) in &views {
            wb.activate_view(*view_id)
                .unwrap_or_else(|error| panic!("activate {name} failed: {error}"));
            assert!(
                !wb.editor_composition().has_pending_analysis(),
                "switch to {name} must not spawn analysis"
            );
            assert!(
                outline_names(&wb).iter().any(|symbol| symbol == name),
                "cached outline for {name} must display immediately"
            );
            assert!(!fold_ranges(&wb).is_empty());
            assert_eq!(
                active_text(&wb),
                format!("fn {name}() {{\n    let v = {};\n}}\n", &name[1..])
            );
            assert_eq!(
                wb.editor_composition().cached_analysis_document_count(),
                cached
            );
            assert_lsp_consistent(&wb);
        }
    }
}

#[test]
fn closing_last_view_removes_cached_analysis_and_cancels_work() {
    let ws = TempWorkspace::new("close-cache");
    let mut big = String::new();
    for index in 0..6000_u64 {
        big.push_str(&format!("fn f{index}() {{\n    let x = {index};\n}}\n"));
    }
    ws.write("big.rs", &big);
    let mut wb = ws.open_workbench();
    wb.open_file("big.rs")
        .unwrap_or_else(|error| panic!("open big failed: {error}"));
    let document_id = document_for_path(&wb, &ws, "big.rs");
    let view_id = first_view_for(&wb, document_id);
    let cached_with_big = wb.editor_composition().cached_analysis_document_count();
    wb.close_view(view_id)
        .unwrap_or_else(|error| panic!("close failed: {error}"));
    assert!(
        wb.editor_composition().cached_analysis_document_count() < cached_with_big,
        "closing the last reference must drop the cached analysis entry"
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while wb.editor_composition().has_pending_analysis() {
        let _ = wb.poll_deferred_analysis(std::time::Instant::now());
        assert!(
            std::time::Instant::now() < deadline,
            "closed document analysis work must cancel"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(wb.oldest_service_error().is_none());
}

#[test]
fn encoding_change_invalidates_and_reanalyzes_active_document() {
    let ws = TempWorkspace::new("encoding");
    ws.write("main.rs", "fn alpha() {\n    let x = 1;\n}\n");
    let mut wb = ws.open_workbench();
    wb.open_file("main.rs")
        .unwrap_or_else(|error| panic!("open failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    let ranges = fold_ranges(&wb);
    let outline = outline_lines(&wb);
    let text = active_text(&wb);
    wb.set_active_encoding(TextEncoding::Utf16Le)
        .unwrap_or_else(|error| panic!("encoding change failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    assert_eq!(active_text(&wb), text);
    assert_eq!(fold_ranges(&wb), ranges);
    assert_eq!(outline_lines(&wb), outline);
    assert_eq!(wb.active_encoding_kind(), TextEncoding::Utf16Le);
    assert_lsp_consistent(&wb);
}
