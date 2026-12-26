// @author kongweiguang
#![deny(unsafe_code)]

//! Tab rail width budgeting, `80..180px` clamping, windowing, and Unicode-safe truncation.

use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::model::TabView;
use crate::workbench_app::tabs_state::{TAB_MAX_WIDTH_PX, TAB_MIN_WIDTH_PX, clamped_tab_width};

/// Returns tabs currently outside the visible rail window for `[v]` overflow selection.
pub(crate) fn hidden_tabs<'a>(context: &'a RenderContext<'_>) -> Vec<&'a TabView> {
    let tab_count = context.view.tabs.len().max(1);
    let label_cap = max_tab_label_chars(context.viewport.width.0, tab_count);
    let available = tab_rail_budget_px(context);
    let (range, _) = visible_tab_window(&context.view.tabs, available, label_cap);
    context
        .view
        .tabs
        .iter()
        .enumerate()
        .filter(|(index, _)| !range.contains(index))
        .map(|(_, tab)| tab)
        .collect()
}

/// Estimates tab-rail width available after stripes, docks, `[<][>]`, and right actions.
pub(super) fn tab_rail_budget_px(context: &RenderContext<'_>) -> f32 {
    let left_dock = if context.left_visible { 268.0 } else { 0.0 };
    let right_dock = if context.right_visible { 288.0 } else { 0.0 };
    let stripes_and_gaps = 64.0 + 16.0;
    let has_md = context
        .view
        .tabs
        .iter()
        .any(|tab| tab.active && tab.markdown);
    let nav_and_actions = 52.0 + if has_md { 156.0 } else { 80.0 };
    (context.viewport.width.0 - stripes_and_gaps - left_dock - right_dock - nav_and_actions).max(80.0)
}

/// Computes a bounded visible tab range anchored on the active tab.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Preserved wrapper for existing tab-window callers")
)]
pub(crate) fn visible_tab_window(
    tabs: &[TabView],
    available_width: f32,
    label_cap: usize,
) -> (std::ops::Range<usize>, usize) {
    visible_tab_window_with_offset(tabs, available_width, label_cap, None)
}

/// Computes a bounded visible tab range honoring an optional manual horizontal scroll offset.
pub(crate) fn visible_tab_window_with_offset(
    tabs: &[TabView],
    available_width: f32,
    label_cap: usize,
    scroll_offset: Option<usize>,
) -> (std::ops::Range<usize>, usize) {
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
    let budget = (available_width - 24.0).max(TAB_MIN_WIDTH_PX);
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

/// Conservatively estimates one tab's clamped width inside `[80.0, 180.0]`.
pub(super) fn estimate_tab_width(display_label: &str, dirty: bool) -> f32 {
    let text: f32 = display_label
        .chars()
        .map(|ch| if ch.is_ascii() { 7.2 } else { 12.5 })
        .sum();
    let raw = 56.0 + text + if dirty { 4.0 } else { 0.0 };
    clamped_tab_width(raw)
}

/// Computes a compact tab-label character cap keeping labels readable inside `80..180px`.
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
    let usable = (capped - 56.0 - 12.5).max(0.0);
    let mut used = 0.0_f32;
    let mut fit = 0_usize;
    for ch in label.chars().take(max_chars.saturating_sub(1)) {
        let width = if ch.is_ascii() { 7.2 } else { 12.5 };
        if used + width > usable {
            break;
        }
        used += width;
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
    fn tabs_clamp_within_80_to_180_px_and_preserve_unicode() {
        assert!((TAB_MIN_WIDTH_PX..=TAB_MAX_WIDTH_PX).contains(&estimate_tab_width("a", false)));
        assert!(
            (TAB_MIN_WIDTH_PX..=TAB_MAX_WIDTH_PX)
                .contains(&estimate_tab_width("extremely_long_filename_here_123456.rs", true))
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
}
