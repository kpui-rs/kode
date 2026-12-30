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

use super::measure::measure_tab_text_px;
use crate::workbench_app::chrome::tokens::{
    self, LEFT_DOCK, RIGHT_DOCK, SPLITTER_HIT_PX, STRIPE_W, TIGHT_GAP,
};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::{display_tab_label, tr_args};
use crate::workbench_app::model::TabView;
use crate::workbench_app::shell_state::{SideDockVisibility, effective_side_docks};
use crate::workbench_app::tabs_state::{TAB_MAX_WIDTH_PX, TAB_MIN_WIDTH_PX, clamped_tab_width};

/// Non-text chrome absorbed by one tab, derived from `chrome/layout/editor/tabs.rs`:
/// `2 * PANEL_INSET (10px)` + `16px` icon + `16px` status slot + `2 * s6 (6px)` gaps = `64px`.
const TAB_CHROME_PX: f32 = 64.0;
/// Sub-pixel shaping, hinting, and DPI rounding cushion added to each measured tab width.
const TAB_WIDTH_SAFETY_PX: f32 = 2.0;
/// Logical width of the `1px` divider emitted between adjacent non-active/non-hovered tabs.
const TAB_DIVIDER_PX: f32 = 1.0;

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

/// Computes the single authoritative tab-rail window using a clean 2-pass check.
///
/// Pass 1 tests all tabs against the full rail width without reserving `[v]`. Only when
/// tabs genuinely overflow does Pass 2 reserve `[v]` and fill tightly up to `[v] [split]`.
pub(super) fn rail_window(context: &RenderContext<'_>) -> RailWindow {
    let tab_ui = &context.shell.w6.tabs_ui;
    let ordered = ordered_tabs_with_pinned(&context.view.tabs, &tab_ui.tab_order_override, &tab_ui.pinned_views);
    let label_cap = max_tab_label_chars(context.viewport.width.0, ordered.len().max(1));
    let no_overflow_budget = tab_rail_budget_px(context);
    let (full_range, full_hidden) = visible_tab_window_with_offset(&ordered, no_overflow_budget, label_cap, None);
    if full_hidden == 0 {
        return RailWindow { ordered, range: full_range, hidden: 0, label_cap, available: no_overflow_budget };
    }
    let available = tab_rail_budget_overflow_px(context);
    let offset = (tab_ui.scroll_offset > 0).then_some(tab_ui.scroll_offset);
    let (range, hidden) = visible_tab_window_with_offset(&ordered, available, label_cap, offset);
    RailWindow { ordered, range, hidden, label_cap, available }
}

/// Whether the tab rail currently reserves width for the `[v]` overflow trigger.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OverflowBtnSlot {
    Hidden,
    Reserved,
}

/// Computes the logical width available to the tab strip when NO overflow `[v]` button is shown.
///
/// Reads the responsive side-dock widths the shell actually lays out (via `W10` prefs),
/// subtracts the two activity stripes and splitter handles, then removes the tabbar's
/// `2 * 4px` horizontal padding and the trailing `[split]` (+ optional Markdown) cluster.
pub(super) fn tab_rail_budget_px(context: &RenderContext<'_>) -> f32 {
    tab_rail_budget_for_overflow(context, OverflowBtnSlot::Hidden)
}

/// Computes the logical width available when tabs truly overflow and `[v]` is reserved.
pub(super) fn tab_rail_budget_overflow_px(context: &RenderContext<'_>) -> f32 {
    tab_rail_budget_for_overflow(context, OverflowBtnSlot::Reserved)
}

fn tab_rail_budget_for_overflow(
    context: &RenderContext<'_>,
    overflow_slot: OverflowBtnSlot,
) -> f32 {
    let editor_w = editor_column_width_px(context);
    if editor_w <= 0.0 {
        return TAB_MIN_WIDTH_PX;
    }
    let sp = tokens::spacing();
    let has_md = context.view.diff.is_none()
        && context
            .view
            .tabs
            .iter()
            .any(|tab| tab.active && tab.markdown);
    let horizontal_padding = 2.0 * sp.s4().0;
    let actions = tab_actions_width_px(has_md, overflow_slot);
    let aux_w = aux_tabs_width_px(context);
    (editor_w - horizontal_padding - actions - aux_w).max(0.0)
}

/// Reserves width for active non-registry Diff or Preview tabs emitted on the same rail.
fn aux_tabs_width_px(context: &RenderContext<'_>) -> f32 {
    let mut reserved = 0.0_f32;
    if super::should_emit_aux_preview_tab(context)
        && let Some(label) = context.view.preview_tab_label.as_deref()
    {
        reserved += estimate_tab_width(&truncate_tab_label(label, 28), false) + TAB_DIVIDER_PX;
    }
    if let Some(diff) = &context.view.diff {
        let file_name = diff.path.rsplit(['/', '\\']).next().unwrap_or(&diff.path);
        let raw = tr_args(
            "editor-diff-tab-label",
            &[("name", kode_core::i18n::ArgValue::Str(file_name))],
        );
        reserved += estimate_tab_width(&truncate_tab_label(&raw, 28), false) + TAB_DIVIDER_PX;
    }
    reserved
}

/// Computes the real editor column width from the responsive side-dock metrics.
fn editor_column_width_px(context: &RenderContext<'_>) -> f32 {
    let viewport = context.viewport.width.0;
    if !viewport.is_finite() || viewport <= 0.0 {
        return 0.0;
    }
    let body = (viewport - 2.0 * STRIPE_W).max(0.0);
    let visibility = effective_side_docks(
        viewport,
        SideDockVisibility {
            left: context.left_visible,
            right: context.right_visible,
        },
    );
    let (left_block, right_block) = match context.w10 {
        Some(w10) => {
            let left = w10.layout_prefs.effective_left_width(viewport, visibility);
            let right = w10.layout_prefs.effective_right_width(viewport, visibility);
            (
                dock_block_px(left, visibility.left),
                dock_block_px(right, visibility.right),
            )
        }
        None => (
            if visibility.left {
                LEFT_DOCK + SPLITTER_HIT_PX
            } else {
                0.0
            },
            if visibility.right {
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

/// Computes the trailing `[split]` (plus `[v]` when overflowing and optional Markdown track).
fn tab_actions_width_px(has_md: bool, overflow_slot: OverflowBtnSlot) -> f32 {
    let sp = tokens::spacing();
    let btn_count = match overflow_slot {
        OverflowBtnSlot::Reserved => 2.0_f32,
        OverflowBtnSlot::Hidden => 1.0_f32,
    };
    let mut width = 24.0 * btn_count;
    let mut count = btn_count;
    if has_md {
        // 3 x 24px segments + 2 x 1px inner gaps + 2 x 2px padding + 2 x 1px borders = 80px.
        width += 3.0 * 24.0 + 2.0 * 1.0 + 2.0 * TIGHT_GAP.0 + 2.0;
        count += 1.0;
    }
    width + TIGHT_GAP.0 * (count - 1.0) + sp.s4().0
}

/// Computes trailing chrome width reserved inside a split-pane tab bar.
///
/// Accounts for `tabbar` padding (`2 * 4px`), optional secondary `tab_actions` left padding
/// (`4px`) plus the `26px` `controls.icon_button` split control, and a rounding cushion.
pub(crate) fn split_tab_actions_width_px(is_secondary: bool) -> f32 {
    let sp = tokens::spacing();
    let tabbar_pad = 2.0 * sp.s4().0;
    let trailing = if is_secondary { sp.s4().0 + 26.0 } else { 0.0 };
    tabbar_pad + trailing + TAB_WIDTH_SAFETY_PX
}

/// Returns the reserved width of the split-pane `+N` overflow badge pill (`controls.button`).
pub(crate) fn split_overflow_badge_width_px(hidden_count: usize) -> f32 {
    let sp = tokens::spacing();
    let label = format!("+{hidden_count}");
    let text_w = measure_tab_text_px(&label, tokens::FONT_TITLE.0).ceil();
    // `controls.button` applies 12px left and 16px right padding plus a 1px border on each side.
    sp.s12().0 + sp.s16().0 + 2.0 + text_w + TAB_WIDTH_SAFETY_PX
}

/// Computes a bounded visible tab range anchored on the active tab.
pub(crate) fn visible_tab_window(
    tabs: &[TabView],
    available_width: f32,
    label_cap: usize,
) -> (Range<usize>, usize) {
    visible_tab_window_with_offset(tabs, available_width, label_cap, None)
}

/// Returns the `1px` divider cost between adjacent tabs (none adjacent to the active tab).
fn divider_cost(prev: &TabView, next: &TabView) -> f32 {
    if prev.active || next.active {
        0.0
    } else {
        TAB_DIVIDER_PX
    }
}

/// Computes a bounded visible tab range honoring an optional manual horizontal scroll offset.
///
/// Tabs fill cleanly to the right edge of `available_width` with no inline `<`/`>` arrow
/// reservation; callers account for the `[v]` button width in `available_width` during Pass 2.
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
        .map(|tab| {
            let localized = display_tab_label(&tab.path, &tab.label);
            estimate_tab_width(&truncate_tab_label(&localized, label_cap), tab.dirty)
        })
        .collect();
    let total_dividers: f32 = (1..tabs.len())
        .map(|idx| divider_cost(&tabs[idx - 1], &tabs[idx]))
        .sum();
    let total = widths.iter().sum::<f32>() + total_dividers;
    if total <= available_width {
        return (0..tabs.len(), 0);
    }
    let budget = available_width.max(TAB_MIN_WIDTH_PX);
    if let Some(offset) = scroll_offset {
        let mut start = offset.min(tabs.len() - 1);
        let mut end = start;
        let mut used = 0.0_f32;
        while end < tabs.len() {
            let div = if end == start {
                0.0
            } else {
                divider_cost(&tabs[end - 1], &tabs[end])
            };
            if end == start || used + div + widths[end] <= budget {
                used += div + widths[end];
                end += 1;
            } else {
                break;
            }
        }
        while start > 0 {
            let div = divider_cost(&tabs[start - 1], &tabs[start]);
            if used + div + widths[start - 1] <= budget {
                start -= 1;
                used += div + widths[start];
            } else {
                break;
            }
        }
        return (start..end, tabs.len().saturating_sub(end - start));
    }
    let active = tabs.iter().position(|tab| tab.active).unwrap_or(0);
    let mut start = active;
    let mut end = active + 1;
    let mut used = widths[active];
    loop {
        let mut expanded = false;
        if end < tabs.len() {
            let div = divider_cost(&tabs[end - 1], &tabs[end]);
            if used + div + widths[end] <= budget {
                used += div + widths[end];
                end += 1;
                expanded = true;
            }
        }
        if start > 0 {
            let div = divider_cost(&tabs[start - 1], &tabs[start]);
            if used + div + widths[start - 1] <= budget {
                start -= 1;
                used += div + widths[start];
                expanded = true;
            }
        }
        if !expanded {
            break;
        }
    }
    (start..end, tabs.len().saturating_sub(end - start))
}

/// Measures one tab's clamped width inside `[TAB_MIN_WIDTH_PX, TAB_MAX_WIDTH_PX]`.
///
/// Uses cached DirectWrite shaping on Windows (calibrated proportional fallback elsewhere) plus
/// a small rounding cushion so tabs spill into `[v]` overflow cleanly before hitting the clip
/// edge. The dirty dot and close `×` share the same `16px` status slot.
pub(super) fn estimate_tab_width(display_label: &str, _dirty: bool) -> f32 {
    let text = measure_tab_text_px(display_label, tokens::FONT_TITLE.0).ceil();
    let raw = TAB_CHROME_PX + text + TAB_WIDTH_SAFETY_PX;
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
    let usable = (capped - TAB_CHROME_PX - TAB_WIDTH_SAFETY_PX - 12.5).max(0.0);
    let mut used = 0.0_f32;
    let mut fit = 0_usize;
    for ch in label.chars().take(max_chars.saturating_sub(1)) {
        let mut buf = [0u8; 4];
        let char_w = measure_tab_text_px(ch.encode_utf8(&mut buf), tokens::FONT_TITLE.0);
        if used + char_w > usable {
            break;
        }
        used += char_w;
        fit += 1;
    }
    fit.saturating_add(1).max(2).min(max_chars)
}

/// Clamps `locked_width_px` so locking close-button width never forces visible tabs past the rail.
pub(super) fn clamped_locked_tab_width(
    locked_width_px: Option<f32>,
    visible_count: usize,
    available_px: f32,
) -> Option<f32> {
    let width = locked_width_px?;
    if !width.is_finite() || visible_count == 0 || !available_px.is_finite() {
        return None;
    }
    let dividers = visible_count.saturating_sub(1) as f32 * TAB_DIVIDER_PX;
    let per_tab_max = ((available_px - dividers) / visible_count as f32).max(0.0);
    if per_tab_max < TAB_MIN_WIDTH_PX {
        return None;
    }
    Some(width.min(per_tab_max).min(TAB_MAX_WIDTH_PX))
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
pub(crate) const TAB_RAIL_TOGGLE_PIN_TAG: u64 = 6;

/// Packs a tab-rail action tag and `view_raw` ID into a single `u64` route payload.
pub(crate) const fn pack_tab_rail_action(tag: u64, view_raw: u64) -> u64 {
    (tag & 0xff) | (view_raw << 8)
}

/// Applies `order` override and stably keeps pinned tabs grouped as a left prefix.
pub(super) fn ordered_tabs_with_pinned(tabs: &[TabView], order: &[u64], pinned: &std::collections::BTreeSet<u64>) -> Vec<TabView> {
    let mut out = ordered_tabs(tabs, order);
    if !pinned.is_empty() { out.sort_by_key(|tab| !pinned.contains(&tab.view_id.raw())); }
    out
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
mod tests;
