// @author kongweiguang
#![deny(unsafe_code)]

//! Responsive snippet char-budgeting and grapheme-safe windowing for grouped search hit rows.

use kpui::types::text_span::compute_grapheme_boundaries;

const MIN_SNIPPET_MAX_CHARS: usize = 12;
const MAX_SNIPPET_MAX_CHARS: usize = 120;

/// Row chrome flags affecting how much horizontal width remains for a search hit snippet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SnippetBudgetLayout {
    pub(crate) flat: bool,
    pub(crate) has_replace: bool,
    pub(crate) has_dismiss: bool,
}

/// Computes responsive snippet char budget from the actual Search dock width and UI font size.
#[must_use]
pub(crate) fn compute_snippet_max_chars(
    dock_width_px: f32,
    ui_font_size: u8,
    layout: SnippetBudgetLayout,
) -> usize {
    let width = if dock_width_px.is_finite() {
        dock_width_px.max(0.0)
    } else {
        0.0
    };
    let font_px = f32::from(
        crate::workbench_app::chrome::tokens::ui_scale_metrics(ui_font_size).ui_font_px,
    );
    // Match average advance width of proportional sans-serif UI text (~0.48 em) so short lines
    // are not truncated prematurely inside the default 268 px left dock.
    let char_w = (font_px * 0.48).max(5.5);
    let prefix_px = if layout.flat { 124.0 } else { 40.0 };
    let buttons_px = (if layout.has_replace { 24.0 } else { 0.0 })
        + (if layout.has_dismiss { 24.0 } else { 0.0 });
    let available = (width - prefix_px - buttons_px - 16.0).max(0.0);
    let chars = (available / char_w).floor() as usize;
    chars.clamp(MIN_SNIPPET_MAX_CHARS, MAX_SNIPPET_MAX_CHARS)
}

/// Formats a single-line hit snippet and computes grapheme-safe highlight byte bounds.
///
/// Leading whitespace is trimmed and long lines are windowed around the matched token so the
/// highlighted match stays visible even on multibyte CJK lines.
#[must_use]
pub(crate) fn format_hit_snippet(
    raw_line: &str,
    match_start_byte: usize,
    match_end_byte: usize,
    max_chars: usize,
) -> (String, Option<(u32, u32)>) {
    let single_line = raw_line
        .trim_end_matches(['\r', '\n'])
        .lines()
        .next()
        .unwrap_or("");
    let lead_trimmed = single_line.len() - single_line.trim_start().len();
    let content = single_line[lead_trimmed..].trim_end();
    if content.is_empty() {
        return (String::new(), None);
    }

    let max_len = max_chars.max(8);
    let raw_start = match_start_byte
        .saturating_sub(lead_trimmed)
        .min(content.len());
    let raw_end = match_end_byte
        .saturating_sub(lead_trimmed)
        .min(content.len());
    let has_match = raw_start < raw_end;
    let (rendered, text_offset, win_byte_start, window_len) =
        window_snippet_around_match(content, raw_start, raw_end, max_len);
    if !has_match {
        return (rendered, None);
    }
    let range = snap_highlight_range(
        &rendered,
        text_offset,
        raw_start.saturating_sub(win_byte_start).min(window_len),
        raw_end.saturating_sub(win_byte_start).min(window_len),
    );
    (rendered, range)
}

/// Windows `content` around `[raw_start, raw_end)` on grapheme boundaries with optional ellipses.
fn window_snippet_around_match(
    content: &str,
    raw_start: usize,
    raw_end: usize,
    max_len: usize,
) -> (String, usize, usize, usize) {
    let bounds = compute_grapheme_boundaries(content);
    let total_clusters = bounds.len().saturating_sub(1);
    let has_match = raw_start < raw_end;
    let (window_text, prefix_ellipsis, suffix_ellipsis, win_byte_start) =
        if total_clusters <= max_len {
            (content, false, false, 0_usize)
        } else if has_match {
            let match_start_c = bounds
                .partition_point(|&b| b <= raw_start)
                .saturating_sub(1);
            let match_end_c = bounds.partition_point(|&b| b < raw_end).min(total_clusters);
            let match_len_c = match_end_c.saturating_sub(match_start_c);
            let min_suffix = 4_usize.min(total_clusters.saturating_sub(match_end_c));
            let max_start = total_clusters.saturating_sub(max_len);
            let tentative_start = if match_end_c.saturating_add(min_suffix) <= max_len {
                // Anchor at column 0 whenever the match fits with trailing context so short
                // prefixes like `pub fn ` are never cut off behind a spurious leading ellipsis.
                0
            } else {
                let context_before = max_len.saturating_sub(match_len_c) / 3;
                match_start_c
                    .saturating_sub(context_before)
                    .min(max_start)
            };
            // Account for leading/trailing ellipses inside `max_len` so truncated lines
            // never overflow past the row's right-edge action buttons on narrow docks.
            let prefix_ell = tentative_start > 0;
            let tentative_end = tentative_start.saturating_add(max_len).min(total_clusters);
            let suffix_ell = tentative_end < total_clusters;
            let ellipsis_cost = usize::from(prefix_ell) + usize::from(suffix_ell);
            let inner_budget = max_len.saturating_sub(ellipsis_cost).max(1);
            let inner_max_start = total_clusters.saturating_sub(inner_budget);
            let start_c = if tentative_start == 0 {
                0
            } else {
                let context_before = inner_budget.saturating_sub(match_len_c) / 3;
                match_start_c
                    .saturating_sub(context_before)
                    .min(inner_max_start)
            };
            let end_c = start_c.saturating_add(inner_budget).min(total_clusters);
            let bs = bounds[start_c];
            let be = bounds[end_c];
            (&content[bs..be], start_c > 0, end_c < total_clusters, bs)
        } else {
            let inner_budget = max_len.saturating_sub(1).max(1);
            let be = bounds[inner_budget.min(total_clusters)];
            (&content[..be], false, true, 0_usize)
        };
    let mut rendered = String::with_capacity(window_text.len() + 6);
    if prefix_ellipsis {
        rendered.push('…');
    }
    let text_offset = rendered.len();
    rendered.push_str(window_text);
    if suffix_ellipsis {
        rendered.push('…');
    }
    (rendered, text_offset, win_byte_start, window_text.len())
}

/// Snaps one slice-local byte range onto grapheme cluster boundaries inside `rendered`.
fn snap_highlight_range(
    rendered: &str,
    text_offset: usize,
    local_s: usize,
    local_e: usize,
) -> Option<(u32, u32)> {
    if local_s >= local_e {
        return None;
    }
    let bounds = compute_grapheme_boundaries(rendered);
    let target_s = text_offset.saturating_add(local_s);
    let target_e = text_offset.saturating_add(local_e);
    let s_idx = bounds.partition_point(|&b| b <= target_s).saturating_sub(1);
    let e_idx = bounds.partition_point(|&b| b < target_e);
    let snapped_s = bounds[s_idx];
    let snapped_e = bounds.get(e_idx).copied().unwrap_or(rendered.len());
    let (Ok(start), Ok(end)) = (u32::try_from(snapped_s), u32::try_from(snapped_e)) else {
        return None;
    };
    (start < end).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncated_snippet_never_exceeds_char_budget_on_default_dock() {
        let layout = SnippetBudgetLayout {
            flat: false,
            has_replace: true,
            has_dismiss: true,
        };
        let budget = compute_snippet_max_chars(268.0, 13, layout);
        assert_eq!(budget, 26);

        let raw = "let total = shared_token + shared_token_other;";
        let first = raw.find("shared_token").unwrap_or(0);
        let (s1, r1) = format_hit_snippet(raw, first, first + 12, budget);
        assert!(
            s1.chars().count() <= budget,
            "two-sided truncated snippet exceeded budget ({budget}): {s1:?} ({} chars)",
            s1.chars().count()
        );
        let (a, b) = r1.unwrap_or_else(|| panic!("missing highlight"));
        assert_eq!(&s1[a as usize..b as usize], "shared_token");

        let second = raw.rfind("shared_token").unwrap_or(0);
        let (s2, r2) = format_hit_snippet(raw, second, second + 12, budget);
        assert!(
            s2.chars().count() <= budget,
            "one-sided truncated snippet exceeded budget ({budget}): {s2:?} ({} chars)",
            s2.chars().count()
        );
        let (c, d) = r2.unwrap_or_else(|| panic!("missing highlight"));
        assert_eq!(&s2[c as usize..d as usize], "shared_token");
    }
}
