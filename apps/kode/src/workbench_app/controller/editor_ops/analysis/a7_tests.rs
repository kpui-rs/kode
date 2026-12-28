// @author kongweiguang
#![deny(unsafe_code)]

//! A7 tests: single fold source, unified commands, and display<->document mapping.
//!
//! These exercise the real `KodeWorkbench` (analysis-backed folds) so they cover the path the
//! user actually runs rather than a hand-built `FoldingMap`.

use std::time::Duration;

use kode_buffer::ByteOffset;

use super::a3_tests::{TempWorkspace, fold_anchors, fold_ranges, wait_idle};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::fold_layout::FoldCommand;
use crate::workbench_app::messages::chrome_layout::W10State;
use crate::workbench_app::shell_state::ShellState;

/// Builds a Rust source with one function whose body spans `body_lines`, then `filler` tail lines.
fn big_function_source(body_lines: usize, filler: usize) -> String {
    let mut source = String::from("fn big() {\n");
    for i in 0..body_lines {
        source.push_str(&format!("    let x{i} = {i};\n"));
    }
    source.push_str("}\n");
    for i in 0..filler {
        source.push_str(&format!("// filler {i}\n"));
    }
    source
}

fn open_ready(ws: &TempWorkspace, rel: &str) -> KodeWorkbench {
    let mut wb = ws.open_workbench();
    wb.open_file(rel)
        .unwrap_or_else(|error| panic!("open {rel} failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(10));
    wb
}

#[test]
fn function_header_folds_cleanly_and_fills_viewport_without_blank_tail() {
    let ws = TempWorkspace::new("a7-view");
    let source = big_function_source(498, 120);
    ws.write("big.rs", &source);
    let mut wb = open_ready(&ws, "big.rs");

    let (_, region_end) = fold_ranges(&wb)
        .into_iter()
        .find(|(start, _)| *start == 0)
        .expect("fn big must expose a fold region at line 0");
    assert!(
        region_end >= 400,
        "big function should span hundreds of lines"
    );

    // Mouse chevron click resolves to the shared Toggle command.
    assert!(wb.apply_fold_command(FoldCommand::Toggle { anchor: 0 }));
    assert!(fold_anchors(&wb).contains(&0), "region 0 collapsed");

    let view = wb.view();
    assert!(
        view.folding.display_row(1).is_none(),
        "collapsed body line 1 must be hidden"
    );
    assert_eq!(view.editor_display_rows, view.folding.display_row_count());
    assert!(
        view.editor_lines.len() > 5,
        "viewport must be filled with subsequent lines, got {}",
        view.editor_lines.len()
    );
    assert_eq!(
        view.editor_lines.first().map(|line| line.number),
        Some(1),
        "fold header stays the first visible row"
    );
    assert!(
        view.editor_lines
            .iter()
            .all(|line| view.folding.display_row(line.number - 1).is_some()),
        "no hidden line leaks into the emitted slice"
    );
    assert!(
        view.editor_lines
            .iter()
            .any(|line| line.number >= region_end + 2),
        "lines below the fold must render (no blank tail)"
    );
}

#[test]
fn display_row_and_document_line_round_trip_across_scroll_search_goto_and_undo() {
    let ws = TempWorkspace::new("a7-roundtrip");
    let source = big_function_source(40, 300);
    ws.write("big.rs", &source);
    let mut wb = open_ready(&ws, "big.rs");
    assert!(fold_ranges(&wb).iter().any(|(start, _)| *start == 0));

    // Collapse then verify display<->document identity for every emitted visible row.
    assert!(wb.apply_fold_command(FoldCommand::Toggle { anchor: 0 }));
    let view = wb.view();
    for line in &view.editor_lines {
        if let Some(row) = view.folding.display_row(line.number - 1) {
            assert_eq!(
                Some(line.number - 1),
                view.folding.physical_line(row),
                "row {row} must map back to document line {}",
                line.number - 1
            );
        }
    }

    // Scroll in display rows and confirm the mapping stays invertible.
    let visible = wb.visible_lines_count();
    wb.scroll_active_by_lines(3.0, visible);
    let top_display = wb.active_view_state().scroll_line;
    let top_physical = wb.physical_line_for_display(top_display);
    assert_eq!(
        wb.display_row_for_line(top_physical),
        top_display,
        "scroll anchor round-trips through display<->document"
    );

    // Searching inside a hidden body line auto-expands the enclosing fold.
    let needle = "let x5 =";
    let offset = source
        .find(needle)
        .unwrap_or_else(|| panic!("needle missing")) as u64;
    wb.select_byte_range(offset, offset + needle.len() as u64);
    assert!(
        wb.active_folding().display_row(5).is_some(),
        "search match inside a collapsed region auto-unfolds it"
    );

    // Go-to-line into a hidden region also auto-expands and lands on a visible row.
    assert!(wb.apply_fold_command(FoldCommand::Toggle { anchor: 0 }));
    wb.jump_to_line_col(7, 0);
    assert!(
        wb.active_folding().display_row(7).is_some(),
        "go-to-line into a collapsed region auto-unfolds it"
    );

    // Edit + undo keeps folds and display rows consistent via `FoldingMap::apply_edit`.
    wb.edit_active(ByteOffset(0), ByteOffset(0), "// hi\n")
        .unwrap_or_else(|error| panic!("edit failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(10));
    wb.undo_active()
        .unwrap_or_else(|error| panic!("undo failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(10));
    let view = wb.view();
    assert_eq!(view.editor_display_rows, view.folding.display_row_count());
    for line in &view.editor_lines {
        if let Some(row) = view.folding.display_row(line.number - 1) {
            assert_eq!(Some(line.number - 1), view.folding.physical_line(row));
        }
    }
}

#[test]
fn mouse_chevron_and_keyboard_fold_current_produce_identical_state() {
    let ws = TempWorkspace::new("a7-mouse-keyboard");
    let source = big_function_source(30, 0);
    ws.write("big.rs", &source);
    let mut wb = open_ready(&ws, "big.rs");
    assert!(fold_ranges(&wb).iter().any(|(start, _)| *start == 0));

    // Mouse path: toggle the header anchor directly.
    assert!(wb.apply_fold_command(FoldCommand::Toggle { anchor: 0 }));
    let mouse = fold_anchors(&wb);
    assert!(mouse.contains(&0));

    // Reset and reproduce through the keyboard `Ctrl+-` path (fold at caret).
    assert!(wb.apply_fold_command(FoldCommand::UnfoldAll));
    wb.place_cursor_at_byte(3, false);
    assert!(wb.apply_fold_command(FoldCommand::FoldCurrent));
    let keyboard = fold_anchors(&wb);
    assert_eq!(mouse, keyboard, "mouse click and keyboard fold must match");

    // `Ctrl+=` (unfold at caret) mirrors a second chevron click.
    wb.place_cursor_at_byte(3, false);
    assert!(wb.apply_fold_command(FoldCommand::UnfoldCurrent));
    assert!(
        fold_anchors(&wb).is_empty(),
        "Ctrl+= expands the enclosing fold"
    );
}

#[test]
fn nested_adjacent_eof_and_single_line_regions_are_distinct() {
    let ws = TempWorkspace::new("a7-shapes");
    // Nested + adjacent functions.
    ws.write(
        "shapes.rs",
        "fn outer() {\n    if true {\n        let a = 1;\n    }\n}\nfn next() {\n    let b = 2;\n}\n",
    );
    // Trailing function that ends at EOF without a trailing newline.
    ws.write("eof.rs", "fn tail() {\n    let z = 1;\n}");
    // A one-line body never folds.
    ws.write("single.rs", "fn s() { let x = 1; }\n");

    let mut wb = open_ready(&ws, "shapes.rs");
    let shapes = fold_ranges(&wb);
    assert!(shapes.iter().any(|(s, _)| *s == 0), "outer scope folds");
    assert!(shapes.iter().any(|(s, _)| *s == 1), "nested if folds");
    assert!(
        shapes.iter().any(|(s, _)| *s == 5),
        "adjacent function folds"
    );

    wb.open_file("eof.rs")
        .unwrap_or_else(|error| panic!("open eof: {error}"));
    wait_idle(&mut wb, Duration::from_secs(10));
    let eof = fold_ranges(&wb);
    assert!(
        eof.iter().any(|(s, e)| *s == 0 && *e + 1 >= 3),
        "function ending at EOF still folds to the last line"
    );

    wb.open_file("single.rs")
        .unwrap_or_else(|error| panic!("open single: {error}"));
    wait_idle(&mut wb, Duration::from_secs(10));
    assert!(
        !fold_ranges(&wb).iter().any(|(s, _)| *s == 0),
        "single-line body must not create a fold region"
    );
}

#[test]
fn session_restore_reproduces_identical_fold_state() {
    let ws = TempWorkspace::new("a7-session-ws");
    let store = TempWorkspace::new("a7-session-store");
    let source = "fn a() {\n    let x = 1;\n}\nfn b() {\n    let y = 2;\n}\n";
    ws.write("a.rs", source);
    let shell = ShellState::default();
    let w10 = W10State::default();
    let mut wb = open_ready(&ws, "a.rs");
    assert!(wb.apply_fold_command(FoldCommand::FoldAll));
    let original = fold_anchors(&wb);
    assert!(!original.is_empty());
    wb.save_session_to_dir(&store.path, &shell, &w10)
        .unwrap_or_else(|error| panic!("save session failed: {error}"));

    let mut restored = KodeWorkbench::new_skeleton(&ws.path)
        .unwrap_or_else(|error| panic!("restore init failed: {error}"));
    let mut shell2 = ShellState::default();
    let mut w10_2 = W10State::default();
    assert!(restored.restore_session_from_dir(&store.path, &mut shell2, &mut w10_2));
    wait_idle(&mut restored, Duration::from_secs(10));
    assert_eq!(
        fold_anchors(&restored),
        original,
        "restored session folds must match the saved anchors"
    );
}

#[test]
fn split_views_keep_independent_fold_state() {
    let ws = TempWorkspace::new("a7-split");
    let source = big_function_source(20, 0);
    ws.write("big.rs", &source);
    let mut wb = open_ready(&ws, "big.rs");
    let doc_id = wb
        .registry
        .active_document_id()
        .unwrap_or_else(|| panic!("active document missing"));

    wb.open_active_in_secondary_split()
        .unwrap_or_else(|error| panic!("split failed: {error}"));
    wb.sync_editor_views();
    let active = wb
        .active_view_id()
        .unwrap_or_else(|| panic!("active view missing"));
    let other = wb
        .registry
        .views_for_document(doc_id)
        .into_iter()
        .find(|view| *view != active)
        .expect("the other split pane view");

    assert!(wb.apply_fold_command(FoldCommand::Toggle { anchor: 0 }));
    assert!(wb.active_folding().collapsed_anchor_lines().contains(&0));
    let other_anchors = wb
        .editor
        .folding_for_view(other)
        .map(|map| map.collapsed_anchor_lines())
        .unwrap_or_default();
    assert!(
        !other_anchors.contains(&0),
        "the other split pane keeps its own independent fold state"
    );
}
