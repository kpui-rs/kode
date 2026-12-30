// @author kongweiguang
//! Unit tests for legacy 2-pane compatibility and general recursive split pane trees.

use std::collections::BTreeMap;

use super::*;

const P: EditorGroupId = EditorGroupId::Primary;
const S: EditorGroupId = EditorGroupId::Secondary;

const fn v(id: u64) -> ViewId {
    ViewId::new(id)
}
const fn d(id: u64) -> DocumentId {
    DocumentId::new(id)
}

fn map_docs(entries: &[(u64, u64)]) -> BTreeMap<ViewId, DocumentId> {
    entries.iter().map(|&(vi, di)| (v(vi), d(di))).collect()
}

#[test]
fn independent_tab_lists_and_active_view_across_panes() {
    let mut layout = SplitLayoutState::new();
    assert!(!layout.focus_group(S));
    layout.open_view_in_group(P, v(1));
    layout.open_view_in_group(P, v(2));
    layout.open_view_in_group(S, v(3));
    assert!(layout.split_active);
    assert_eq!(layout.active_group, S);
    assert_eq!(layout.active_view_in(P), Some(v(2)));
    assert_eq!(layout.active_view_in(S), Some(v(3)));
    assert!(layout.focus_view_in_group(P, v(1)));
    assert_eq!(layout.active_view(), Some(v(1)));
    assert_eq!(layout.active_view_in(S), Some(v(3)));
    // Single-group ownership: moving a view detaches it from its old pane.
    layout.open_view_in_group(S, v(1));
    assert_eq!(layout.primary.tab_order, vec![v(2)]);
    assert_eq!(layout.secondary.tab_order, vec![v(3), v(1)]);
}

#[test]
fn shared_document_keeps_alive_until_last_view_closes_and_collapses_secondary() {
    let docs = map_docs(&[(1, 10), (2, 20), (3, 10)]);
    let doc_of = |vid| docs.get(&vid).copied();
    let mut layout = SplitLayoutState::new();
    layout.open_view_in_group(P, v(1));
    layout.open_view_in_group(P, v(2));
    let plan = layout.open_in_secondary_split(d(10), Some(v(1)), doc_of);
    assert!(plan.needs_new_view && plan.source_view == Some(v(1)) && !layout.split_active);
    layout.commit_secondary_split_view(v(3));
    assert!(layout.split_active);
    assert_eq!(layout.document_view_count(d(10), doc_of), 2);
    let reuse = layout.open_in_secondary_split(d(10), Some(v(1)), doc_of);
    assert!(!reuse.needs_new_view && reuse.reuse_existing_view == Some(v(3)));
    assert_eq!(
        layout.close_view_in_group(S, v(3), doc_of),
        CloseViewDisposition::KeepDocument {
            document_id: d(10),
            remaining_views: 1,
            collapsed_secondary: true,
        }
    );
    assert!(!layout.split_active && layout.active_group == P);
    assert_eq!(
        layout.close_view_in_group(P, v(1), doc_of),
        CloseViewDisposition::CloseDocumentIfCleanOrPrompt {
            document_id: d(10),
            collapsed_secondary: false,
        }
    );
    assert_eq!(
        layout.close_view_in_group(P, v(99), doc_of),
        CloseViewDisposition::NotFound
    );
}

#[test]
fn bulk_tab_close_planners_and_ratio_clamping() {
    let mut layout = SplitLayoutState::new();
    for id in 1..=4 {
        layout.open_view_in_group(P, v(id));
    }
    assert_eq!(layout.tabs_other_than(P, v(2)), vec![v(1), v(3), v(4)]);
    assert!(layout.tabs_other_than(P, v(9)).is_empty());
    assert_eq!(layout.tabs_to_right_of(P, v(2)), vec![v(3), v(4)]);
    assert!(layout.tabs_to_right_of(P, v(4)).is_empty());
    assert_eq!(
        layout.saved_tabs(P, |vid| vid.raw() % 2 == 0),
        vec![v(1), v(3)]
    );
    assert_eq!(layout.all_tabs(P), vec![v(1), v(2), v(3), v(4)]);
    assert_eq!(layout.set_ratio(0.05), MIN_SPLIT_RATIO);
    assert_eq!(layout.set_ratio(0.95), MAX_SPLIT_RATIO);
    assert_eq!(layout.set_ratio(f32::NAN), MAX_SPLIT_RATIO);
    assert_eq!(layout.set_ratio(0.45), 0.45);
    assert_eq!(EditorGroupId::from_raw(0), Some(P));
    assert_eq!(EditorGroupId::from_raw(1), Some(S));
    assert_eq!(EditorGroupId::from_raw(2), None);
}

#[test]
fn recursive_tree_supports_horizontal_vertical_cycle_and_auto_collapse() {
    let mut tree = SplitTreeState::new();
    let p0 = tree.focused();
    if let Some(p) = tree.pane_mut(p0) {
        p.insert_and_focus(v(1), None);
        p.insert_and_focus(v(2), None);
    }
    let p1 = tree
        .split_pane(p0, SplitAxisKind::Horizontal, false, Some(v(3)))
        .unwrap_or_else(|| panic!("horizontal split failed"));
    let p2 = tree
        .split_pane(p1, SplitAxisKind::Vertical, false, Some(v(4)))
        .unwrap_or_else(|| panic!("vertical split failed"));
    assert_eq!(tree.pane_count(), 3);
    assert_eq!(tree.pane_order(), vec![p0, p1, p2]);
    assert_eq!(tree.focused(), p2);

    // Focus cycling wraps cleanly forward and backward.
    assert_eq!(tree.cycle_focus(true), p0);
    assert_eq!(tree.cycle_focus(false), p2);

    // Moving the only tab out of p2 auto-collapses p2 cleanly.
    assert!(tree.move_tab(v(4), p2, p0, Some(1)));
    assert_eq!(tree.pane_count(), 2);
    assert_eq!(tree.pane_order(), vec![p0, p1]);
    assert_eq!(
        tree.pane(p0).map(|p| p.tab_order.clone()),
        Some(vec![v(1), v(4), v(2)])
    );

    // Same-pane reorder shifts tab order cleanly.
    assert!(tree.move_tab(v(2), p0, p0, Some(0)));
    assert_eq!(
        tree.pane(p0).map(|p| p.tab_order.clone()),
        Some(vec![v(2), v(1), v(4)])
    );

    // Closing the last remaining split merges back to single pane.
    let orphaned = tree.close_pane(p1);
    assert_eq!(orphaned, vec![v(3)]);
    assert!(!tree.is_split());
    assert_eq!(tree.focused(), p0);
    assert!(tree.close_pane(p0).is_empty());
}

#[test]
fn split_ratio_enforces_160px_minimum_and_round_trips_session_snapshot() {
    let mut tree = SplitTreeState::new();
    let p0 = tree.focused();
    if let Some(p) = tree.pane_mut(p0) {
        p.insert_and_focus(v(10), None);
        p.scroll_line = 42;
        p.scroll_col = 4;
    }
    let p1 = tree
        .split_pane(p0, SplitAxisKind::Vertical, false, Some(v(20)))
        .unwrap_or_else(|| panic!("vertical split failed"));
    if let Some(p) = tree.pane_mut(p1) {
        p.scroll_line = 120;
    }
    let clamped = tree
        .set_ratio_clamped(SplitId(0), 0.05, 800.0, MIN_EDITOR_PANE_PX)
        .unwrap_or_else(|| panic!("ratio update failed"));
    assert!((clamped - 0.2).abs() < 1e-4);
    let clamped_hi = tree
        .set_ratio_clamped(SplitId(0), 0.99, 800.0, MIN_EDITOR_PANE_PX)
        .unwrap_or_else(|| panic!("ratio update failed"));
    assert!((clamped_hi - 0.8).abs() < 1e-4);
    let clamped_tight = clamp_ratio_for_min_pane(0.01, 500.0, MIN_EDITOR_PANE_PX);
    assert!((clamped_tight * 500.0 - MIN_EDITOR_PANE_PX).abs() < 1.0);

    // Double-click resets ratio to 0.5.
    assert!(tree.reset_ratio(SplitId(0)));
    assert_eq!(tree.root().divider_info(SplitId(0)), Some((SplitAxisKind::Vertical, 0.5)));

    let views = [v(10), v(20)];
    let snap = tree.to_session_snapshot(|vid| views.iter().position(|x| *x == vid));
    let restored = SplitTreeState::from_session_snapshot(&snap, |i| views.get(i).copied());
    assert_eq!(restored.pane_count(), 2);
    assert_eq!(
        restored.root().divider_info(SplitId(0)),
        Some((SplitAxisKind::Vertical, 0.5))
    );
    assert_eq!(restored.pane(PaneId(0)).map(|p| p.scroll_line), Some(42));
    assert_eq!(restored.pane(PaneId(1)).map(|p| p.scroll_line), Some(120));
    assert_eq!(restored.focused(), PaneId(1));

    // Legacy SplitLayoutState exposes Split Down / axis switching and tree projection cleanly.
    let mut layout = SplitLayoutState::new();
    assert_eq!(layout.axis(), SplitAxisKind::Horizontal);
    layout.set_axis(SplitAxisKind::Vertical);
    assert_eq!(layout.axis(), SplitAxisKind::Vertical);
    layout.open_view_in_group(P, v(1));
    layout.open_view_in_group(S, v(2));
    let projected = layout.to_split_tree();
    assert_eq!(projected.pane_count(), 2);
    assert_eq!(projected.root().dividers().len(), 1);
    assert_eq!(p0.raw(), 0);
    assert_eq!(SplitId(0).raw(), 0);
    assert_eq!(
        SplitAxisKind::from_dock_axis(SplitAxisKind::Vertical.to_dock_axis()),
        SplitAxisKind::Vertical
    );
    assert!(tree.focus_pane(p0));
    assert!(tree.move_active_tab_to_other_pane().is_some());
    tree.unsplit_all();
    assert_eq!(tree.pane_count(), 1);
}

#[test]
fn corrupt_session_snapshot_materializes_missing_pane_and_keeps_valid_focus() {
    use super::tree_session::{SessionPaneSnapshot, SessionSplitNode, SessionSplitSnapshot};
    let corrupt = SessionSplitSnapshot {
        tree: SessionSplitNode::Split {
            axis: SplitAxisKind::Horizontal,
            ratio: 0.5,
            first: Box::new(SessionSplitNode::Pane { index: 5 }),
            second: Box::new(SessionSplitNode::Pane { index: 9 }),
        },
        panes: vec![SessionPaneSnapshot {
            tabs: vec![0],
            active: Some(0),
            scroll_line: 0,
            scroll_col: 0,
        }],
        focused_index: 99,
    };
    let views = [v(42)];
    let restored = SplitTreeState::from_session_snapshot(&corrupt, |i| views.get(i).copied());
    assert!(restored.pane(restored.focused()).is_some());
    assert_eq!(restored.pane_count(), restored.pane_order().len());
}

#[test]
fn closing_last_primary_tab_collapses_split_and_promotes_secondary() {
    let docs = map_docs(&[(1, 10), (2, 20), (3, 30)]);
    let doc_of = |vid| docs.get(&vid).copied();
    let mut layout = SplitLayoutState::new();
    layout.open_view_in_group(P, v(1));
    layout.open_view_in_group(S, v(2));
    layout.open_view_in_group(S, v(3));
    assert!(layout.split_active);
    let disp = layout.close_view_in_group(P, v(1), doc_of);
    assert_eq!(
        disp,
        CloseViewDisposition::CloseDocumentIfCleanOrPrompt {
            document_id: d(10),
            collapsed_secondary: true,
        }
    );
    assert!(!layout.split_active, "must collapse to single-pane mode with zero empty dead panes");
    assert_eq!(layout.active_group, P);
    assert_eq!(layout.primary.tab_order, vec![v(2), v(3)]);
    assert_eq!(layout.primary.active_view, Some(v(3)));
    assert!(layout.secondary.is_empty());

    // Registry sync also collapses cleanly when primary disappears externally.
    layout.open_view_in_group(S, v(2));
    assert!(layout.split_active);
    layout.primary.tab_order.clear();
    layout.primary.active_view = None;
    layout.sync_with_registry(&[v(2), v(3)], Some(v(2)));
    assert!(!layout.split_active);
    assert_eq!(layout.active_group, P);
    assert_eq!(layout.primary.tab_order, vec![v(2), v(3)]);
    assert_eq!(layout.primary.active_view, Some(v(2)));
}
