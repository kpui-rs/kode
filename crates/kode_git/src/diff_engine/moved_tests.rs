// @author kongweiguang

//! Unit tests covering O(N) FNV-1a moved-block detection, thresholds, and perf caps.

use kode_buffer::DocumentRevision;

use super::{
    ConnectorKind, DiffCompareMode, DiffDocument, MAX_MOVED_SCAN_LINES, MIN_MOVED_BLOCK_LINES,
    compute_visible_connectors, detect_moved_blocks,
};
use crate::RepositoryRevision;

#[test]
fn detects_relocated_block_with_at_least_three_trimmed_non_empty_lines() {
    let old = "\
fn keep_top() {}
fn moved_helper() {
    let alpha = 10;
    let beta = 20;
}
fn mid_a() {}
fn mid_b() {}
fn mid_c() {}
fn mid_d() {}
fn keep_bottom() {}
";
    // Same 4-line block moved below mid_d with extra indentation.
    let new = "\
fn keep_top() {}
fn mid_a() {}
fn mid_b() {}
fn mid_c() {}
fn mid_d() {}
    fn moved_helper() {
        let alpha = 10;
        let beta = 20;
    }
fn keep_bottom() {}
";
    let doc = DiffDocument::compute(
        1,
        "moved.rs",
        DiffCompareMode::IndexVsWorktree,
        old,
        new,
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("diff failed: {e}"));
    let rows = doc.visible_rows();
    let mask = detect_moved_blocks(&rows);
    assert!(!mask.is_empty(), "expected moved block to be detected");
    assert!(mask.pairs[0].line_count >= MIN_MOVED_BLOCK_LINES);
    let removed_count = mask.removed_rows.iter().filter(|&&v| v).count();
    let added_count = mask.added_rows.iter().filter(|&&v| v).count();
    assert_eq!(removed_count, added_count);
    assert!(removed_count >= 3);

    let bands = compute_visible_connectors(&rows, 20.0, 0.0, rows.len() as f64 * 20.0)
        .unwrap_or_else(|e| panic!("connectors failed: {e}"));
    assert!(
        bands.iter().any(|b| b.kind == ConnectorKind::Moved),
        "expected ConnectorKind::Moved band in connector output"
    );
}

#[test]
fn ignores_short_blocks_under_three_lines_and_blank_only_triples() {
    let old = "\
let header = 1;
let short_a = 100;
let short_b = 200;
let mid_1 = 1;
let mid_2 = 2;
let mid_3 = 3;
let mid_4 = 4;
let footer = 2;
";
    let new = "\
let header = 1;
let mid_1 = 1;
let mid_2 = 2;
let mid_3 = 3;
let mid_4 = 4;
let short_a = 100;
let short_b = 200;
let footer = 2;
";
    let doc = DiffDocument::compute(
        2,
        "short.rs",
        DiffCompareMode::IndexVsWorktree,
        old,
        new,
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("diff failed: {e}"));
    assert!(
        detect_moved_blocks(&doc.visible_rows()).is_empty(),
        "two-line relocated block must stay classified as removed/added"
    );

    let old_ws = "top\n\n\n\nmid1\nmid2\nmid3\nend\n";
    let new_ws = "top\nmid1\nmid2\nmid3\n\n\n\nend\n";
    let doc_ws = DiffDocument::compute(
        3,
        "ws.rs",
        DiffCompareMode::IndexVsWorktree,
        old_ws,
        new_ws,
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("ws diff failed: {e}"));
    assert!(
        detect_moved_blocks(&doc_ws.visible_rows()).is_empty(),
        "blank-only runs must never be detected as moved code"
    );
}

#[test]
fn caps_moved_scan_above_max_moved_scan_lines() {
    let mut old = String::new();
    let mut new = String::new();
    let moved_block = "fn relocated_fn() {\n    let value = 42;\n    println!(\"{value}\");\n}\n";
    old.push_str(moved_block);
    for i in 0..=MAX_MOVED_SCAN_LINES {
        let line = format!("let filler_{i} = {i};\n");
        old.push_str(&line);
        new.push_str(&line);
    }
    new.push_str(moved_block);

    let doc = DiffDocument::compute(
        4,
        "huge.rs",
        DiffCompareMode::IndexVsWorktree,
        &old,
        &new,
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("huge diff failed: {e}"));
    let mut expanded = doc;
    let fold_ids: Vec<u64> = expanded.folds().iter().map(|f| f.fold_id).collect();
    for id in fold_ids {
        let _ = expanded.toggle_fold(id);
    }
    let rows = expanded.visible_rows();
    assert!(rows.len() > MAX_MOVED_SCAN_LINES);
    assert!(
        detect_moved_blocks(&rows).is_empty(),
        "diff exceeding MAX_MOVED_SCAN_LINES must skip moved-block scanning"
    );
}

#[test]
fn ignores_in_place_indentation_only_modified_rows() {
    let old = "\
fn a() {
    let x = 1;
    let y = 2;
    let z = 3;
}
";
    let new = "\
fn a() {
        let x = 1;
        let y = 2;
        let z = 3;
}
";
    let doc = DiffDocument::compute(
        5,
        "indent.rs",
        DiffCompareMode::IndexVsWorktree,
        old,
        new,
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("indent diff failed: {e}"));
    assert!(
        detect_moved_blocks(&doc.visible_rows()).is_empty(),
        "in-place re-indented Modified lines must not pair with themselves"
    );
}
