// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for code-folding detection, indent guides, and density minimap projection.

use std::collections::BTreeSet;

use super::{
    FoldRange, FoldState, build_minimap_bands, build_minimap_bands_with_changes,
    detect_fold_ranges, indent_guide_columns, minimap_click_to_line,
};

#[test]
fn detects_brace_ranges_and_ignores_strings_and_comments() {
    let lines = [
        "fn main() {",
        "    // not a brace { here",
        "    let s = \"}\";",
        "    if true {",
        "        run_ok();",
        "    }",
        "}",
    ];
    let ranges = detect_fold_ranges(&lines);
    assert_eq!(
        ranges,
        vec![
            FoldRange {
                start_line: 0,
                end_line: 6
            },
            FoldRange {
                start_line: 3,
                end_line: 5
            },
        ]
    );
}

#[test]
fn detects_indent_ranges_when_no_braces_exist() {
    let lines = [
        "def greet():",
        "    if True:",
        "        return 1",
        "    return 0",
        "x = 2",
    ];
    let ranges = detect_fold_ranges(&lines);
    assert_eq!(
        ranges,
        vec![
            FoldRange {
                start_line: 0,
                end_line: 3
            },
            FoldRange {
                start_line: 1,
                end_line: 2
            },
        ]
    );
}

#[test]
fn fold_state_toggles_collapses_expands_and_reports_chevrons() {
    let ranges = vec![
        FoldRange {
            start_line: 0,
            end_line: 5,
        },
        FoldRange {
            start_line: 2,
            end_line: 4,
        },
    ];
    let mut state = FoldState::new();
    assert_eq!(state.chevron_for(0, &ranges), Some(false));
    assert_eq!(state.chevron_for(1, &ranges), None);

    assert!(state.toggle_with_ranges(2, &ranges));
    assert!(state.is_collapsed(2));
    assert!(!state.is_line_hidden(2));
    assert!(state.is_line_hidden(3));
    assert!(state.is_line_hidden(4));
    assert!(!state.is_line_hidden(5));
    assert_eq!(state.chevron_for(2, &ranges), Some(true));

    state.collapse_all(&ranges);
    assert!(state.is_collapsed(0));
    assert!(state.is_line_hidden(1));
    assert!(state.is_line_hidden(5));

    state.expand_all();
    assert!(!state.is_collapsed(0));
    assert!(!state.is_line_hidden(3));
}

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
fn detects_brace_ranges_ignores_rust_raw_strings() {
    let lines = [
        "fn demo() {",
        "    let s = r#\"{\"#;",
        "    let t = br#\"}\"\"#;",
        "    run();",
        "}",
    ];
    let ranges = detect_fold_ranges(&lines);
    assert_eq!(
        ranges,
        vec![FoldRange {
            start_line: 0,
            end_line: 4,
        }]
    );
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
    let snap = kode_editor::MinimapSnapshot::build(5_000, 64, |_| (kode_editor::MiniColor::Plain, 64));
    let bands = super::snapshot_to_bands(&snap);
    assert_eq!(bands.len(), 64);
    assert_eq!(bands[0].start_line, 1);
    assert_eq!(bands[63].end_line, 5_000);
}
