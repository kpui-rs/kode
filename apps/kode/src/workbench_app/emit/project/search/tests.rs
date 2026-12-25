// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for grouped search tree flattening, glob filtering, compact chips, and UTF-8 highlights.

use std::collections::BTreeSet;

use kode_core::search::SearchHit;
use kode_core::search_groups::GlobFilter;

use super::toolbar::{SearchMatchFlags, option_chips};
use super::tree::{
    GroupedSearchRow, build_grouped_rows, format_hit_snippet, format_line_number,
    split_display_path,
};
use crate::search_panel::view_state::{SearchFilterState, SearchTreeState};

fn hit(path: &str, line: u64, column: u64, matched_text: &str) -> SearchHit {
    SearchHit {
        path: path.to_owned(),
        line,
        column,
        matched_text: matched_text.to_owned(),
        snippet: std::sync::Arc::from(matched_text),
        snippet_match_bytes: 0..matched_text.len(),
    }
}

#[test]
fn groups_hits_by_file_and_tracks_collapse_and_expand_all() {
    let hits = vec![
        hit("src/main.rs", 10, 5, "alpha"),
        hit("src\\util.rs", 3, 1, "alpha"),
        hit("./src/main.rs", 25, 9, "alpha"),
        hit("Cargo.toml", 2, 1, "alpha"),
    ];
    let mut tree = SearchTreeState::new();
    let filter = GlobFilter::default();

    let (rows, summaries, stats) = build_grouped_rows(&hits, &filter, &tree);
    assert_eq!(stats.visible_files, 3);
    assert_eq!(stats.visible_matches, 4);
    assert_eq!(stats.row_count, 7);
    assert_eq!(summaries[0].path, "src/main.rs");
    assert_eq!(summaries[0].hit_count, 2);
    assert_eq!(summaries[1].path, "src/util.rs");
    assert_eq!(summaries[2].path, "Cargo.toml");

    // Verify all emitted node keys are strictly unique across headers and hit rows.
    let mut seen_keys = BTreeSet::new();
    for row in &rows {
        let key = match row {
            GroupedSearchRow::FileHeader { key, .. } | GroupedSearchRow::Hit { key, .. } => *key,
        };
        assert!(seen_keys.insert(key), "duplicate node key: {key:#x}");
    }

    // Collapsing one file hides only its indented hits while keeping the header visible.
    assert!(tree.toggle_file("src/main.rs"));
    let (collapsed_rows, _, collapsed_stats) = build_grouped_rows(&hits, &filter, &tree);
    assert_eq!(collapsed_stats.visible_files, 3);
    assert_eq!(collapsed_stats.visible_matches, 4);
    assert_eq!(collapsed_rows.len(), 5);
    assert!(matches!(
        &collapsed_rows[0],
        GroupedSearchRow::FileHeader {
            path,
            hit_count: 2,
            collapsed: true,
            ..
        } if path == "src/main.rs"
    ));

    // Collapse all keeps all three headers visible with zero hit rows.
    tree.collapse_all(summaries.iter().map(|s| s.path.as_str()));
    let (all_collapsed, _, _) = build_grouped_rows(&hits, &filter, &tree);
    assert_eq!(all_collapsed.len(), 3);

    tree.expand_all();
    let (expanded_again, _, _) = build_grouped_rows(&hits, &filter, &tree);
    assert_eq!(expanded_again.len(), 7);
}

#[test]
fn glob_include_and_exclude_inputs_filter_grouped_tree_live() {
    let hits = vec![
        hit("src/app.rs", 1, 1, "needle"),
        hit("src/gen/schema.rs", 2, 1, "needle"),
        hit("target/debug/out.rs", 3, 1, "needle"),
        hit("README.md", 4, 1, "needle"),
    ];
    let filters = SearchFilterState {
        open: true,
        include_spec: "*.rs".to_owned(),
        exclude_spec: "target/, src/gen/".to_owned(),
    };
    let compiled = filters.compile();
    let tree = SearchTreeState::new();
    let (rows, summaries, stats) = build_grouped_rows(&hits, &compiled, &tree);

    assert_eq!(stats.visible_files, 1);
    assert_eq!(stats.visible_matches, 1);
    assert_eq!(summaries[0].path, "src/app.rs");
    assert_eq!(rows.len(), 2);
}

#[test]
fn highlight_byte_ranges_handle_leading_trim_windowing_and_cjk_utf8() {
    let raw = "    let label = \"你好世界，全局搜索高亮\";\r\n";
    let token = "搜索";
    let raw_start = raw.find(token).unwrap_or_else(|| panic!("token missing"));
    let raw_end = raw_start + token.len();

    let (snippet, range) = format_hit_snippet(raw, raw_start, raw_end, 64);
    assert_eq!(snippet, "let label = \"你好世界，全局搜索高亮\";");
    let (start, end) = range.unwrap_or_else(|| panic!("expected highlight range"));
    assert_eq!(&snippet[start as usize..end as usize], token);

    // Narrow windowing keeps the matched CJK token visible and byte-accurate.
    let long_raw =
        "    prefix_segment_alpha_beta_gamma_delta 你好世界目标匹配 trailing_segment_omega_end";
    let long_token = "目标匹配";
    let l_start = long_raw
        .find(long_token)
        .unwrap_or_else(|| panic!("long token missing"));
    let l_end = l_start + long_token.len();
    let (windowed, win_range) = format_hit_snippet(long_raw, l_start, l_end, 20);
    assert!(windowed.starts_with('…'));
    assert!(windowed.ends_with('…'));
    let (ws, we) = win_range.unwrap_or_else(|| panic!("expected windowed highlight range"));
    assert_eq!(&windowed[ws as usize..we as usize], long_token);
}

#[test]
fn display_path_split_line_number_and_compact_chips_match_spec() {
    assert_eq!(
        split_display_path("apps\\kode\\src\\search_panel.rs"),
        ("search_panel.rs".to_owned(), "apps/kode/src".to_owned())
    );
    assert_eq!(
        split_display_path("Cargo.toml"),
        ("Cargo.toml".to_owned(), String::new())
    );
    assert_eq!(format_line_number(7), "   7");
    assert_eq!(format_line_number(1234), "1234");

    let chips = option_chips(SearchMatchFlags {
        case_sensitive: true,
        whole_word: false,
        regex: true,
    });
    assert_eq!(chips[0].label, "Aa");
    assert!(chips[0].active);
    assert_eq!(chips[1].label, "\\b");
    assert!(!chips[1].active);
    assert_eq!(chips[2].label, ".*");
    assert!(chips[2].active);
}
