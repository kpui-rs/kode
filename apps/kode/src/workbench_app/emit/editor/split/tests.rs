// @author kongweiguang
//! Unit tests for split-pane width clamping and distinct semantic node keys.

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
fn split_semantic_node_keys_are_distinct() {
    let keys = [
        split_pane_node_key(EditorGroupId::Primary),
        split_pane_node_key(EditorGroupId::Secondary),
        split_tabbar_node_key(EditorGroupId::Primary),
        split_tabbar_node_key(EditorGroupId::Secondary),
        split_surface_node_key(EditorGroupId::Primary),
        split_surface_node_key(EditorGroupId::Secondary),
        SPLIT_DIVIDER_KEY,
    ];
    for i in 0..keys.len() {
        for j in (i + 1)..keys.len() {
            assert_ne!(keys[i], keys[j]);
        }
    }
}
