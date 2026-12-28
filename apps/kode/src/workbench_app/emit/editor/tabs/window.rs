// @author kongweiguang
#![deny(unsafe_code)]

//! Tab rail width budgeting, windowing, and Unicode-safe truncation.
//!
//! The rail budget is derived from the *real* editor column width (viewport minus the
//! responsive side-dock widths the shell actually lays out, the two 40px activity stripes,
//! and the splitter hit handles) minus the tabbar's horizontal padding and the trailing
//! action cluster. Tab widths are measured from real glyph advances via
//! [`text_width_px`](crate::workbench_app::font_metrics::text_width_px) so the rail fills
//! completely before any tab is pushed into the overflow menu.

use std::ops::Range;

use crate::workbench_app::chrome::tokens::{
    self, LEFT_DOCK, RIGHT_DOCK, SPLITTER_HIT_PX, STRIPE_W, TAB_FADE, TIGHT_GAP,
};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::font_metrics::text_width_px;
use crate::workbench_app::model::TabView;
use crate::workbench_app::shell_state::SideDockVisibility;
use crate::workbench_app::tabs_state::{TAB_MAX_WIDTH_PX, TAB_MIN_WIDTH_PX, clamped_tab_width};

/// Non-text chrome absorbed by one tab: `20px` horizontal padding + `16px` icon +
/// `16px` status slot + two `6px` gaps between icon/label/slot.
const TAB_CHROME_PX: f32 = 64.0;

/// One resolved tab-rail window shared by emission, `hidden_tabs`, and the `[v]` trigger.
///
/// Every consumer derives its slice from this single computation so the visible tabs,
/// the horizontal scroll offset, and the overflow list can never disagree.
pub(super) struct RailWindow {
    /// Ordered tabs (drag reorder override applied).
    pub(super) ordered: Vec<TabView>,
    /// Contiguous visible index range into `ordered`.
    pub(super) range: Range<usize>,
    /// Number of tabs outside `range`.
    pub(super) hidden: usize,
    /// Character cap applied to every label before width estimation.
    pub(super) label_cap: usize,
    /// Rail width available to the tab strip (already excludes actions and edge fades reserve).
    pub(super) available: f32,
}

/// Returns tabs currently outside the visible rail window for `[v]` overflow selection.
///
/// Uses the exact same ordered list, scroll offset, and budget as emission so the popup
/// can never list a tab that is actually visible (or omit one that is hidden).
pub(crate) fn hidden_tabs<'a>(context: &'a RenderContext<'_>) -> Vec<&'a TabView> {
    let window = rail_window(context);
    let mut hidden = Vec::new();
    for (index, tab) in window.ordered.iter().enumerate() {
        if window.range.contains(&index) {
            continue;
        }
        if let Some(original) = context
            .view
            .tabs
            .iter()
            .find(|candidate| candidate.view_id == tab.view_id)
        {
            hidden.push(original);
        }
    }
    hidden
}

/// Returns the number of tabs outside the current rail window (`0` means nothing to overflow).
pub(super) fn hidden_tab_count(context: &RenderContext<'_>) -> usize {
    rail_window(context).hidden
}

/// Computes the single authoritative tab-rail window for the current frame.
pub(super) fn rail_window(context: &RenderContext<'_>) -> RailWindow {
    let tab_ui = &context.shell.w6.tabs_ui;
    let ordered = ordered_tabs(&context.view.tabs, &tab_ui.tab_order_override);
    let label_cap = max_tab_label_chars(context.viewport.width.0, ordered.len().max(1));
    let available = tab_rail_budget_px(context);
    let offset = (tab_ui.scroll_offset > 0).then_some(tab_ui.scroll_offset);
    let (range, hidden) = visible_tab_window_with_offset(&ordered, available, label_cap, offset);
    RailWindow {
        ordered,
        range,
        hidden,
        label_cap,
        available,
    }
}

/// Computes the real logical width available to the tab strip.
///
/// Reads the responsive side-dock widths the shell actually lays out (via `W10` prefs),
/// subtracts the two activity stripes and the two 4px splitter hit handles, then removes
/// the tabbar's `2 * 4px` horizontal padding and the trailing action cluster width. When
/// `W10` is unavailable it falls back to the default dock metrics so the first frame before
/// commit still produces a sane budget.
pub(super) fn tab_rail_budget_px(context: &RenderContext<'_>) -> f32 {
    let editor_w = editor_column_width_px(context);
    if editor_w <= 0.0 {
        return TAB_MIN_WIDTH_PX;
    }
    let sp = tokens::spacing();
    let has_md = context
        .view
        .tabs
        .iter()
        .any(|tab| tab.active && tab.markdown);
    let horizontal_padding = 2.0 * sp.s4().0;
    let actions = tab_actions_width_px(has_md);
    (editor_w - horizontal_padding - actions).max(0.0)
}

/// Computes the real editor column width from the responsive side-dock metrics.
fn editor_column_width_px(context: &RenderContext<'_>) -> f32 {
    let viewport = context.viewport.width.0;
    if !viewport.is_finite() || viewport <= 0.0 {
        return 0.0;
    }
    let body = (viewport - 2.0 * STRIPE_W).max(0.0);
    let visibility = SideDockVisibility {
        left: context.left_visible,
        right: context.right_visible,
    };
    let (left_block, right_block) = match context.w10 {
        Some(w10) => {
            let left = w10.layout_prefs.effective_left_width(viewport, visibility);
            let right = w10.layout_prefs.effective_right_width(viewport, visibility);
            (
                dock_block_px(left, context.left_visible),
                dock_block_px(right, context.right_visible),
            )
        }
        None => (
            if context.left_visible {
                LEFT_DOCK + SPLITTER_HIT_PX
            } else {
                0.0
            },
            if context.right_visible {
                RIGHT_DOCK + SPLITTER_HIT_PX
            } else {
                0.0
            },
        ),
    };
    (body - left_block - right_block).max(0.0)
}

/// Returns the full width a dock consumes including its splitter hit handle, or `0` when hidden.
fn dock_block_px(width: f32, visible: bool) -> f32 {
    if visible && width.is_finite() && width > 0.0 {
        width + SPLITTER_HIT_PX
    } else {
        0.0
    }
}

/// Computes the trailing `[v] [+] [split]` (+ optional 3-icon Markdown track) cluster width.
///
/// Always reserves the `[v]` overflow button so the budget is stable regardless of whether
/// hidden tabs currently exist: deciding overflow with `[v]` already accounted for means a
/// "nothing hidden" result is monotonic and can never be contradicted by showing the trigger.
fn tab_actions_width_px(has_md: bool) -> f32 {
    let sp = tokens::spacing();
    let mut width = 24.0 * 3.0; // overflow [v], new tab [+], split
    let mut count = 3.0_f32;
    if has_md {
        // 3 x 24px segments + two 1px inner gaps + 2px padding on each side of the track.
        width += 3.0 * 24.0 + 2.0 * 1.0 + 2.0 * TIGHT_GAP.0;
        count += 1.0;
    }
    width + TIGHT_GAP.0 * (count - 1.0) + sp.s4().0
}

/// Computes a bounded visible tab range anchored on the active tab.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "Preserved wrapper for existing tab-window callers"
    )
)]
pub(crate) fn visible_tab_window(
    tabs: &[TabView],
    available_width: f32,
    label_cap: usize,
) -> (Range<usize>, usize) {
    visible_tab_window_with_offset(tabs, available_width, label_cap, None)
}

/// Computes a bounded visible tab range honoring an optional manual horizontal scroll offset.
///
/// When every tab fits, all are shown with no edge fades. Otherwise the two 24px edge fades
/// are reserved so the clamp fits the real rendered rail, and the window grows outward from
/// the active tab (or the manual scroll offset) filling as many tabs as truly fit.
pub(crate) fn visible_tab_window_with_offset(
    tabs: &[TabView],
    available_width: f32,
    label_cap: usize,
    scroll_offset: Option<usize>,
) -> (Range<usize>, usize) {
    if tabs.is_empty() {
        return (0..0, 0);
    }
    let widths: Vec<f32> = tabs
        .iter()
        .map(|tab| estimate_tab_width(&truncate_tab_label(&tab.label, label_cap), tab.dirty))
        .collect();
    let total: f32 = widths.iter().sum();
    if total <= available_width {
        return (0..tabs.len(), 0);
    }
    // Overflow: both 24px edge fades occupy the rail, so reserve them before clamping tabs.
    let budget = (available_width - 2.0 * TAB_FADE).max(TAB_MIN_WIDTH_PX);
    if let Some(offset) = scroll_offset {
        let mut start = offset.min(tabs.len() - 1);
        let mut end = start;
        let mut used = 0.0_f32;
        while end < tabs.len() && (end == start || used + widths[end] <= budget) {
            used += widths[end];
            end += 1;
        }
        while start > 0 && used + widths[start - 1] <= budget {
            start -= 1;
            used += widths[start];
        }
        return (start..end, tabs.len().saturating_sub(end - start));
    }
    let active = tabs.iter().position(|tab| tab.active).unwrap_or(0);
    let mut start = active;
    let mut end = active + 1;
    let mut used = widths[active];
    loop {
        let mut expanded = false;
        if end < tabs.len() && used + widths[end] <= budget {
            used += widths[end];
            end += 1;
            expanded = true;
        }
        if start > 0 && used + widths[start - 1] <= budget {
            start -= 1;
            used += widths[start];
            expanded = true;
        }
        if !expanded {
            break;
        }
    }
    (start..end, tabs.len().saturating_sub(end - start))
}

/// Measures one tab's clamped width inside `[TAB_MIN_WIDTH_PX, TAB_MAX_WIDTH_PX]`.
///
/// Uses real glyph advances at the title font size so ASCII and CJK labels are budgeted
/// accurately instead of with a fixed per-script guess. The dirty dot and close `×` share the
/// same `16px` status slot, so dirty state never changes tab width.
pub(super) fn estimate_tab_width(display_label: &str, _dirty: bool) -> f32 {
    let text = text_width_px(display_label, tokens::FONT_TITLE.0);
    let raw = TAB_CHROME_PX + text;
    let clamped = clamped_tab_width(raw);
    // Guard against a NaN from an uncalibrated backend so layout never collapses the tab.
    if clamped.is_finite() {
        clamped.clamp(TAB_MIN_WIDTH_PX, TAB_MAX_WIDTH_PX)
    } else {
        TAB_MIN_WIDTH_PX
    }
}

/// Computes a compact tab-label character cap keeping labels readable inside the rail.
pub(crate) fn max_tab_label_chars(viewport_width: f32, tab_count: usize) -> usize {
    if viewport_width < 520.0 {
        return (10_usize / tab_count.max(1)).max(4);
    }
    if viewport_width < 760.0 {
        return (24_usize / tab_count.max(1)).max(8);
    }
    24
}

/// Constrains one tab label cap so the rendered tab stays within `max_tab_width_px`.
pub(crate) fn fit_tab_label_chars(label: &str, max_chars: usize, max_tab_width_px: f32) -> usize {
    let capped = max_tab_width_px.min(TAB_MAX_WIDTH_PX);
    let full_width = estimate_tab_width(&truncate_tab_label(label, max_chars), false);
    if full_width <= capped {
        return max_chars;
    }
    let usable = (capped - TAB_CHROME_PX - 12.5).max(0.0);
    let mut used = 0.0_f32;
    let mut fit = 0_usize;
    for ch in label.chars().take(max_chars.saturating_sub(1)) {
        let char_w = text_width_px(&ch.to_string(), tokens::FONT_TITLE.0);
        if used + char_w > usable {
            break;
        }
        used += char_w;
        fit += 1;
    }
    fit.saturating_add(1).max(2).min(max_chars)
}

/// Applies `locked_tab_width_px` when consecutive tab closes lock rail widths against jumping.
pub(super) fn apply_locked_tab_width(
    writer: &mut kpui::prelude::SlotWriter,
    locked_width_px: Option<f32>,
) {
    let Some(width_px) = locked_width_px else {
        return;
    };
    if width_px.is_finite()
        && width_px >= TAB_MIN_WIDTH_PX
        && let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
            width_px.min(TAB_MAX_WIDTH_PX),
            0.0,
            0.0,
            0.0,
            kpui::prelude::LayoutOverrideFlags::FIXED_W,
        )
    {
        writer.set_layout_override(ov);
    }
}

/// Compact payload encoder for tab-rail horizontal scroll and drag-to-reorder events.
pub(crate) const TAB_RAIL_SCROLL_LEFT: u64 = 1;
pub(crate) const TAB_RAIL_SCROLL_RIGHT: u64 = 2;
pub(crate) const TAB_RAIL_DRAG_BEGIN_TAG: u64 = 3;
pub(crate) const TAB_RAIL_DRAG_OVER_TAG: u64 = 4;
pub(crate) const TAB_RAIL_DRAG_END: u64 = 5;

/// Packs a tab-rail action tag and `view_raw` ID into a single `u64` route payload.
pub(crate) const fn pack_tab_rail_action(tag: u64, view_raw: u64) -> u64 {
    (tag & 0xff) | (view_raw << 8)
}

/// Applies `order` override so dragged tabs stay in the user's chosen sequence.
pub(super) fn ordered_tabs(tabs: &[TabView], order: &[u64]) -> Vec<TabView> {
    if order.is_empty() {
        return tabs.to_vec();
    }
    let mut out = Vec::with_capacity(tabs.len());
    for &id in order {
        if let Some(tab) = tabs.iter().find(|t| t.view_id.raw() == id) {
            out.push(tab.clone());
        }
    }
    for tab in tabs {
        if !order.contains(&tab.view_id.raw()) {
            out.push(tab.clone());
        }
    }
    out
}

/// Truncates a tab label at a valid Unicode scalar boundary when constrained by viewport width.
pub(super) fn truncate_tab_label(label: &str, max_chars: usize) -> String {
    if label.chars().count() <= max_chars {
        return label.to_string();
    }
    let keep = max_chars.saturating_sub(1).max(1);
    let mut out: String = label.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_core::services::ViewId;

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
        // an entire measured tab would still fit in the leftover space.
        let mut prev_hidden = 0;
        for width in [820.0_f32, 700.0, 500.0, 360.0, 220.0] {
            let (range, hidden) = visible_tab_window(&tabs, width, 24);
            assert!(hidden >= prev_hidden, "hidden count regressed at {width}px");
            let visible_w: f32 = tabs[range.clone()]
                .iter()
                .map(|t| estimate_tab_width(&truncate_tab_label(&t.label, 24), t.dirty))
                .sum();
            let budget = (width - 2.0 * TAB_FADE).max(TAB_MIN_WIDTH_PX);
            let next = range.end;
            if let Some(next_tab) = tabs.get(next) {
                let next_w =
                    estimate_tab_width(&truncate_tab_label(&next_tab.label, 24), next_tab.dirty);
                // Either the next tab genuinely does not fit, or there is no leftover slack.
                assert!(
                    visible_w + next_w > budget + 0.5,
                    "hid a tab ({next}) that still fits within {width}px rail"
                );
            }
            prev_hidden = hidden;
        }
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
}
