// @author kongweiguang
#![deny(unsafe_code)]

//! Pixel-budgeted inline Find bar layout helpers.
//!
//! The inline Find card is a fixed-width anchored row. Mixing an unbounded status
//! message (for example `Replaced 4 occurrences`) with fixed action buttons pushed
//! the trailing `↓`/`×` buttons outside the card and clipped them. These helpers
//! bound each free text run to a measured pixel budget so the action controls can
//! never be displaced off the right edge at narrow or standard editor widths.

use crate::workbench_app::chrome::tokens;
use crate::workbench_app::font_metrics::{text_width_px, truncate_prefix_with_ellipsis};

/// Horizontal padding inside the anchored Find row (`PANEL_INSET` on both sides).
pub(crate) const FIND_ROW_HORIZONTAL_PADDING_PX: f32 = tokens::PANEL_INSET.0 * 2.0;
/// Gap between direct children of the anchored Find row (`sp.s6()`).
pub(crate) const FIND_ROW_GAP_PX: f32 = 6.0;
/// Conservative square side budget for the inline action chips; the 22px
/// `header_icon_button` style plus the wider in-selection label fit inside this.
pub(crate) const FIND_CONTROL_SIDE_PX: f32 = 26.0;
/// Minimum width reserved for the query text before any status is rendered.
pub(crate) const FIND_QUERY_MIN_PX: f32 = 40.0;
/// Below this remaining width the status message is omitted instead of squeezed.
pub(crate) const FIND_STATUS_MIN_PX: f32 = 32.0;
/// Maximum share of the free width allocated to the status message.
pub(crate) const FIND_STATUS_SHARE: f32 = 0.45;
/// Extra width reserved per replace-row button beyond the measured label.
const REPLACE_BUTTON_CHROME_PX: f32 = 10.0;
/// Safety slack so DirectWrite advances never exceed the character-width estimate.
const FIND_ROW_SAFETY_PX: f32 = 8.0;

/// Returns the UI font size used by the inline Find bar rows.
#[inline]
pub(crate) fn find_ui_font_px() -> f32 {
    tokens::font_scale().sm().0
}

/// Returns whether a find status computed for `match_view_raw` still belongs to the
/// active view. After a tab switch the cached status (for example
/// `Replaced 4 occurrences`) refers to the previous document and must be hidden.
#[must_use]
pub(crate) fn status_matches_active_view(
    match_view_raw: Option<u64>,
    active_view_raw: u64,
) -> bool {
    match_view_raw.is_none_or(|view| view == active_view_raw)
}

/// Resolved text and widths for one inline Find row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FindRowBudget {
    /// Query text already truncated to `query_width_px`.
    pub(crate) query: String,
    /// Pixel width available for the query run.
    pub(crate) query_width_px: f32,
    /// Optional status message already truncated to the remaining share.
    pub(crate) status: Option<String>,
}

/// Bounds the query and status text so fixed action controls never overflow `row_width_px`.
///
/// `control_count` must match the number of action/toggle chips emitted after the
/// status node. When the card is too narrow for both, the status is dropped first so
/// `↑`, `↓`, and `×` always remain visible.
#[must_use]
pub(crate) fn budget_find_row(
    row_width_px: f32,
    query: &str,
    status: Option<&str>,
    control_count: usize,
) -> FindRowBudget {
    let font_px = find_ui_font_px();
    let inner = (row_width_px - FIND_ROW_HORIZONTAL_PADDING_PX - FIND_ROW_SAFETY_PX).max(0.0);
    let status = status.filter(|text| !text.is_empty());
    // Children: query + spacer + optional status + controls.
    let child_count = 2 + usize::from(status.is_some()) + control_count;
    let gap_px = child_count.saturating_sub(1) as f32 * FIND_ROW_GAP_PX;
    let controls_px = control_count as f32 * FIND_CONTROL_SIDE_PX;
    let mut free = (inner - controls_px - gap_px).max(0.0);

    let status_budget = status.and_then(|text| {
        let natural = text_width_px(text, font_px);
        // Prefer the full status when it and the minimum query width both fit;
        // otherwise cap it to a share so the query remains usable.
        let share = if free >= natural + FIND_QUERY_MIN_PX {
            natural
        } else {
            (free * FIND_STATUS_SHARE).min(natural)
        };
        if share < FIND_STATUS_MIN_PX || free - share < FIND_QUERY_MIN_PX {
            None
        } else {
            free -= share;
            Some(share)
        }
    });
    let query_width_px = free.max(0.0);
    FindRowBudget {
        query: truncate_prefix_with_ellipsis(query, query_width_px, font_px),
        query_width_px,
        status: status_budget.map(|budget| {
            truncate_prefix_with_ellipsis(status.unwrap_or_default(), budget, font_px)
        }),
    }
}

/// Truncates the replacement text so the trailing replace buttons fit inside `row_width_px`.
#[must_use]
pub(crate) fn budget_replace_row(
    row_width_px: f32,
    replacement: &str,
    button_labels: &[&str],
) -> String {
    let font_px = find_ui_font_px();
    let inner = (row_width_px - FIND_ROW_HORIZONTAL_PADDING_PX - FIND_ROW_SAFETY_PX).max(0.0);
    let buttons_px: f32 = button_labels
        .iter()
        .map(|label| text_width_px(label, font_px) + REPLACE_BUTTON_CHROME_PX)
        .sum();
    // Children: replacement text + spacer + one node per button.
    let gap_px = (button_labels.len() + 1) as f32 * FIND_ROW_GAP_PX;
    let available = (inner - buttons_px - gap_px).max(0.0);
    truncate_prefix_with_ellipsis(replacement, available, font_px)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed_controls_width(control_count: usize) -> f32 {
        control_count as f32 * FIND_CONTROL_SIDE_PX
    }

    #[test]
    fn find_row_budget_keeps_action_controls_inside_card() {
        for row_w in [512.0_f32, 420.0, 320.0, 280.0] {
            let status = "Replaced 4 occurrences";
            let controls = 7;
            let budget = budget_find_row(
                row_w,
                "search_term_with_a_long_name",
                Some(status),
                controls,
            );
            let inner = row_w - FIND_ROW_HORIZONTAL_PADDING_PX;
            let child_count = 2 + usize::from(budget.status.is_some()) + controls;
            let gaps = child_count.saturating_sub(1) as f32 * FIND_ROW_GAP_PX;
            let used = budget.query_width_px
                + budget
                    .status
                    .as_deref()
                    .map_or(0.0, |s| text_width_px(s, find_ui_font_px()))
                + fixed_controls_width(controls)
                + gaps;
            assert!(
                used <= inner + 0.5,
                "row_w={row_w} overflow: used={used} inner={inner} budget={budget:?}"
            );
            assert!(budget.query_width_px >= 0.0);
        }
    }

    #[test]
    fn find_row_budget_drops_status_before_query_at_narrow_width() {
        let budget = budget_find_row(280.0, "abc", Some("Replaced 4 occurrences"), 7);
        assert!(
            budget.status.is_none(),
            "status should be dropped at 280px: {budget:?}"
        );
        assert!(budget.query_width_px > 0.0);
    }

    #[test]
    fn find_row_budget_keeps_status_at_standard_width() {
        let budget = budget_find_row(512.0, "abc", Some("Replaced 4 occurrences"), 7);
        assert_eq!(budget.status.as_deref(), Some("Replaced 4 occurrences"));
        assert_eq!(budget.query, "abc");
    }

    #[test]
    fn stale_status_is_hidden_after_tab_switch() {
        assert!(status_matches_active_view(Some(7), 7));
        assert!(status_matches_active_view(None, 7));
        assert!(!status_matches_active_view(Some(6), 7));
    }

    #[test]
    fn replace_row_budget_truncates_replacement_without_dropping_buttons() {
        let labels = ["Replace", "All"];
        for row_w in [512.0_f32, 320.0, 280.0] {
            let text = "a_very_long_replacement_value_that_would_overflow_the_card";
            let shown = budget_replace_row(row_w, text, &labels);
            let inner = row_w - FIND_ROW_HORIZONTAL_PADDING_PX;
            let buttons: f32 = labels
                .iter()
                .map(|label| text_width_px(label, find_ui_font_px()) + REPLACE_BUTTON_CHROME_PX)
                .sum();
            let gaps = (labels.len() + 1) as f32 * FIND_ROW_GAP_PX;
            let used = text_width_px(&shown, find_ui_font_px()) + buttons + gaps;
            assert!(
                used <= inner + 0.5,
                "row_w={row_w} replacement overflow: used={used} inner={inner}"
            );
        }
    }
}
