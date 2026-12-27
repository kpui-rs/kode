// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests covering WP-C3 tab metadata, stacks, MRU cycling, drag buffers, and 3-pane dock.

use std::path::PathBuf;

use kode_core::services::ViewId;
use kode_core::workspace::GitFileStatus;
use kpui::dock::{DropZone, PanelId, SplitAxis};
use kpui::kernel::{Kernel, SlotWriter};
use kpui::types::{LocalNodeKey, NodeKey, Px, Rect, ScaleFactor, ScopeId, StyleId};

use super::dock_panes::RecursiveSplitState;
use super::{
    ClosedTabRecord, ClosedTabStack, MAX_CLOSED_TABS, MAX_NAV_HISTORY,
    MIN_SPLIT_PREVIEW_EDITOR_W, MruOrder, NavigationHistory, PreviewMode, TAB_DETACH_OUTSIDE_WINDOW_PX,
    TAB_DRAG_DETACH_VERTICAL_PX, TAB_EDGE_FADE_PX, TAB_HEIGHT, TAB_MAX_WIDTH_PX, TAB_MIN_WIDTH_PX,
    TAB_REORDER_SLIDE_MS, TAB_UNDERLINE_PX, TabBarScrollState, TabDragReorderState, TabMeta,
    TabRenameState, TabSlotVisual, clamped_tab_width, disambiguate_tab_titles, sort_pinned_first,
};

fn meta(scope: u64, path: &str) -> TabMeta {
    TabMeta {
        scope_id: ScopeId::from_raw(scope),
        panel_id: PanelId::new(scope).unwrap_or_else(|| panic!("non-zero panel")),
        path: Some(PathBuf::from(path)),
        title: path.rsplit(['/', '\\']).next().unwrap_or(path).to_string(),
        dirty: false,
        pinned: false,
        is_preview: false,
        preview_mode: PreviewMode::default_for_path(path),
        git_status: GitFileStatus::Clean,
    }
}

#[test]
fn closed_tab_stack_is_bounded_to_20_and_restores_lifo() {
    let mut stack = ClosedTabStack::new();
    let root_id = kpui::dock::DockTree::new().root();
    for i in 0..25_u32 {
        stack.push(ClosedTabRecord {
            path: PathBuf::from(format!("src/file_{i}.rs")),
            cursor: (i, i * 2),
            scroll_y: i as f32 * 10.0,
            pane_id: root_id,
            tab_index: i as usize,
        });
    }
    assert_eq!(stack.len(), MAX_CLOSED_TABS);
    assert_eq!(MAX_CLOSED_TABS, 20);
    for expected in (5..25_u32).rev() {
        let rec = stack.pop().unwrap_or_else(|| panic!("expected record"));
        assert_eq!(rec.path, PathBuf::from(format!("src/file_{expected}.rs")));
        assert_eq!(rec.cursor, (expected, expected * 2));
        assert_eq!(rec.scroll_y, expected as f32 * 10.0);
        assert_eq!(rec.tab_index, expected as usize);
    }
    assert!(stack.is_empty());
}

#[test]
fn navigation_history_bounds_to_100_and_supports_back_forward() {
    let mut nav = NavigationHistory::new();
    for i in 0..120_u32 {
        nav.record(PathBuf::from(format!("f_{i}.rs")), (i, 0));
    }
    assert_eq!(nav.back_len(), MAX_NAV_HISTORY);
    assert!(nav.can_go_back());
    assert!(!nav.can_go_forward());

    let prev = nav.go_back(Some((PathBuf::from("cur.rs"), 9, 1)));
    assert_eq!(prev, Some((PathBuf::from("f_119.rs"), 119, 0)));
    assert!(nav.can_go_forward());
    let next = nav.go_forward(Some((PathBuf::from("f_119.rs"), 119, 0)));
    assert_eq!(next, Some((PathBuf::from("cur.rs"), 9, 1)));
}

#[test]
fn mru_order_stays_frozen_while_ctrl_tab_cycling() {
    let mut mru = MruOrder::new();
    mru.commit_active(ScopeId::from_raw(1));
    mru.commit_active(ScopeId::from_raw(2));
    mru.commit_active(ScopeId::from_raw(3));
    assert_eq!(
        mru.ordered(),
        &[ScopeId::from_raw(3), ScopeId::from_raw(2), ScopeId::from_raw(1)]
    );

    assert_eq!(mru.step_cycle(false), Some(ScopeId::from_raw(2)));
    assert_eq!(mru.step_cycle(false), Some(ScopeId::from_raw(1)));
    // Must NOT mutate underlying MRU order until commit_cycle() runs.
    assert_eq!(
        mru.ordered(),
        &[ScopeId::from_raw(3), ScopeId::from_raw(2), ScopeId::from_raw(1)]
    );

    assert_eq!(mru.commit_cycle(), Some(ScopeId::from_raw(1)));
    assert_eq!(
        mru.ordered(),
        &[ScopeId::from_raw(1), ScopeId::from_raw(3), ScopeId::from_raw(2)]
    );
    assert!(!mru.is_cycling());
}

#[test]
fn preview_promote_pinned_dirty_dot_and_disambiguation() {
    let mut tab = meta(1, "a/mod.rs");
    tab.is_preview = true;
    assert_eq!(tab.slot_visual(false), TabSlotVisual::CloseIcon);
    tab.mark_dirty(true);
    assert!(!tab.is_preview);
    assert_eq!(tab.slot_visual(false), TabSlotVisual::DirtyDot);
    assert_eq!(tab.slot_visual(true), TabSlotVisual::CloseIcon);

    tab.set_pinned(true);
    assert!(!tab.accepts_middle_click_close());
    assert_eq!(tab.slot_visual(false), TabSlotVisual::DirtyDot);
    assert_eq!(tab.slot_visual(true), TabSlotVisual::PinIcon);

    let mut tabs = vec![meta(1, "a/mod.rs"), meta(2, "b/mod.rs"), meta(3, "c/lib.rs")];
    disambiguate_tab_titles(&mut tabs);
    assert_eq!(tabs[0].title, "a/mod.rs");
    assert_eq!(tabs[1].title, "b/mod.rs");
    assert_eq!(tabs[2].title, "lib.rs");

    tabs[2].set_pinned(true);
    sort_pinned_first(&mut tabs);
    assert_eq!(tabs[0].scope_id, ScopeId::from_raw(3));
}

#[test]
fn markdown_defaults_to_split_and_disables_split_under_484px() {
    assert_eq!(
        PreviewMode::default_for_path("docs/README.md"),
        Some(PreviewMode::Split)
    );
    assert_eq!(
        PreviewMode::default_for_path("notes.MARKDOWN"),
        Some(PreviewMode::Split)
    );
    assert_eq!(PreviewMode::default_for_path("main.rs"), None);
    assert!(!PreviewMode::is_split_allowed(MIN_SPLIT_PREVIEW_EDITOR_W - 1.0));
    assert!(PreviewMode::is_split_allowed(MIN_SPLIT_PREVIEW_EDITOR_W));
    assert_eq!(
        PreviewMode::Split.effective_for_width(483.0),
        PreviewMode::Source
    );
    assert_eq!(
        PreviewMode::Split.effective_for_width(484.0),
        PreviewMode::Split
    );
    assert_eq!(
        PreviewMode::Preview.effective_for_width(320.0),
        PreviewMode::Preview
    );
}

#[test]
fn tab_metrics_drag_buffer_slide_and_edge_fades() {
    assert_eq!(TAB_HEIGHT, 36.0);
    assert_eq!(TAB_UNDERLINE_PX, 2.0);
    assert_eq!(TAB_EDGE_FADE_PX, 24.0);
    assert_eq!(clamped_tab_width(20.0), TAB_MIN_WIDTH_PX);
    assert_eq!(clamped_tab_width(400.0), TAB_MAX_WIDTH_PX);
    assert_eq!(clamped_tab_width(f32::NAN), TAB_MIN_WIDTH_PX);

    let mut drag = TabDragReorderState {
        source_index: 0,
        target_index: 0,
        origin_x: 100.0,
        origin_y: TAB_HEIGHT * 0.5,
        pointer_x: 100.0,
        pointer_y: TAB_HEIGHT * 0.5,
        active: false,
        detach_to_split: false,
        detach_to_window: false,
        slide_started_ms: 100,
    };
    // Moving 10px past the tab rail remains inside the 18px vertical detach buffer.
    drag.update(
        140.0,
        TAB_HEIGHT + TAB_DRAG_DETACH_VERTICAL_PX - 1.0,
        0.0,
        TAB_HEIGHT,
        1280.0,
        820.0,
    );
    assert!(drag.active);
    assert!(!drag.detach_to_split);
    assert!(!drag.detach_to_window);
    drag.update(
        140.0,
        TAB_HEIGHT + TAB_DRAG_DETACH_VERTICAL_PX + 2.0,
        0.0,
        TAB_HEIGHT,
        1280.0,
        820.0,
    );
    assert!(drag.detach_to_split);
    drag.update(
        1280.0 + TAB_DETACH_OUTSIDE_WINDOW_PX + 2.0,
        80.0,
        0.0,
        TAB_HEIGHT,
        1280.0,
        820.0,
    );
    assert!(drag.detach_to_window);
    assert!((drag.slide_progress(100 + TAB_REORDER_SLIDE_MS) - 1.0).abs() < 1e-4);

    let mut scroll = TabBarScrollState {
        scroll_x: 0.0,
        total_width: 15.0 * 140.0,
        viewport_width: 800.0,
        locked_tab_width_px: None,
    };
    assert_eq!(scroll.edge_fades(), (false, true));
    scroll.scroll_to_reveal(900.0, 1040.0);
    assert_eq!(scroll.edge_fades(), (true, true));
    scroll.lock_width_on_close(132.0);
    assert_eq!(scroll.locked_tab_width_px, Some(132.0));
    scroll.unlock_width_on_exit();
    assert_eq!(scroll.locked_tab_width_px, None);

    let rename = TabRenameState::begin(7, "widget.rs");
    assert_eq!(rename.selection_end_byte, 6);
    assert_eq!(&rename.draft[..rename.selection_end_byte], "widget");
}

#[test]
fn recursive_3_pane_split_migrates_scope_without_unmount_and_collapses_empty() {
    let mut kernel = Kernel::new();
    let host_a = kernel.create_scope().unwrap_or_else(|e| panic!("{e:?}"));
    let host_b = kernel.create_scope().unwrap_or_else(|e| panic!("{e:?}"));
    let s1 = kernel.create_scope().unwrap_or_else(|e| panic!("{e:?}"));
    let s2 = kernel.create_scope().unwrap_or_else(|e| panic!("{e:?}"));
    let s3 = kernel.create_scope().unwrap_or_else(|e| panic!("{e:?}"));

    let mut w = SlotWriter::new();
    for (idx, s) in [s1, s2, s3].into_iter().enumerate() {
        w.sub_scope(NodeKey::from_str(&format!("ed/s/{idx}")), s);
    }
    kernel
        .reconcile(host_a, w.finish().unwrap_or_else(|e| panic!("{e:?}")))
        .unwrap_or_else(|e| panic!("{e:?}"));

    // Store live draft state inside s1 to prove zero unmount across nested splits.
    let mut draft_w = SlotWriter::new();
    draft_w.text_styled(
        NodeKey::from_str("ed/draft"),
        StyleId::DEFAULT,
        "unsaved=true",
    );
    kernel
        .reconcile(s1, draft_w.finish().unwrap_or_else(|e| panic!("{e:?}")))
        .unwrap_or_else(|e| panic!("{e:?}"));

    let mut dst_w = SlotWriter::new();
    dst_w.container(NodeKey::from_str("ed/dst"), StyleId::DEFAULT, |_| {});
    kernel
        .reconcile(host_b, dst_w.finish().unwrap_or_else(|e| panic!("{e:?}")))
        .unwrap_or_else(|e| panic!("{e:?}"));
    let dst_node = kernel
        .committed_scope_node_id(host_b, 0)
        .unwrap_or_else(|| panic!("dst slot"));

    let bounds = Rect::from_xywh(0.0, 0.0, 1200.0, 800.0);
    let mut state = RecursiveSplitState::new(bounds);
    let root = state.active_pane();

    let mut m1 = meta(s1.raw(), "src/a.rs");
    m1.mark_dirty(true);
    state.bind_external_scope(ViewId::new(1), s1);
    state.bind_external_scope(ViewId::new(2), s2);
    state.bind_external_scope(ViewId::new(3), s3);
    state
        .open_view_in_pane(root, ViewId::new(1), m1)
        .unwrap_or_else(|e| panic!("{e}"));
    let (left, right) = state
        .split_pane(root, SplitAxis::Horizontal, 0.5, ViewId::new(2), false)
        .unwrap_or_else(|e| panic!("{e}"));
    let (_top_right, bottom_right) = state
        .split_pane(right, SplitAxis::Vertical, 0.5, ViewId::new(3), false)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.pane_count(), 3);

    // Move dirty s1 from left into bottom_right via DockArea zero-unmount transfer.
    state
        .move_tab_zero_unmount(
            &mut kernel,
            left,
            0,
            bottom_right,
            DropZone::Center,
            dst_node,
            LocalNodeKey::semantic(NodeKey::from_str("ed/dst")),
        )
        .unwrap_or_else(|e| panic!("{e}"));

    // Emptied left pane auto-collapsed, leaving 2 active panes; s1 remains mounted & intact.
    assert_eq!(state.pane_count(), 2);
    assert!(state.find_pane_for_scope(s1).is_some());
    assert_eq!(
        kernel.parent_mount(s1),
        Some(dst_node),
        "scope must reparent without unmount"
    );

    let rects = state
        .compute_pane_rects(bounds, ScaleFactor::default())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(rects.len(), 2);
    for r in rects {
        assert!(r.logical().size.width.0 >= 500.0);
    }

    // Closing the sole tab in a pane collapses cleanly back down.
    let first_leaf = state.leaf_panes()[0];
    let _ = state.close_tab_and_collapse(first_leaf, 0);
    assert_eq!(state.pane_count(), 1);
    let _ = Px(0.0);
}
