// @author kongweiguang
#![deny(unsafe_code)]

//! Unified soft-wrap `VisualLayoutMap`, frozen dynamic gutter order, and `40%` bottom overscroll.

use kpui::types::{NodeKey, Px, Rect};

/// Frozen blueprint bottom overscroll ratio (`40%` of viewport height).
pub const DEFAULT_BOTTOM_OVERSCROLL_FRACTION: f32 = 0.40;
/// Left gutter padding in logical pixels.
pub const GUTTER_PAD_LEFT_PX: f32 = 8.0;
/// Optional inline Git Blame column width in logical pixels.
pub const GUTTER_BLAME_WIDTH_PX: f32 = 176.0;
/// Fixed fold chevron slot width in logical pixels.
pub const GUTTER_FOLD_CHEVRON_PX: f32 = 14.0;
/// Fixed diagnostic indicator dot slot width in logical pixels.
pub const GUTTER_DIAG_DOT_PX: f32 = 8.0;
/// Visual width of the Git gutter change bar in logical pixels.
pub const GUTTER_GIT_BAR_VISUAL_PX: f32 = 3.0;
/// Hit-test width of the Git gutter change bar in logical pixels.
pub const GUTTER_GIT_BAR_HIT_PX: f32 = 7.0;
/// Right gutter padding in logical pixels.
pub const GUTTER_PAD_RIGHT_PX: f32 = 8.0;
/// Default caret width for primary cursor in logical pixels.
pub const PRIMARY_CARET_WIDTH_PX: f32 = 2.0;

/// Configuration toggles controlling optional columns inside the frozen gutter order:
/// `[Blame (0|176) -> Fold Chevron (14) -> Diag Dot (8) -> Line Number (auto) -> Git Bar (3/7)]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GutterLayoutConfig {
    pub show_blame: bool,
    pub show_fold_chevron: bool,
    pub show_diag_dot: bool,
    pub show_line_numbers: bool,
    pub show_git_bar: bool,
}

impl Default for GutterLayoutConfig {
    fn default() -> Self {
        Self {
            show_blame: false,
            show_fold_chevron: true,
            show_diag_dot: true,
            show_line_numbers: true,
            show_git_bar: true,
        }
    }
}

/// Computed horizontal ranges (from gutter left edge `0.0`) for each frozen gutter column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GutterColumns {
    pub blame_x: f32,
    pub blame_w: f32,
    pub fold_x: f32,
    pub fold_w: f32,
    pub diag_x: f32,
    pub diag_w: f32,
    pub line_num_x: f32,
    pub line_num_w: f32,
    pub git_bar_x: f32,
    pub git_bar_w: f32,
    pub total_width_px: f32,
}

impl GutterColumns {
    /// Computes compact column offsets from left to right matching the frozen blueprint order.
    #[must_use]
    pub fn compute(config: GutterLayoutConfig, total_lines: u64, digit_advance_px: f32) -> Self {
        let mut cursor = GUTTER_PAD_LEFT_PX;
        let blame_x = cursor;
        let blame_w = if config.show_blame {
            GUTTER_BLAME_WIDTH_PX
        } else {
            0.0
        };
        cursor += blame_w;

        let fold_x = cursor;
        let fold_w = if config.show_fold_chevron {
            GUTTER_FOLD_CHEVRON_PX
        } else {
            0.0
        };
        cursor += fold_w;

        let diag_x = cursor;
        let diag_w = if config.show_diag_dot {
            GUTTER_DIAG_DOT_PX
        } else {
            0.0
        };
        cursor += diag_w;

        let digits = decimal_digits(total_lines.max(1)).max(2);
        let line_num_x = cursor;
        let line_num_w = if config.show_line_numbers {
            digits as f32 * digit_advance_px.max(6.0)
        } else {
            0.0
        };
        cursor += line_num_w;

        let git_bar_x = cursor;
        let git_bar_w = if config.show_git_bar {
            GUTTER_GIT_BAR_VISUAL_PX
        } else {
            0.0
        };
        cursor += git_bar_w + GUTTER_PAD_RIGHT_PX;

        Self {
            blame_x,
            blame_w,
            fold_x,
            fold_w,
            diag_x,
            diag_w,
            line_num_x,
            line_num_w,
            git_bar_x,
            git_bar_w,
            total_width_px: cursor,
        }
    }
}

/// Shared stable node key for one visual row (`logical_line`, `wrap_seg_idx`).
///
/// Both `emit/editor.rs` and `input/editor/pointer.rs` MUST use this single helper so
/// soft-wrap pointer hit-testing never diverges from rendered node keys.
#[must_use]
pub const fn visual_row_node_key(lines_root: NodeKey, logical_line: u64, wrap_seg_idx: u16) -> NodeKey {
    lines_root
        .child(100_u64.saturating_add(logical_line))
        .child(wrap_seg_idx as u64)
}

/// One rendered or hit-testable visual row segment inside `VisualLayoutMap`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualRowEntry {
    pub logical_line: u64,
    pub wrap_seg_idx: u16,
    pub byte_start: usize,
    pub byte_end: usize,
    pub y_px: f32,
    pub text_origin_x_px: f32,
}

/// Resolved pointer hit against a `VisualLayoutMap`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisualHit {
    pub logical_line: u64,
    pub wrap_seg_idx: u16,
    pub byte_offset: usize,
    pub in_gutter: bool,
}

/// Single source of truth connecting soft-wrap emission, pointer hit-testing, and caret rects.
#[derive(Clone, Debug, PartialEq)]
pub struct VisualLayoutMap {
    pub doc_rev: u64,
    pub layout_prefs_rev: u64,
    pub viewport_width_px: f32,
    pub gutter_width_px: f32,
    pub line_height_px: f32,
    pub char_advance_px: f32,
    pub visual_rows: Vec<VisualRowEntry>,
}

/// Input metrics controlling one `VisualLayoutMap` rebuild.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualLayoutParams {
    pub doc_rev: u64,
    pub layout_prefs_rev: u64,
    pub viewport_width_px: f32,
    pub gutter_width_px: f32,
    pub line_height_px: f32,
    pub char_advance_px: f32,
    pub word_wrap: bool,
}

impl VisualLayoutMap {
    /// Builds a `VisualLayoutMap` for visible logical lines under optional soft-wrapping.
    #[must_use]
    pub fn build<'a, I>(params: VisualLayoutParams, lines: I) -> Self
    where
        I: IntoIterator<Item = (u64, &'a str)>,
    {
        let VisualLayoutParams {
            doc_rev,
            layout_prefs_rev,
            viewport_width_px,
            gutter_width_px,
            line_height_px,
            char_advance_px,
            word_wrap,
        } = params;
        let content_pad = 8.0_f32;
        let text_origin_x_px = gutter_width_px + content_pad;
        let usable_w = (viewport_width_px - text_origin_x_px).max(char_advance_px.max(4.0));
        let max_cols = if word_wrap {
            ((usable_w / char_advance_px.max(1.0)).floor() as usize).max(1)
        } else {
            usize::MAX
        };
        let mut visual_rows = Vec::new();
        let mut y_px = 0.0_f32;
        for (logical_line, text) in lines {
            if !word_wrap || text.is_empty() {
                visual_rows.push(VisualRowEntry {
                    logical_line,
                    wrap_seg_idx: 0,
                    byte_start: 0,
                    byte_end: text.len(),
                    y_px,
                    text_origin_x_px,
                });
                y_px += line_height_px;
                continue;
            }
            for (seg_idx, (bs, be)) in wrap_byte_segments(text, max_cols).into_iter().enumerate() {
                visual_rows.push(VisualRowEntry {
                    logical_line,
                    wrap_seg_idx: seg_idx.min(u16::MAX as usize) as u16,
                    byte_start: bs,
                    byte_end: be,
                    y_px,
                    text_origin_x_px,
                });
                y_px += line_height_px;
            }
        }
        Self {
            doc_rev,
            layout_prefs_rev,
            viewport_width_px,
            gutter_width_px,
            line_height_px,
            char_advance_px,
            visual_rows,
        }
    }

    /// Maps a local editor point `(x_px, y_px)` into `(logical_line, wrap_seg_idx, byte_offset)`.
    ///
    /// Clicking past the right edge of a wrapped segment snaps to that segment's `byte_end`
    /// rather than jumping back to the logical line start.
    #[must_use]
    pub fn hit_test<'a, F>(&self, x_px: f32, y_px: f32, scroll_top_px: f32, line_text: F) -> Option<VisualHit>
    where
        F: Fn(u64) -> Option<&'a str>,
    {
        if self.visual_rows.is_empty() || !x_px.is_finite() || !y_px.is_finite() {
            return None;
        }
        let doc_y = (y_px + scroll_top_px).max(0.0);
        let row = self
            .visual_rows
            .iter()
            .find(|r| doc_y >= r.y_px && doc_y < r.y_px + self.line_height_px)
            .or_else(|| self.visual_rows.last())?;
        if x_px < self.gutter_width_px {
            return Some(VisualHit {
                logical_line: row.logical_line,
                wrap_seg_idx: row.wrap_seg_idx,
                byte_offset: row.byte_start,
                in_gutter: true,
            });
        }
        let full = line_text(row.logical_line)?;
        let seg_slice = full.get(row.byte_start..row.byte_end).unwrap_or("");
        let rel_x = (x_px - row.text_origin_x_px).max(0.0);
        let rel_byte = hit_segment_x(seg_slice, rel_x, self.char_advance_px.max(1.0));
        Some(VisualHit {
            logical_line: row.logical_line,
            wrap_seg_idx: row.wrap_seg_idx,
            byte_offset: row.byte_start.saturating_add(rel_byte).min(row.byte_end),
            in_gutter: false,
        })
    }

    /// Computes the exact pixel caret rectangle for `(logical_line, byte_offset)`.
    ///
    /// Non-final wrapped segments use half-open `[byte_start, byte_end)` matching so a boundary
    /// offset (e.g., `20` between `0..20` and `20..40`) lands at the start of segment `n + 1`
    /// rather than jumping back to the right edge of segment `n`.
    #[must_use]
    pub fn caret_rect(
        &self,
        logical_line: u64,
        byte_offset: usize,
        scroll_top_px: f32,
        line_text: &str,
    ) -> Option<Rect<Px>> {
        let matching: Vec<&VisualRowEntry> = self
            .visual_rows
            .iter()
            .filter(|r| r.logical_line == logical_line)
            .collect();
        let last_idx = matching.len().checked_sub(1)?;
        let mut chosen = matching[last_idx];
        for (idx, &row) in matching.iter().enumerate() {
            let in_row = if idx < last_idx {
                byte_offset >= row.byte_start && byte_offset < row.byte_end
            } else {
                byte_offset >= row.byte_start && byte_offset <= row.byte_end
            };
            if in_row {
                chosen = row;
                break;
            }
        }
        let prefix = line_text.get(chosen.byte_start..byte_offset).unwrap_or("");
        let x = chosen.text_origin_x_px + display_width_px(prefix, self.char_advance_px);
        Some(Rect::from_xywh(
            x,
            chosen.y_px - scroll_top_px,
            PRIMARY_CARET_WIDTH_PX,
            self.line_height_px,
        ))
    }

    /// Computes the caret rectangle anchored inside a specific wrapped segment (`wrap_seg_idx`).
    #[must_use]
    pub fn caret_rect_in_segment(
        &self,
        logical_line: u64,
        wrap_seg_idx: u16,
        byte_offset: usize,
        scroll_top_px: f32,
        line_text: &str,
    ) -> Option<Rect<Px>> {
        let row = self
            .visual_rows
            .iter()
            .find(|r| r.logical_line == logical_line && r.wrap_seg_idx == wrap_seg_idx)?;
        let clamped = byte_offset.clamp(row.byte_start, row.byte_end);
        let prefix = line_text.get(row.byte_start..clamped).unwrap_or("");
        let x = row.text_origin_x_px + display_width_px(prefix, self.char_advance_px);
        Some(Rect::from_xywh(
            x,
            row.y_px - scroll_top_px,
            PRIMARY_CARET_WIDTH_PX,
            self.line_height_px,
        ))
    }
}

/// Computes maximum vertical scroll offset honoring `overscroll_fraction` (default `40%`).
#[must_use]
pub fn compute_max_scroll_top(
    total_visual_rows: u64,
    line_height_px: f32,
    viewport_height_px: f32,
    overscroll_fraction: f32,
) -> f32 {
    if total_visual_rows <= 1 || !line_height_px.is_finite() || line_height_px <= 0.0 {
        return 0.0;
    }
    let content_h = total_visual_rows as f32 * line_height_px;
    let overscroll = (viewport_height_px.max(0.0) * overscroll_fraction.clamp(0.0, 0.9)).max(0.0);
    (content_h - viewport_height_px.max(0.0) + overscroll)
        .min((total_visual_rows - 1) as f32 * line_height_px)
        .max(0.0)
}

/// Computes extra scrollable lines allowed below EOF under `40%` bottom overscroll.
#[must_use]
pub fn bottom_overscroll_lines(visible_lines: u64) -> u64 {
    ((visible_lines as f32) * DEFAULT_BOTTOM_OVERSCROLL_FRACTION).floor() as u64
}

fn wrap_byte_segments(text: &str, max_cols: usize) -> Vec<(usize, usize)> {
    let mut segments = Vec::new();
    let mut seg_start = 0usize;
    let mut cols = 0usize;
    for (idx, ch) in text.char_indices() {
        let w = if ch.is_ascii() { 1 } else { 2 };
        if cols > 0 && cols + w > max_cols {
            segments.push((seg_start, idx));
            seg_start = idx;
            cols = 0;
        }
        cols += w;
    }
    segments.push((seg_start, text.len()));
    segments
}

fn hit_segment_x(seg: &str, rel_x: f32, char_advance_px: f32) -> usize {
    let mut pen = 0.0_f32;
    for (idx, ch) in seg.char_indices() {
        let adv = if ch.is_ascii() {
            char_advance_px
        } else {
            char_advance_px * 2.0
        };
        if rel_x < pen + adv * 0.5 {
            return idx;
        }
        pen += adv;
    }
    seg.len()
}

fn display_width_px(slice: &str, char_advance_px: f32) -> f32 {
    slice
        .chars()
        .map(|ch| {
            if ch.is_ascii() {
                char_advance_px
            } else {
                char_advance_px * 2.0
            }
        })
        .sum()
}

const fn decimal_digits(mut value: u64) -> u32 {
    let mut count = 1u32;
    while value >= 10 {
        value /= 10;
        count += 1;
    }
    count
}
