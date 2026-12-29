// @author kongweiguang
//! Unit tests for split-pane size clamping, 160px minimums, and unified semantic node keys.

use super::*;

#[test]
fn compute_split_pane_widths_clamps_ratio_and_reserves_divider() {
    assert_eq!(compute_split_pane_widths(1001.0, 0.5), (500.0, 500.0));
    assert_eq!(compute_split_pane_widths(1001.0, 0.05), (200.0, 800.0));
    assert_eq!(compute_split_pane_widths(1001.0, 0.99), (800.0, 200.0));
    assert_eq!(compute_split_pane_widths(801.0, f32::NAN), (400.0, 400.0));
    assert_eq!(compute_split_pane_widths(0.5, 0.5), (0.0, 0.0));
}

#[test]
fn compute_split_pane_sizes_enforces_160px_minimum_on_both_sides() {
    let (a, b) = compute_split_pane_sizes(501.0, 0.2);
    assert_eq!(a, 160.0);
    assert_eq!(b, 340.0);
    let (c, d) = compute_split_pane_sizes(501.0, 0.8);
    assert_eq!(c, 340.0);
    assert_eq!(d, 160.0);
    assert_eq!(compute_split_pane_sizes(1001.0, f32::NAN), (500.0, 500.0));
}

#[test]
fn split_semantic_node_keys_are_distinct_across_arbitrary_panes() {
    assert_eq!(pane_divider_key(0), SPLIT_DIVIDER_KEY);
    let keys = [
        split_pane_node_key(EditorGroupId::Primary),
        split_pane_node_key(EditorGroupId::Secondary),
        pane_node_key(2),
        split_tabbar_node_key(EditorGroupId::Primary),
        split_tabbar_node_key(EditorGroupId::Secondary),
        pane_tabbar_key(2),
        split_surface_node_key(EditorGroupId::Primary),
        split_surface_node_key(EditorGroupId::Secondary),
        pane_surface_key(2),
        pane_lines_key(0),
        pane_lines_key(1),
        pane_lines_key(2),
        pane_scrollbar_key(0),
        pane_scrollbar_key(1),
        pane_scrollbar_key(2),
        SPLIT_DIVIDER_KEY,
        pane_divider_key(1),
    ];
    for i in 0..keys.len() {
        for j in (i + 1)..keys.len() {
            assert_ne!(keys[i], keys[j], "key collision at ({i}, {j})");
        }
    }
}
