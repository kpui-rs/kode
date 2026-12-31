// @author kongweiguang
#![deny(unsafe_code)]

//! Pure ANSI style-run, selection, find-match, link-underline, and cursor projection.

use std::ops::Range;

use kpui::prelude::{
    StyleId, TextHighlight, TextHighlightKind, TextPaintSpan, validate_text_paint_spans,
};
use kpui::types::text_highlight::validate_text_highlights;
use kpui::types::text_span::compute_grapheme_boundaries;

use crate::workbench_app::terminal::find::TerminalFindMatch;
use crate::workbench_app::terminal::{
    AnsiPalette, AnsiStyleRun, BG_DEFAULT, TerminalSelection, cluster_cell_width,
};

/// Full-block glyph rendered when the active cursor sits at or beyond the end of a trimmed row.
const BLOCK_CURSOR_GLYPH: char = '\u{2588}';

/// Optional per-row search match bands and clickable link underline ranges.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RowOverlays<'a> {
    pub(crate) find_matches: &'a [(TerminalFindMatch, bool)],
    pub(crate) link_ranges: &'a [Range<usize>],
    pub(crate) find_active_bg: Option<StyleId>,
    pub(crate) find_active_fg: Option<StyleId>,
    pub(crate) find_match_bg: Option<StyleId>,
}

/// Projects ANSI style runs, optional cursor highlight, and mouse drag selection into validated
/// `TextPaintSpan` (foreground) and `TextHighlight` (background) slices.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "kept as concise wrapper for projection tests")
)]
pub(crate) fn project_row_decorations(
    rendered: &str,
    runs: &[AnsiStyleRun],
    abs_row: usize,
    cursor: Option<((usize, usize), StyleId)>,
    palette: Option<&AnsiPalette>,
    selection: Option<&TerminalSelection>,
) -> (Vec<TextPaintSpan>, Vec<TextHighlight>) {
    project_row_decorations_with_overlays(
        rendered,
        runs,
        abs_row,
        cursor,
        palette,
        selection,
        RowOverlays::default(),
    )
}

/// Projects ANSI runs, selection, search-match highlights, link underlines, and cursor span.
pub(crate) fn project_row_decorations_with_overlays(
    rendered: &str,
    runs: &[AnsiStyleRun],
    abs_row: usize,
    cursor: Option<((usize, usize), StyleId)>,
    palette: Option<&AnsiPalette>,
    selection: Option<&TerminalSelection>,
    overlays: RowOverlays<'_>,
) -> (Vec<TextPaintSpan>, Vec<TextHighlight>) {
    let boundaries = compute_grapheme_boundaries(rendered);
    let mut fg_spans = Vec::new();
    let mut bg_highlights = Vec::new();

    if let Some(ansi) = palette {
        for run in runs {
            let Some((s, e)) = clamp_to_grapheme_bounds(run.start_byte, run.end_byte, &boundaries)
            else {
                continue;
            };
            if run.fg_idx > 0 {
                fg_spans.push((s, e, ansi.style_for_fg(run.fg_idx)));
            }
            if run.bg_idx != BG_DEFAULT
                && let Some(bg_style) = ansi.style_for_bg(run.bg_idx)
                && let Ok(hl) =
                    TextHighlight::new_checked(s, e, bg_style, TextHighlightKind::Background)
            {
                bg_highlights.push(hl);
            }
        }
        if let Some(sel) = selection
            && let Some((sel_s, sel_e)) = sel.row_byte_range(abs_row, rendered)
            && let (Ok(s32), Ok(e32)) = (u32::try_from(sel_s), u32::try_from(sel_e))
            && let Some((s, e)) = clamp_to_grapheme_bounds(s32, e32, &boundaries)
            && let Ok(hl) = TextHighlight::new_checked(
                s,
                e,
                ansi.selection_bg_style(),
                TextHighlightKind::Background,
            )
        {
            bg_highlights.push(hl);
        }
        push_link_underlines(&mut bg_highlights, overlays.link_ranges, ansi, &boundaries);
    }
    push_find_match_highlights(
        &mut bg_highlights,
        overlays,
        abs_row,
        palette,
        &boundaries,
    );

    let active_fg_span = active_find_fg_override(overlays, abs_row, &boundaries);
    let spans = apply_fg_override(
        apply_fg_override(fg_spans, active_fg_span),
        cursor.map(|((s, e), style)| (s, e, style)),
    );
    let spans = finalize_paint_spans(spans, &boundaries, rendered);
    let highlights_ok = validate_text_highlights(rendered.len(), &bg_highlights).is_ok()
        && bg_highlights.iter().all(|hl| {
            rendered.is_char_boundary(hl.start_byte() as usize)
                && rendered.is_char_boundary(hl.end_byte() as usize)
        });
    if !highlights_ok {
        bg_highlights.clear();
    }
    (spans, bg_highlights)
}

/// Appends background highlight bands for visible terminal search matches on `abs_row`.
///
/// Emits passive amber tints before the active match fill so the active match always layers
/// cleanly on top of selection and adjacent passive matches on both Dark and Light themes.
fn push_find_match_highlights(
    out: &mut Vec<TextHighlight>,
    overlays: RowOverlays<'_>,
    abs_row: usize,
    palette: Option<&AnsiPalette>,
    boundaries: &[usize],
) {
    if overlays.find_matches.is_empty() {
        return;
    }
    let mut active_hl = None;
    for &(m, is_active) in overlays.find_matches {
        if m.abs_row != abs_row as u64 {
            continue;
        }
        let (Ok(s32), Ok(e32)) = (u32::try_from(m.start_byte), u32::try_from(m.end_byte)) else {
            continue;
        };
        let Some((s, e)) = clamp_to_grapheme_bounds(s32, e32, boundaries) else {
            continue;
        };
        let bg_style = if is_active {
            overlays.find_active_bg.or_else(|| {
                palette.map(|ansi| ansi.style_for_bg(3).unwrap_or_else(|| ansi.selection_bg_style()))
            })
        } else {
            overlays.find_match_bg.or_else(|| {
                palette.map(|ansi| ansi.style_for_bg(6).unwrap_or_else(|| ansi.selection_bg_style()))
            })
        };
        let Some(bg_style) = bg_style else {
            continue;
        };
        if let Ok(hl) = TextHighlight::new_checked(s, e, bg_style, TextHighlightKind::Background) {
            if is_active {
                active_hl = Some(hl);
            } else {
                out.push(hl);
            }
        }
    }
    if let Some(hl) = active_hl {
        out.push(hl);
    }
}

/// Resolves the high-contrast foreground override span for an active find match on `abs_row`.
fn active_find_fg_override(
    overlays: RowOverlays<'_>,
    abs_row: usize,
    boundaries: &[usize],
) -> Option<(usize, usize, StyleId)> {
    let fg_style = overlays.find_active_fg?;
    let (m, _) = overlays
        .find_matches
        .iter()
        .find(|&&(m, is_active)| is_active && m.abs_row == abs_row as u64)?;
    let (Ok(s32), Ok(e32)) = (u32::try_from(m.start_byte), u32::try_from(m.end_byte)) else {
        return None;
    };
    let (s, e) = clamp_to_grapheme_bounds(s32, e32, boundaries)?;
    Some((s as usize, e as usize, fg_style))
}

/// Appends underline highlights for detected safe URL and `file:line[:col]` link ranges.
fn push_link_underlines(
    out: &mut Vec<TextHighlight>,
    link_ranges: &[Range<usize>],
    ansi: &AnsiPalette,
    boundaries: &[usize],
) {
    let link_style = ansi.style_for_fg(6);
    for range in link_ranges {
        let (Ok(s32), Ok(e32)) = (u32::try_from(range.start), u32::try_from(range.end)) else {
            continue;
        };
        let Some((s, e)) = clamp_to_grapheme_bounds(s32, e32, boundaries) else {
            continue;
        };
        if let Ok(hl) = TextHighlight::new_checked(s, e, link_style, TextHighlightKind::Underline) {
            out.push(hl);
        }
    }
}

/// Formats one row with a visible cursor span at terminal cell column `cursor_col`.
pub(crate) fn format_line_with_cursor(line: &str, cursor_col: usize) -> (String, (usize, usize)) {
    let boundaries = compute_grapheme_boundaries(line);
    let mut out = String::with_capacity(line.len().saturating_add(4));
    let mut col = 0_usize;
    let mut cursor_range = None;

    for pair in boundaries.windows(2) {
        let cluster = &line[pair[0]..pair[1]];
        let width = cluster_cell_width(cluster);
        let start = out.len();
        out.push_str(cluster);
        let end = out.len();
        if cursor_range.is_none() && col <= cursor_col && cursor_col < col.saturating_add(width) {
            cursor_range = Some((start, end));
        }
        col = col.saturating_add(width);
    }

    if cursor_range.is_none() {
        while col < cursor_col {
            out.push(' ');
            col = col.saturating_add(1);
        }
        let start = out.len();
        out.push(BLOCK_CURSOR_GLYPH);
        let end = out.len();
        cursor_range = Some((start, end));
    }

    (out, cursor_range.unwrap_or((0, 0)))
}

/// Splices one higher-priority foreground override span without overlapping existing spans.
fn apply_fg_override(
    fg_spans: Vec<(u32, u32, StyleId)>,
    override_span: Option<(usize, usize, StyleId)>,
) -> Vec<(u32, u32, StyleId)> {
    let Some(((o_start, o_end), style)) =
        override_span.map(|(s, e, st)| ((s, e), st))
    else {
        return fg_spans;
    };
    let (Ok(os), Ok(oe)) = (u32::try_from(o_start), u32::try_from(o_end)) else {
        return fg_spans;
    };
    if os >= oe {
        return fg_spans;
    }
    let mut out = Vec::with_capacity(fg_spans.len().saturating_add(2));
    let mut inserted = false;
    for (s, e, existing) in fg_spans {
        if e <= os {
            out.push((s, e, existing));
            continue;
        }
        if !inserted {
            if s < os {
                out.push((s, os, existing));
            }
            out.push((os, oe, style));
            inserted = true;
            if e > oe {
                out.push((oe, e, existing));
            }
            continue;
        }
        if s < oe && e > oe {
            out.push((oe, e, existing));
        } else if s >= oe {
            out.push((s, e, existing));
        }
    }
    if !inserted {
        out.push((os, oe, style));
    }
    out
}

/// Converts raw span tuples into validated `TextPaintSpan` entries.
fn finalize_paint_spans(
    fg_spans: Vec<(u32, u32, StyleId)>,
    boundaries: &[usize],
    rendered: &str,
) -> Vec<TextPaintSpan> {
    let out: Vec<TextPaintSpan> = fg_spans
        .into_iter()
        .map(|(s, e, style)| TextPaintSpan::new(s, e, style))
        .collect();
    if validate_text_paint_spans(rendered, &out, boundaries).is_ok() {
        out
    } else {
        Vec::new()
    }
}

/// Clamps raw byte offsets inward to valid UAX #29 grapheme boundaries inside `boundaries`.
fn clamp_to_grapheme_bounds(start: u32, end: u32, boundaries: &[usize]) -> Option<(u32, u32)> {
    let s = boundaries.iter().copied().find(|&b| b >= start as usize).unwrap_or(0);
    let e = boundaries.iter().copied().rev().find(|&b| b <= end as usize).unwrap_or(0);
    (s < e).then_some((u32::try_from(s).ok()?, u32::try_from(e).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::terminal::TermPos;

    #[test]
    fn cursor_formats_eol_midline_and_cjk_wide_columns() {
        let (eol, range) = format_line_with_cursor("pwsh>", 5);
        assert_eq!(&eol[range.0..range.1], "\u{2588}");
        assert_eq!(eol, "pwsh>\u{2588}");

        let (mid, mid_range) = format_line_with_cursor("echo hi", 5);
        assert_eq!(mid, "echo hi");
        assert_eq!(&mid[mid_range.0..mid_range.1], "h");

        let (cjk, cjk_range) = format_line_with_cursor("\u{4F60}\u{597D}a", 2);
        assert_eq!(cjk, "\u{4F60}\u{597D}a");
        assert_eq!(&cjk[cjk_range.0..cjk_range.1], "\u{597D}");

        let (padded, pad_range) = format_line_with_cursor("hi", 5);
        assert_eq!(padded, "hi   \u{2588}");
        assert_eq!(&padded[pad_range.0..pad_range.1], "\u{2588}");

        let (combining, comb_range) = format_line_with_cursor("e\u{0301}x", 0);
        assert_eq!(combining, "e\u{0301}x");
        assert_eq!(&combining[comb_range.0..comb_range.1], "e\u{0301}");
    }

    #[test]
    fn project_row_decorations_maps_ansi_fg_bg_cursor_and_selection() {
        let mut fg = [StyleId(0); 33];
        for (i, slot) in fg.iter_mut().enumerate() {
            *slot = StyleId(100 + i as u32);
        }
        let mut bg = [StyleId(0); 16];
        for (i, slot) in bg.iter_mut().enumerate() {
            *slot = StyleId(200 + i as u32);
        }
        let palette = AnsiPalette {
            fg,
            bg,
            find_styles: None,
        };
        let runs = [AnsiStyleRun {
            start_byte: 0,
            end_byte: 5,
            fg_idx: 2,
            bg_idx: 1,
            fg_rgba: 0x0DBC_79FF,
            bg_rgba: 0x1C4A_32FF,
            hyperlink_tag: 0,
            flags: 0,
        }];
        let mut sel = TerminalSelection::new();
        let _ = sel.begin_drag(TermPos::new(3, 1));
        let _ = sel.end_drag(TermPos::new(3, 4));
        let (spans, highlights) = project_row_decorations(
            "hello world",
            &runs,
            3,
            Some(((2, 3), StyleId(999))),
            Some(&palette),
            Some(&sel),
        );
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[0].start_byte(), 0);
        assert_eq!(spans[0].end_byte(), 2);
        assert_eq!(spans[0].style(), StyleId(102));
        assert_eq!(spans[1].start_byte(), 2);
        assert_eq!(spans[1].end_byte(), 3);
        assert_eq!(spans[1].style(), StyleId(999));
        assert_eq!(spans[2].start_byte(), 3);
        assert_eq!(spans[2].end_byte(), 5);
        assert_eq!(spans[2].style(), StyleId(102));
        assert_eq!(highlights.len(), 2);
        assert_eq!(highlights[0].style(), StyleId(201));
        assert_eq!(highlights[1].style(), StyleId(204));
        assert_eq!(highlights[1].start_byte(), 1);
        assert_eq!(highlights[1].end_byte(), 4);
    }

    #[test]
    fn project_row_decorations_falls_back_safely_without_palette() {
        let runs = [AnsiStyleRun {
            start_byte: 0,
            end_byte: 4,
            fg_idx: 3,
            bg_idx: 2,
            fg_rgba: 0xE5E5_10FF,
            bg_rgba: 0x554A_1AFF,
            hyperlink_tag: 0,
            flags: 0,
        }];
        let (spans, highlights) =
            project_row_decorations("test", &runs, 0, Some(((1, 2), StyleId(77))), None, None);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].style(), StyleId(77));
        assert!(highlights.is_empty());
    }

    #[test]
    fn project_row_decorations_emits_find_matches_and_link_underlines() {
        let mut fg = [StyleId(0); 33];
        for (i, slot) in fg.iter_mut().enumerate() {
            *slot = StyleId(100 + i as u32);
        }
        let mut bg = [StyleId(0); 16];
        for (i, slot) in bg.iter_mut().enumerate() {
            *slot = StyleId(200 + i as u32);
        }
        let palette = AnsiPalette {
            fg,
            bg,
            find_styles: None,
        };
        let matches = [
            (
                TerminalFindMatch {
                    abs_row: 5,
                    start_byte: 0,
                    end_byte: 3,
                },
                true,
            ),
            (
                TerminalFindMatch {
                    abs_row: 5,
                    start_byte: 4,
                    end_byte: 7,
                },
                false,
            ),
        ];
        let link = 8..27;
        let (spans, highlights) = project_row_decorations_with_overlays(
            "foo foo https://example.com",
            &[],
            5,
            None,
            Some(&palette),
            None,
            RowOverlays {
                find_matches: &matches,
                link_ranges: std::slice::from_ref(&link),
                find_active_bg: Some(StyleId(777)),
                find_active_fg: Some(StyleId(888)),
                find_match_bg: Some(StyleId(776)),
            },
        );
        assert_eq!(spans.len(), 1);
        assert_eq!((spans[0].start_byte(), spans[0].end_byte(), spans[0].style()), (0, 3, StyleId(888)));
        assert_eq!(highlights.len(), 3);
        assert_eq!((highlights[0].style(), highlights[0].kind()), (StyleId(106), TextHighlightKind::Underline));
        assert_eq!((highlights[1].style(), highlights[1].kind()), (StyleId(776), TextHighlightKind::Background));
        assert_eq!((highlights[2].style(), highlights[2].kind()), (StyleId(777), TextHighlightKind::Background));

        // Fallback to ANSI background slots when explicit theme find styles are omitted.
        let (_, fallback_hl) = project_row_decorations_with_overlays(
            "foo foo",
            &[],
            5,
            None,
            Some(&palette),
            None,
            RowOverlays { find_matches: &matches, ..RowOverlays::default() },
        );
        assert_eq!((fallback_hl.len(), fallback_hl[0].style(), fallback_hl[1].style()), (2, StyleId(206), StyleId(203)));
    }
}
