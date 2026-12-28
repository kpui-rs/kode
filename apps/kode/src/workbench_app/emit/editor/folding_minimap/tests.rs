// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for indent guides and density minimap projection.

use std::collections::BTreeSet;

use super::{
    build_minimap_bands, build_minimap_bands_with_changes, indent_guide_columns,
    minimap_click_to_line,
};

#[test]
fn indent_guide_columns_handle_spaces_tabs_and_blank_lines() {
    assert_eq!(indent_guide_columns("", 4), Vec::<usize>::new());
    assert_eq!(indent_guide_columns("    ", 4), Vec::<usize>::new());
    assert_eq!(indent_guide_columns("fn x() {}", 4), Vec::<usize>::new());
    assert_eq!(indent_guide_columns("    let a = 1;", 4), vec![0]);
    assert_eq!(indent_guide_columns("        let b = 2;", 4), vec![0, 4]);
    assert_eq!(indent_guide_columns("\t\tlet c = 3;", 4), vec![0, 4]);
    assert_eq!(indent_guide_columns("  let d = 4;", 4), Vec::<usize>::new());
    assert_eq!(indent_guide_columns("    x", 0), Vec::<usize>::new());
}

#[test]
fn minimap_bands_and_click_mapping_are_bounded_and_monotonic() {
    let lines = [
        "",
        "let x = 1;",
        "let very_long_identifier_value = compute_something_important(alpha, beta, gamma);",
        "    // another dense line of source code with meaningful tokens inside",
        "",
        "fn end() {}",
    ];
    let plain = build_minimap_bands(&lines, 3);
    assert!(plain.iter().all(|b| !b.has_change));

    let mut changed = BTreeSet::new();
    changed.insert(2);
    let bands = build_minimap_bands_with_changes(&lines, &changed, 3);
    assert_eq!(bands.len(), 3);
    assert_eq!(bands[0].start_line, 0);
    assert_eq!(bands[2].end_line, 5);
    assert!(!bands[0].has_change);
    assert!(bands[1].has_change);
    assert!(bands[1].density_0_to_4 >= bands[0].density_0_to_4);
    assert!(bands.iter().all(|b| b.density_0_to_4 <= 4));

    assert_eq!(minimap_click_to_line(0.0, 200.0, 100), 0);
    assert_eq!(minimap_click_to_line(200.0, 200.0, 100), 99);
    assert_eq!(minimap_click_to_line(100.0, 200.0, 101), 50);
    assert_eq!(minimap_click_to_line(-5.0, 200.0, 50), 0);
    assert_eq!(minimap_click_to_line(f32::NAN, 200.0, 50), 0);
    assert_eq!(minimap_click_to_line(10.0, 0.0, 50), 0);
    assert_eq!(minimap_click_to_line(10.0, 200.0, 0), 0);
}

#[test]
fn active_indent_guides_span_blank_lines_and_highlight_cursor_scope() {
    let lines = [
        "fn demo() {",
        "    if true {",
        "        work();",
        "",
        "        more();",
        "    }",
        "}",
    ];
    let guides = super::compute_indent_guides(&lines, 4, 4);
    assert_eq!(guides[0].len(), 0);
    assert_eq!(guides[2].len(), 2);
    assert!(!guides[2][0].active);
    assert!(guides[2][1].active);
    // Interior blank line preserves both enclosing guides.
    assert_eq!(guides[3].len(), 2);
    assert!(guides[3][1].active);
}

#[test]
fn document_wide_minimap_snapshot_stays_stable_across_5000_lines() {
    let snap =
        kode_editor::MinimapSnapshot::build(5_000, 64, |_| (kode_editor::MiniColor::Plain, 64));
    let bands = super::snapshot_to_bands(&snap);
    assert_eq!(bands.len(), 64);
    assert_eq!(bands[0].start_line, 1);
    assert_eq!(bands[63].end_line, 5_000);
}
