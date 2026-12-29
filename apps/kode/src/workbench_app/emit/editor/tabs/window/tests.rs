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

#[test]
fn dwrite_tab_label_width_matches_shaped_advance_and_fallback_is_conservative() {
    let names = [
        "Cargo.toml",
        "settings.jsonc",
        "12-PRODUCTION-DESKTOP-HARDENING.md",
        "main.rs",
        "welcome_page.rs",
        "文档组件.rs",
    ];
    for name in names {
        let est = measure_tab_text_px(name, tokens::FONT_TITLE.0);
        let fallback =
            super::super::measure::estimate_proportional_text_px(name, tokens::FONT_TITLE.0);
        assert!(est > 0.0 && est.is_finite(), "invalid width for {name}: {est}");
        assert!(
            fallback > 0.0 && fallback.is_finite(),
            "invalid fallback for {name}: {fallback}"
        );
        #[cfg(windows)]
        {
            use kpui::text::{FontFamily, ParagraphRequest, TextBackend, TextSpanStyle};
            use kpui::types::Px;
            let fonts = crate::font_bundle::application_fonts();
            if let Ok((backend, _)) =
                kpui::text_windows::DirectWriteBackend::try_new_with_fonts_lenient(&fonts)
            {
                let req = ParagraphRequest::new(name, TextSpanStyle::new(Px(tokens::FONT_TITLE.0)))
                    .with_font_family_spec(FontFamily::UiSans);
                let real_w = backend
                    .layout_paragraph(&req)
                    .map(|l| l.metrics().advance_bounds().width.0)
                    .unwrap_or(0.0);
                assert!(
                    est >= real_w - 0.01,
                    "tab width underestimated {name}: est={est:.2} real={real_w:.2}"
                );
                assert!(
                    fallback >= real_w * 0.95,
                    "fallback underestimated {name}: fallback={fallback:.2} real={real_w:.2}"
                );
            }
        }
    }
}

fn effective_clipped_right(fp: &kpui::prelude::FramePlan, q: &kpui::scene::QuadInstance) -> f32 {
    let mut right = q.bounds[0] + q.bounds[2];
    let local_clip = (q.xform_and_clip >> 16) as usize;
    let mut maybe_clip = fp
        .draw_segments()
        .first()
        .and_then(|seg| seg.clip_ids.get(local_clip).copied());
    for _ in 0..32 {
        let Some(cid) = maybe_clip else {
            break;
        };
        let Some(rec) = fp.executable_clip(cid) else {
            break;
        };
        let b = rec.local_bounds();
        right = right.min(b[0] + b[2]);
        maybe_clip = rec.parent();
    }
    right
}

fn open_sample_tabs_session(
    dir: &std::path::Path,
    sample_names: &[&str],
    vw: f32,
    open_count: usize,
) -> crate::fixture::WorkbenchSession<kpui::prelude::HeadlessHost> {
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};
    use crate::workbench_app::messages::WorkbenchMsg;

    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(vw), Px(820.0))),
        dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    for i in 0..open_count {
        let name = if i < sample_names.len() {
            sample_names[i].to_owned()
        } else {
            format!("module_{i:02}_settings.jsonc")
        };
        let id = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .paths
            .borrow_mut()
            .intern(&name);
        session
            .dispatch_message(WorkbenchMsg::OpenFile(id))
            .unwrap_or_else(|e| panic!("{e}"));
    }
    session
}

fn assert_tabbar_frame_bounds(dir: &std::path::Path, sample_names: &[&str], vw: f32, open_count: usize) {
    use kpui::style::Overflow;

    let session = open_sample_tabs_session(dir, sample_names, vw, open_count);
    let editor_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.editor)
        .unwrap_or(&[]);
    let tabbar_key = kpui::prelude::NodeKey::from_str("kode/editor/tabbar");
    let rail_slot = editor_slots
        .iter()
        .find(|s| s.key == tabbar_key.child(1))
        .unwrap_or_else(|| panic!("missing tabs_scroll at vw={vw}"));
    let actions_slot = editor_slots
        .iter()
        .find(|s| s.key == tabbar_key.child(2))
        .unwrap_or_else(|| panic!("missing tab_actions at vw={vw}"));
    let rail_style = session
        .runtime
        .style_table()
        .get(rail_slot.style)
        .unwrap_or_else(|e| panic!("{e}"));
    let actions_style = session
        .runtime
        .style_table()
        .get(actions_slot.style)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(rail_style.layout().overflow().x, Overflow::Clip);
    assert_eq!(actions_style.layout().flex_shrink(), 0.0);
    assert_eq!(actions_style.layout().overflow().x, Overflow::Clip);

    let fp = session.runtime.frame_plan();
    let tabbar_quad = fp
        .quads()
        .iter()
        .find(|q| q.bounds[1] >= 38.0 && q.bounds[1] <= 42.0 && (q.bounds[3] - 36.0).abs() <= 1.0 && q.bounds[2] >= 200.0)
        .map(|q| q.bounds)
        .unwrap_or_else(|| panic!("missing tabbar quad at vw={vw} count={open_count}"));
    let (tabbar_left, tabbar_right) = (tabbar_quad[0], tabbar_quad[0] + tabbar_quad[2]);
    let rail_right = fp
        .quads()
        .iter()
        .filter(|q| q.bounds[1] >= 38.0 && q.bounds[1] <= 42.0 && (q.bounds[3] - 36.0).abs() <= 1.0 && (q.bounds[0] - (tabbar_left + 4.0)).abs() <= 1.0 && q.bounds[2] < tabbar_quad[2] - 20.0)
        .map(|q| q.bounds[0] + q.bounds[2])
        .next()
        .unwrap_or(tabbar_right);
    let max_underline_right = fp
        .quads()
        .iter()
        .filter(|q| q.bounds[1] >= 70.0 && q.bounds[1] <= 78.0 && q.bounds[3] >= 1.5 && q.bounds[3] <= 3.5 && q.bounds[0] >= tabbar_left && q.bounds[0] < tabbar_right)
        .map(|q| effective_clipped_right(fp, q))
        .fold(0.0_f32, f32::max);
    assert!(
        max_underline_right <= rail_right + 0.5,
        "active tab bled past tabs_scroll clip at vw={vw} count={open_count}: clipped_right={max_underline_right:.1} rail_right={rail_right:.1}"
    );
    let action_icon_left = fp
        .icon_instances()
        .iter()
        .filter(|ic| ic.pos[1] >= 40.0 && ic.pos[1] < 76.0 && ic.pos[0] >= rail_right - 1.0 && ic.pos[0] < tabbar_right)
        .map(|ic| ic.pos[0])
        .fold(f32::INFINITY, f32::min);
    if action_icon_left.is_finite() {
        assert!(
            max_underline_right <= action_icon_left + 0.5,
            "tab overlapped action icon at vw={vw} count={open_count}: tab_right={max_underline_right:.1} action_left={action_icon_left:.1}"
        );
    }
}

#[test]
fn tab_rail_window_and_frame_plan_never_overlap_actions_across_widths_and_counts() {
    let sample_names = [
        "Cargo.toml",
        "settings.jsonc",
        "12-PRODUCTION-DESKTOP-HARDENING.md",
        "main.rs",
        "welcome_page.rs",
        "README.md",
    ];
    for pane_w in [360.0_f32, 500.0, 720.0, 960.0, 1280.0] {
        let avail = (pane_w - 8.0 - tab_actions_width_px(false, OverflowBtnSlot::Reserved)).max(0.0);
        for count in 1..=25_usize {
            let tabs: Vec<TabView> = (0..count)
                .map(|i| tab(i as u64 + 1, sample_names[i % sample_names.len()], i == count - 1))
                .collect();
            let cap = max_tab_label_chars(pane_w, tabs.len());
            let (range, _) = visible_tab_window(&tabs, avail, cap);
            let used: f32 = tabs[range.clone()]
                .iter()
                .map(|t| estimate_tab_width(&truncate_tab_label(&t.label, cap), t.dirty))
                .sum::<f32>()
                + (range.start + 1..range.end)
                    .map(|idx| divider_cost(&tabs[idx - 1], &tabs[idx]))
                    .sum::<f32>();
            if range.len() > 1 {
                assert!(
                    used <= avail + 0.5,
                    "pane={pane_w} count={count} overflowed budget: used={used:.2} avail={avail:.2}"
                );
            }
        }
    }
    let dir = std::env::temp_dir().join(format!("kode-w7-tabs-bounds-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    for i in 0..12 {
        let name = if i < sample_names.len() {
            sample_names[i].to_owned()
        } else {
            format!("module_{i:02}_settings.jsonc")
        };
        std::fs::write(dir.join(name), "# sample\n").unwrap_or_else(|e| panic!("{e}"));
    }
    for vw in [500.0_f32, 720.0, 960.0, 1280.0] {
        for open_count in [1_usize, 5, 12] {
            assert_tabbar_frame_bounds(&dir, &sample_names, vw, open_count);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_pane_tabbar_budget_never_exceeds_pane_width_and_lock_clamps() {
    let sample_names = [
        "Cargo.toml",
        "settings.jsonc",
        "12-PRODUCTION-DESKTOP-HARDENING.md",
        "main.rs",
    ];
    for secondary in [false, true] {
        let actions_w = split_tab_actions_width_px(secondary);
        for pane_w in [360.0_f32, 500.0, 720.0, 960.0, 1280.0] {
            let available = (pane_w - actions_w).max(56.0);
            for count in 1..=25_usize {
                let tabs: Vec<TabView> = (0..count)
                    .map(|i| tab(i as u64 + 1, sample_names[i % sample_names.len()], i == 0))
                    .collect();
                let (full_r, full_h) = visible_tab_window(&tabs, available, 24);
                let (range, _hidden, rail_w) = if full_h == 0 {
                    (full_r, 0, available)
                } else {
                    let badge_w = split_overflow_badge_width_px(full_h);
                    let rw = (available - badge_w).max(56.0);
                    let (r, h) = visible_tab_window(&tabs, rw, 24);
                    (r, h, rw)
                };
                if range.len() > 1 {
                    let used: f32 = tabs[range.clone()]
                        .iter()
                        .map(|t| estimate_tab_width(&truncate_tab_label(&t.label, 24), t.dirty))
                        .sum::<f32>()
                        + (range.start + 1..range.end)
                            .map(|idx| divider_cost(&tabs[idx - 1], &tabs[idx]))
                            .sum::<f32>();
                    assert!(
                        used <= rail_w + 0.5,
                        "split secondary={secondary} pane={pane_w} count={count}: used={used:.2} rail={rail_w:.2}"
                    );
                }
            }
        }
    }
    let clamped = clamped_locked_tab_width(Some(200.0), 4, 480.0);
    assert!(clamped.is_some_and(|w| w * 4.0 + 3.0 <= 480.0 + 0.01));
    assert_eq!(clamped_locked_tab_width(Some(200.0), 6, 300.0), None);
}
