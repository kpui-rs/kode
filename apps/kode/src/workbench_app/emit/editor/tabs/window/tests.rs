// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for tab rail 2-pass width budgeting, divider accounting, and Unicode truncation.

use kode_core::services::ViewId;

use super::*;

fn tab(id: u64, label: &str, active: bool) -> TabView {
    TabView {
        view_id: ViewId::new(id),
        label: label.to_string(),
        path: label.to_string(),
        active,
        dirty: false,
        markdown: false,
    }
}

#[test]
fn tabs_clamp_within_bounds_and_preserve_unicode() {
    assert!((TAB_MIN_WIDTH_PX..=TAB_MAX_WIDTH_PX).contains(&estimate_tab_width("a", false)));
    assert!(
        (TAB_MIN_WIDTH_PX..=TAB_MAX_WIDTH_PX).contains(&estimate_tab_width(
            "extremely_long_filename_here_123456.rs",
            true
        ))
    );
    assert_eq!(truncate_tab_label("你好世界.rs", 4), "你好世…");
    let tabs: Vec<TabView> = (0..15)
        .map(|i| tab(i + 1, &format!("very_long_component_name_{i}.rs"), i == 7))
        .collect();
    let (range, hidden) = visible_tab_window(&tabs, 800.0, 24);
    assert!(hidden > 0);
    assert!(range.contains(&7));
    assert!(range.start > 0 && range.end < tabs.len());
}

#[test]
fn rail_fills_completely_before_overflowing() {
    // Six short tabs that comfortably fit a 900px rail must all be visible (zero hidden).
    let tabs: Vec<TabView> = (1..=6)
        .map(|i| tab(i, &format!("f{i}.rs"), i == 1))
        .collect();
    let (range, hidden) = visible_tab_window(&tabs, 900.0, 24);
    assert_eq!(
        hidden, 0,
        "narrow tabs must not overflow while space remains"
    );
    assert_eq!(range, 0..6);
    // As the rail contracts, the overflow count grows monotonically and never hides while
    // an entire measured tab (plus divider) would still fit in the leftover space.
    let mut prev_hidden = 0;
    for width in [820.0_f32, 700.0, 500.0, 360.0, 220.0] {
        let (range, hidden) = visible_tab_window(&tabs, width, 24);
        assert!(hidden >= prev_hidden, "hidden count regressed at {width}px");
        let visible_w: f32 = tabs[range.clone()]
            .iter()
            .map(|t| estimate_tab_width(&truncate_tab_label(&t.label, 24), t.dirty))
            .sum();
        let visible_divs: f32 = (range.start + 1..range.end)
            .map(|idx| divider_cost(&tabs[idx - 1], &tabs[idx]))
            .sum();
        let budget = width.max(TAB_MIN_WIDTH_PX);
        let next = range.end;
        if let Some(next_tab) = tabs.get(next) {
            let next_w =
                estimate_tab_width(&truncate_tab_label(&next_tab.label, 24), next_tab.dirty);
            let next_div = divider_cost(&tabs[next - 1], next_tab);
            assert!(
                visible_w + visible_divs + next_div + next_w > budget + 0.5,
                "hid a tab ({next}) that still fits within {width}px rail"
            );
        }
        prev_hidden = hidden;
    }
}

#[test]
fn tab_actions_reserve_overflow_button_only_in_pass_two() {
    let without_overflow = tab_actions_width_px(false, OverflowBtnSlot::Hidden);
    let with_overflow = tab_actions_width_px(false, OverflowBtnSlot::Reserved);
    // Reserving `[v]` adds one 24px button plus one 2px gap (`26px`).
    assert!((with_overflow - without_overflow - 26.0).abs() < f32::EPSILON);
    // Exact `TAB_CHROME_PX`: 2*10 pad + 16 icon + 16 close + 2*6 gaps = 64px.
    assert!((TAB_CHROME_PX - 64.0).abs() < f32::EPSILON);
}

#[test]
fn manual_scroll_offset_and_drag_reorder_preserve_all_views() {
    let tabs: Vec<TabView> = (1..=10)
        .map(|i| tab(i, &format!("component_{i}.rs"), i == 1))
        .collect();
    let (shifted, hidden) = visible_tab_window_with_offset(&tabs, 560.0, 24, Some(5));
    assert!(hidden > 0);
    assert!(shifted.start >= 4 && shifted.contains(&5));

    let mut shell = crate::workbench_app::tabs_state::TabShellState::default();
    let live: Vec<u64> = (1..=5).collect();
    assert!(shell.reorder_tab(4, 2, &live));
    let reordered = ordered_tabs(&tabs[..5], &shell.tab_order_override);
    let ids: Vec<u64> = reordered.iter().map(|t| t.view_id.raw()).collect();
    assert_eq!(ids, vec![1, 4, 2, 3, 5]);

    shell.scroll_tabs_by(2, 5);
    assert_eq!(shell.scroll_offset, 2);
    shell.scroll_tabs_by(-10, 5);
    assert_eq!(shell.scroll_offset, 0);
    shell.scroll_tabs_by(99, 5);
    assert_eq!(shell.scroll_offset, 4);
}

#[test]
fn fifty_cjk_tabs_and_shrinking_width_keep_active_tab_readable() {
    // 50 tabs with long CJK names: the active tab must always stay inside the window.
    let mut tabs: Vec<TabView> = (0..50)
        .map(|i| tab(i + 1, "文档组件序号很长的一个编辑标签.rs", i == 30))
        .collect();
    tabs[30].active = true;
    for width in [1600.0_f32, 1200.0, 900.0, 700.0, 480.0] {
        let (range, hidden) = visible_tab_window(&tabs, width, 24);
        assert!(range.contains(&30), "active tab dropped at {width}px");
        assert!(hidden > 0, "expected overflow at {width}px");
    }
}
