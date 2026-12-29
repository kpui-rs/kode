// @author kongweiguang
#![deny(unsafe_code)]

//! Pure Diff viewport helpers: toolbar truncation, intraline highlights, slicing, and wrapping.

use kode_git::{MAX_INTRALINE_BYTES, compute_intraline_diff};
use kpui::prelude::{StyleId, TextHighlight, TextHighlightKind};
use kpui::types::text_highlight::validate_text_highlights;
use kpui::types::text_span::compute_grapheme_boundaries;

/// Minimum path character budget kept visible even inside narrow split layouts.
const MIN_TOOLBAR_PATH_CHARS: usize = 8;
/// Maximum path character budget kept compact inside the single-row 34px toolbar.
const MAX_TOOLBAR_PATH_CHARS: usize = 26;

/// Grapheme-aligned subslice of a single diff line with its original UTF-8 byte bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineSlice<'a> {
    pub(crate) text: &'a str,
    pub(crate) byte_start: usize,
    pub(crate) byte_end: usize,
}

/// Live layout flags describing how much space the Diff toolbar can allocate to its path label.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ToolbarBudgetInput {
    pub(crate) viewport_width: f32,
    pub(crate) left_visible: bool,
    pub(crate) right_visible: bool,
    pub(crate) is_commit_diff: bool,
    pub(crate) allows_stage: bool,
    pub(crate) allows_revert: bool,
}

/// Computes the available filename character budget for the single-row Diff toolbar.
///
/// Subtracts live dock chrome, navigation buttons, revision badges, stats, action chips, and
/// trailing icon controls so long paths truncate cleanly instead of overlapping revision badges.
pub(crate) fn toolbar_path_max_chars(input: ToolbarBudgetInput) -> usize {
    if !input.viewport_width.is_finite() {
        return MIN_TOOLBAR_PATH_CHARS;
    }
    let left_dock = if input.left_visible { 270.0 } else { 0.0 };
    let right_dock = if input.right_visible { 286.0 } else { 0.0 };
    let stripes = 76.0;
    let center_width = (input.viewport_width - left_dock - right_dock - stripes).max(260.0);

    let nav_group_px = 136.0;
    let badges_and_stats_px = 204.0;
    let action_chips_px = if input.is_commit_diff { 40.0 } else { 126.0 }
        + if input.allows_stage { 74.0 } else { 0.0 }
        + if input.allows_revert { 78.0 } else { 0.0 };
    let right_icons_px = 176.0;
    let chrome_padding_px = 50.0;

    let remaining = center_width
        - nav_group_px
        - badges_and_stats_px
        - action_chips_px
        - right_icons_px
        - chrome_padding_px;
    if remaining <= 0.0 {
        return MIN_TOOLBAR_PATH_CHARS;
    }
    let char_w = crate::workbench_app::font_metrics::ui_char_width_px(
        crate::workbench_app::chrome::tokens::font_scale().base().0,
        true,
    );
    let chars = (remaining / char_w).floor() as usize;
    chars.clamp(MIN_TOOLBAR_PATH_CHARS, MAX_TOOLBAR_PATH_CHARS)
}

/// Truncates long paths from the left while preserving the filename tail and directory boundary.
pub(crate) fn truncate_path_tail(path: &str, max_chars: usize) -> String {
    if path.is_empty() {
        return String::new();
    }
    if max_chars <= 1 {
        return if path.chars().count() <= max_chars {
            path.to_owned()
        } else {
            "…".to_owned()
        };
    }
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= max_chars {
        return path.to_owned();
    }
    let keep = max_chars - 1;
    let tail_start = chars.len() - keep;
    let aligned_start = chars[tail_start..]
        .iter()
        .position(|ch| *ch == '/' || *ch == '\\')
        .map_or(tail_start, |offset| tail_start + offset);
    // Avoid discarding the entire filename when a slash sits at the very end.
    let start = if aligned_start + 1 >= chars.len() {
        tail_start
    } else {
        aligned_start
    };
    let tail: String = chars[start..].iter().collect();
    format!("…{tail}")
}

/// Slices `[scroll_col, scroll_col + max_cols)` strictly along UTF-8 grapheme cluster boundaries.
pub(crate) fn slice_line_horizontal(
    text: &str,
    scroll_col: usize,
    max_cols: usize,
) -> LineSlice<'_> {
    if text.is_empty() || max_cols == 0 {
        return LineSlice {
            text: "",
            byte_start: 0,
            byte_end: 0,
        };
    }
    let bounds = compute_grapheme_boundaries(text);
    let cluster_count = bounds.len().saturating_sub(1);
    if cluster_count == 0 {
        return LineSlice {
            text: "",
            byte_start: 0,
            byte_end: 0,
        };
    }
    if scroll_col == 0 && cluster_count <= max_cols {
        return LineSlice {
            text,
            byte_start: 0,
            byte_end: text.len(),
        };
    }
    let first = scroll_col.min(cluster_count);
    let last = first.saturating_add(max_cols).min(cluster_count);
    let byte_start = bounds[first];
    let byte_end = bounds[last];
    LineSlice {
        text: &text[byte_start..byte_end],
        byte_start,
        byte_end,
    }
}

/// Formats a non-wrapped horizontal slice with a trailing `…` when more text lies off-screen right.
///
/// When `full_text` overflows past `slice.byte_end`, reserves one grapheme column for `…` so
/// total rendered width never exceeds `max_cols` while preserving exact `byte_start..byte_end`
/// highlight bounds for the un-ellipsized prefix.
pub(crate) fn format_clipped_display<'a>(
    full_text: &'a str,
    scroll_col: usize,
    max_cols: usize,
) -> (std::borrow::Cow<'a, str>, LineSlice<'a>) {
    let raw = slice_line_horizontal(full_text, scroll_col, max_cols);
    if max_cols == 0 || raw.byte_end >= full_text.len() {
        return (std::borrow::Cow::Borrowed(raw.text), raw);
    }
    let shortened = slice_line_horizontal(full_text, scroll_col, max_cols.saturating_sub(1));
    let mut display = String::with_capacity(shortened.text.len() + '…'.len_utf8());
    display.push_str(shortened.text);
    display.push('…');
    (std::borrow::Cow::Owned(display), shortened)
}

/// Wraps one diff line into grapheme-safe visual segments of at most `max_cols` clusters each.
pub(crate) fn wrap_line_segments(text: &str, max_cols: usize) -> Vec<LineSlice<'_>> {
    if text.is_empty() {
        return vec![LineSlice {
            text: "",
            byte_start: 0,
            byte_end: 0,
        }];
    }
    let cols = max_cols.max(1);
    let bounds = compute_grapheme_boundaries(text);
    let cluster_count = bounds.len().saturating_sub(1);
    if cluster_count <= cols {
        return vec![LineSlice {
            text,
            byte_start: 0,
            byte_end: text.len(),
        }];
    }
    let mut segments = Vec::with_capacity(cluster_count.div_ceil(cols));
    let mut start = 0_usize;
    while start < cluster_count {
        let end = start.saturating_add(cols).min(cluster_count);
        let byte_start = bounds[start];
        let byte_end = bounds[end];
        segments.push(LineSlice {
            text: &text[byte_start..byte_end],
            byte_start,
            byte_end,
        });
        start = end;
    }
    segments
}

/// Computes grapheme-aligned background `TextHighlight` spans for a modified old/new line pair.
///
/// Lines exceeding `kode_git::MAX_INTRALINE_BYTES` (2048 B) return empty highlight vectors so the
/// caller falls back cleanly to the full-line tint without allocating oversized LCS tables.
pub(crate) fn compute_line_intraline_highlights(
    old_text: &str,
    new_text: &str,
    del_style: StyleId,
    add_style: StyleId,
) -> (Vec<TextHighlight>, Vec<TextHighlight>) {
    if old_text.is_empty() && new_text.is_empty() {
        return (Vec::new(), Vec::new());
    }
    if old_text.len() > MAX_INTRALINE_BYTES || new_text.len() > MAX_INTRALINE_BYTES {
        return (Vec::new(), Vec::new());
    }
    let (old_spans, new_spans) = compute_intraline_diff(old_text, new_text);
    (
        spans_to_highlights(old_text, &old_spans, del_style),
        spans_to_highlights(new_text, &new_spans, add_style),
    )
}

/// Clips full-line highlights into `slice`'s local UTF-8 coordinates and validates every entry.
pub(crate) fn clip_highlights_to_slice(
    slice: &LineSlice<'_>,
    highlights: &[TextHighlight],
) -> Vec<TextHighlight> {
    if slice.text.is_empty() || highlights.is_empty() {
        return Vec::new();
    }
    let bounds = compute_grapheme_boundaries(slice.text);
    let mut clipped: Vec<(usize, usize, StyleId)> = Vec::new();
    for hl in highlights {
        let s = hl.start_byte() as usize;
        let e = hl.end_byte() as usize;
        if e <= slice.byte_start || s >= slice.byte_end || s >= e {
            continue;
        }
        let local_start = s.max(slice.byte_start).saturating_sub(slice.byte_start);
        let local_end = e.min(slice.byte_end).saturating_sub(slice.byte_start);
        let Some((gs, ge)) = snap_range_to_graphemes(local_start, local_end, &bounds) else {
            continue;
        };
        if let Some(last) = clipped.last_mut()
            && last.2 == hl.style()
            && last.1 >= gs
        {
            last.1 = last.1.max(ge);
        } else {
            clipped.push((gs, ge, hl.style()));
        }
    }
    let mut out = Vec::with_capacity(clipped.len());
    for (gs, ge, style) in clipped {
        let (Ok(start), Ok(end)) = (u32::try_from(gs), u32::try_from(ge)) else {
            continue;
        };
        if let Ok(hl) = TextHighlight::new_checked(start, end, style, TextHighlightKind::Background)
        {
            out.push(hl);
        }
    }
    if validate_text_highlights(slice.text.len(), &out).is_ok() {
        out
    } else {
        Vec::new()
    }
}

/// Converts `kode_git::IntralineSpan` byte offsets into merged, grapheme-safe highlights.
fn spans_to_highlights(
    text: &str,
    spans: &[kode_git::IntralineSpan],
    style: StyleId,
) -> Vec<TextHighlight> {
    if text.is_empty() || spans.is_empty() {
        return Vec::new();
    }
    let bounds = compute_grapheme_boundaries(text);
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for span in spans {
        let Some((gs, ge)) = snap_range_to_graphemes(span.start_byte, span.end_byte, &bounds)
        else {
            continue;
        };
        if let Some(last) = merged.last_mut()
            && last.1 >= gs
        {
            last.1 = last.1.max(ge);
        } else {
            merged.push((gs, ge));
        }
    }
    let mut out = Vec::with_capacity(merged.len());
    for (gs, ge) in merged {
        let (Ok(start), Ok(end)) = (u32::try_from(gs), u32::try_from(ge)) else {
            continue;
        };
        if let Ok(hl) = TextHighlight::new_checked(start, end, style, TextHighlightKind::Background)
        {
            out.push(hl);
        }
    }
    if validate_text_highlights(text.len(), &out).is_ok() {
        out
    } else {
        Vec::new()
    }
}

/// Snaps `(start, end)` outward to whole grapheme cluster boundaries so glyphs are never split.
fn snap_range_to_graphemes(start: usize, end: usize, bounds: &[usize]) -> Option<(usize, usize)> {
    if start >= end || bounds.len() < 2 {
        return None;
    }
    let max_byte = *bounds.last()?;
    let cs = start.min(max_byte);
    let ce = end.min(max_byte);
    if cs >= ce {
        return None;
    }
    let s_idx = bounds.partition_point(|&b| b <= cs).saturating_sub(1);
    let e_idx = bounds.partition_point(|&b| b < ce);
    let gs = bounds[s_idx];
    let ge = bounds.get(e_idx).copied().unwrap_or(max_byte);
    (gs < ge).then_some((gs, ge))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_all_grapheme_aligned(text: &str, highlights: &[TextHighlight]) {
        assert_eq!(validate_text_highlights(text.len(), highlights), Ok(()));
        let bounds = compute_grapheme_boundaries(text);
        for hl in highlights {
            assert_eq!(hl.kind(), TextHighlightKind::Background);
            assert!(
                bounds.contains(&(hl.start_byte() as usize)),
                "start byte {} not grapheme-aligned in {bounds:?}",
                hl.start_byte()
            );
            assert!(
                bounds.contains(&(hl.end_byte() as usize)),
                "end byte {} not grapheme-aligned in {bounds:?}",
                hl.end_byte()
            );
        }
    }

    #[test]
    fn toolbar_path_budget_and_unicode_left_truncation() {
        let mk = |w: f32, side: bool, commit: bool, mut_ops: bool| ToolbarBudgetInput {
            viewport_width: w,
            left_visible: side,
            right_visible: side,
            is_commit_diff: commit,
            allows_stage: mut_ops,
            allows_revert: mut_ops,
        };
        let wide = toolbar_path_max_chars(mk(1920.0, true, true, false));
        let narrow = toolbar_path_max_chars(mk(900.0, true, false, true));
        let tiny = toolbar_path_max_chars(mk(480.0, true, false, true));
        assert!(wide >= narrow);
        assert_eq!(wide, MAX_TOOLBAR_PATH_CHARS);
        assert_eq!(tiny, MIN_TOOLBAR_PATH_CHARS);
        assert_eq!(
            toolbar_path_max_chars(mk(f32::NAN, false, false, false)),
            MIN_TOOLBAR_PATH_CHARS
        );

        let path = "apps/kode/src/workbench_app/emit/diff/viewport.rs";
        assert_eq!(truncate_path_tail(path, 80), path);
        let short = truncate_path_tail(path, 22);
        assert!(short.starts_with('…'));
        assert!(short.ends_with("viewport.rs"));
        assert!(short.chars().count() <= 22);

        let cjk = "目录/子目录/测试文件名称非常长.rs";
        let cjk_short = truncate_path_tail(cjk, 10);
        assert!(cjk_short.starts_with('…'));
        assert!(cjk_short.chars().count() <= 10);
        assert_eq!(truncate_path_tail("", 10), "");
        assert_eq!(truncate_path_tail("abc", 1), "…");
        assert_eq!(truncate_path_tail("a", 1), "a");
    }

    #[test]
    fn intraline_highlights_handle_ascii_cjk_emoji_and_2048b_fallback() {
        let del = StyleId(10);
        let add = StyleId(11);

        let old = "let count = compute_alpha(item);";
        let new = "let total = compute_beta(item);";
        let (old_hl, new_hl) = compute_line_intraline_highlights(old, new, del, add);
        assert_all_grapheme_aligned(old, &old_hl);
        assert_all_grapheme_aligned(new, &new_hl);
        let old_words: Vec<&str> = old_hl
            .iter()
            .map(|h| &old[h.start_byte() as usize..h.end_byte() as usize])
            .collect();
        let new_words: Vec<&str> = new_hl
            .iter()
            .map(|h| &new[h.start_byte() as usize..h.end_byte() as usize])
            .collect();
        assert_eq!(old_words, vec!["count", "compute_alpha"]);
        assert_eq!(new_words, vec!["total", "compute_beta"]);

        // CJK + ZWJ emoji sequence must never split grapheme clusters.
        let old_u = "你好👨‍👩‍👧‍👦旧值完成";
        let new_u = "你好👨‍👩‍👧‍👦新值完成";
        let (ou, nu) = compute_line_intraline_highlights(old_u, new_u, del, add);
        assert_all_grapheme_aligned(old_u, &ou);
        assert_all_grapheme_aligned(new_u, &nu);
        assert_eq!(
            &old_u[ou[0].start_byte() as usize..ou[0].end_byte() as usize],
            "旧"
        );
        assert_eq!(
            &new_u[nu[0].start_byte() as usize..nu[0].end_byte() as usize],
            "新"
        );

        // Exactly at MAX_INTRALINE_BYTES still runs intraline diff.
        let exact_prefix = "x".repeat(MAX_INTRALINE_BYTES - 3);
        let exact_old = format!("{exact_prefix}foo");
        let exact_new = format!("{exact_prefix}bar");
        assert_eq!(exact_old.len(), MAX_INTRALINE_BYTES);
        let (eo, en) = compute_line_intraline_highlights(&exact_old, &exact_new, del, add);
        assert!(!eo.is_empty() && !en.is_empty());
        assert_all_grapheme_aligned(&exact_old, &eo);
        assert_all_grapheme_aligned(&exact_new, &en);

        // Above MAX_INTRALINE_BYTES falls back to full-line tint (empty intraline list).
        let huge_prefix = "x".repeat(MAX_INTRALINE_BYTES);
        let huge_old = format!("{huge_prefix}foo");
        let huge_new = format!("{huge_prefix}bar");
        let (ho, hn) = compute_line_intraline_highlights(&huge_old, &huge_new, del, add);
        assert!(ho.is_empty());
        assert!(hn.is_empty());
    }

    #[test]
    fn horizontal_slicing_and_wrapping_stay_grapheme_safe_and_clip_highlights() {
        let line = "ab你好👨‍👩‍👧‍👦cd";
        let slice = slice_line_horizontal(line, 2, 3);
        assert_eq!(slice.text, "你好👨‍👩‍👧‍👦");
        assert_eq!(&line[slice.byte_start..slice.byte_end], slice.text);

        let past_end = slice_line_horizontal(line, 99, 10);
        assert_eq!(past_end.text, "");

        let wrapped = wrap_line_segments(line, 3);
        let joined: String = wrapped.iter().map(|seg| seg.text).collect();
        assert_eq!(joined, line);
        assert_eq!(wrapped[0].text, "ab你");
        assert_eq!(wrapped[1].text, "好👨‍👩‍👧‍👦c");
        assert_eq!(wrapped[2].text, "d");

        let hl = vec![
            TextHighlight::new_checked(
                "ab".len() as u32,
                ("ab你好".len()) as u32,
                StyleId(7),
                TextHighlightKind::Background,
            )
            .unwrap_or_else(|e| panic!("highlight build failed: {e}")),
        ];
        let clipped = clip_highlights_to_slice(&slice, &hl);
        assert_all_grapheme_aligned(slice.text, &clipped);
        assert_eq!(
            &slice.text[clipped[0].start_byte() as usize..clipped[0].end_byte() as usize],
            "你好"
        );

        let long_ascii = format!("const A: &str = \"{}\";", "x".repeat(130));
        let (disp, shortened) = format_clipped_display(&long_ascii, 0, 54);
        assert!(disp.starts_with("const A:") && disp.ends_with('…'));
        assert_eq!(disp.chars().count(), 54);
        assert_eq!(shortened.text.len() + '…'.len_utf8(), disp.len());

        let narrow = toolbar_path_max_chars(ToolbarBudgetInput {
            viewport_width: 1280.0,
            left_visible: true,
            right_visible: true,
            is_commit_diff: false,
            allows_stage: true,
            allows_revert: true,
        });
        assert!((MIN_TOOLBAR_PATH_CHARS..=MAX_TOOLBAR_PATH_CHARS).contains(&narrow));
        assert!(truncate_path_tail("crates/kode_git/src/commit_ops.rs", narrow).chars().count() <= narrow);
    }
}
