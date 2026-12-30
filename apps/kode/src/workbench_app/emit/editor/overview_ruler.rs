// @author kongweiguang
#![deny(unsafe_code)]

//! Unified `14px` right-edge editor overview ruler and scrollbar track powered by `kpui::kit::OverviewRuler`.
//!
//! Displays diagnostics (error/warning), active Find-in-file matches, and live Git gutter diff
//! hunks (added/modified/deleted) as crisp `4px` right-aligned accent stripes inside the same
//! `14px` track as `emit_scrollbar`. Passes `viewport: None` so only ONE draggable scrollbar
//! thumb exists. A fixed 64-bucket stack array caps emitted vector marks and hit targets at
//! `<= 64` even on 20,000+ line files in `O(N)` time and `O(1)` extra memory, merging nearby
//! lines by highest severity so clicking always jumps to the most important line in that band.

#[cfg(test)]
mod tests;

use kpui::kit::{LocalOffset, OverviewMark, OverviewRuler, OverviewRulerStyles};
use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, Route, SlotWriter, StyleId};
use kpui::types::Color;

use super::find_bar_layout;
use super::gutter_bars::{GitGutterSnapshot, GitLineStatus};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::lsp::ProblemItemView;
use crate::workbench_app::theme::ThemeColors;

/// Fixed width of the unified right-edge scrollbar and overview mark track (`14.0 px`).
pub(crate) const OVERVIEW_SCROLLBAR_WIDTH_PX: f32 = 14.0;
/// Crisp width of each overview accent stripe inset inside the unified `14px` track.
pub(crate) const OVERVIEW_MARK_WIDTH_PX: f32 = 4.0;
/// Right-aligned X offset leaving a `1px` right margin and clearing the track's `1px` left divider.
pub(crate) const OVERVIEW_MARK_OFFSET_X_PX: f32 =
    OVERVIEW_SCROLLBAR_WIDTH_PX - OVERVIEW_MARK_WIDTH_PX - 1.0;
/// Maximum bucketed marks emitted per frame so massive files stay bounded (`<= 64`).
pub(crate) const MAX_EDITOR_OVERVIEW_MARKS: usize = 64;
/// Minimum rendered height of one overview mark band in logical pixels.
pub(crate) const MIN_EDITOR_OVERVIEW_MARK_H_PX: f32 = 3.0;
/// Maximum rendered height per modified line on short files that fit inside the viewport.
pub(crate) const MAX_OVERVIEW_LINE_SLOT_H_PX: f32 = 14.0;
/// Hard ceiling for any single short-file hunk stripe so few-line files never paint tall slabs.
pub(crate) const MAX_SHORT_FILE_MARK_H_PX: f32 = 48.0;
/// Warm gold marker tint for active Find-in-file hits on dark surfaces.
const SEARCH_MATCH_GOLD_DARK: Color = Color::from_rgba8_unpremultiplied(0xE8, 0xB8, 0x4B, 0xFF);
/// Warm amber-gold marker tint for active Find-in-file hits on light surfaces.
const SEARCH_MATCH_GOLD_LIGHT: Color = Color::from_rgba8_unpremultiplied(0xC4, 0x8A, 0x18, 0xFF);

/// Priority-ordered mark categories (later variants win when multiple marks share one bucket).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum EditorOverviewMarkKind {
    GitAdded,
    GitModified,
    GitDeleted,
    SearchMatch,
    DiagnosticWarning,
    DiagnosticError,
}

impl EditorOverviewMarkKind {
    /// Returns whether this category renders as a crisp point tick rather than a line-range band.
    #[inline]
    pub(crate) const fn is_point(self) -> bool {
        matches!(
            self,
            Self::SearchMatch | Self::DiagnosticWarning | Self::DiagnosticError
        )
    }
}

/// Merged mark bucket spanning one or more 1-based document lines within a pixel band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditorOverviewBucket {
    pub(crate) start_line: u64,
    pub(crate) end_line: u64,
    pub(crate) kind: EditorOverviewMarkKind,
    pub(crate) count: usize,
}

/// Pure inputs used to construct the live editor `OverviewRuler` without touching frame state.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EditorOverviewInput<'a> {
    pub(crate) total_lines: usize,
    pub(crate) visible_rows: usize,
    pub(crate) total_display_rows: usize,
    pub(crate) track_height_px: f32,
    pub(crate) diagnostics: &'a [ProblemItemView],
    pub(crate) find_active: bool,
    pub(crate) find_match_lines: &'a [u64],
    pub(crate) git_gutter: Option<&'a GitGutterSnapshot>,
}

/// Computes clamped `[start_frac, end_frac]` for a 0-based `[start_index, end_index]` range.
///
/// Short files (`total_units <= visible_units`) align 1:1 to visible rows with a per-line height
/// cap so a single modified line in a 2-line file never paints a half-viewport slab. Overflowing
/// files remain proportional to scrollbar travel. Point markers collapse to `start_frac == end_frac`
/// so they always render at `MIN_EDITOR_OVERVIEW_MARK_H_PX`.
#[must_use]
pub(crate) fn compute_mark_fractions(
    start_index: u64,
    end_index: u64,
    total_units: usize,
    visible_units: usize,
    track_height_px: f32,
    is_point: bool,
) -> (f32, f32) {
    if total_units == 0 || !track_height_px.is_finite() || track_height_px <= 0.0 {
        return (0.0, 0.0);
    }
    let denom = total_units.max(visible_units).max(1) as f32;
    let start_frac = (start_index as f32 / denom).clamp(0.0, 1.0);
    if is_point {
        return (start_frac, start_frac);
    }
    let span_units = end_index.saturating_sub(start_index).saturating_add(1).max(1) as f32;
    let raw_end_frac = ((start_index as f32 + span_units) / denom).clamp(start_frac, 1.0);
    let raw_h_px = (raw_end_frac - start_frac) * track_height_px;
    let capped_h_px = if total_units <= visible_units {
        raw_h_px
            .min(span_units * MAX_OVERVIEW_LINE_SLOT_H_PX)
            .min(MAX_SHORT_FILE_MARK_H_PX)
    } else {
        raw_h_px
    };
    let end_frac = (start_frac + capped_h_px / track_height_px).clamp(start_frac, 1.0);
    (start_frac, end_frac)
}

/// Maps a 1-based document line to a quantized pixel Y offset along `track_height_px`.
#[cfg(test)]
#[must_use]
pub(crate) fn marker_top_px(line: u64, total_lines: usize, track_height_px: f32) -> f32 {
    if line == 0 || total_lines == 0 || !track_height_px.is_finite() || track_height_px <= 0.0 {
        return 0.0;
    }
    let ratio = ((line.saturating_sub(1) as f32) / total_lines.max(1) as f32).clamp(0.0, 1.0);
    (ratio * (track_height_px - 2.0).max(0.0)).round()
}

/// Maps a 1-based document line into a bucket index in `0..bucket_count`.
#[inline]
fn line_to_bucket(line: u64, total_lines: usize, bucket_count: usize) -> usize {
    let denom = total_lines.max(1) as f32;
    let frac = ((line.saturating_sub(1) as f32) / denom).clamp(0.0, 1.0);
    let idx = (frac * bucket_count as f32).floor() as usize;
    idx.min(bucket_count.saturating_sub(1))
}

/// Computes the 1-based inclusive line range belonging to `bucket` within `total_lines`.
#[inline]
fn bucket_line_bounds(bucket: usize, total_lines: usize, bucket_count: usize) -> (u64, u64) {
    let total = total_lines.max(1) as u64;
    let start = ((bucket as u64 * total) / bucket_count as u64)
        .saturating_add(1)
        .min(total);
    let end = (((bucket as u64 + 1) * total) / bucket_count as u64)
        .max(start)
        .min(total);
    (start, end)
}

/// Inserts a 1-based line range into the fixed 64-bucket array, upgrading by priority.
fn insert_range(
    buckets: &mut [Option<EditorOverviewBucket>; MAX_EDITOR_OVERVIEW_MARKS],
    start_line: u64,
    end_line: u64,
    kind: EditorOverviewMarkKind,
    total_lines: usize,
) {
    if total_lines == 0 || start_line == 0 {
        return;
    }
    let max_line = total_lines as u64;
    let s = start_line.clamp(1, max_line);
    let e = end_line.max(s).clamp(s, max_line);
    let b0 = line_to_bucket(s, total_lines, MAX_EDITOR_OVERVIEW_MARKS);
    let b1 = line_to_bucket(e, total_lines, MAX_EDITOR_OVERVIEW_MARKS);
    for (bucket_idx, slot) in buckets.iter_mut().enumerate().take(b1 + 1).skip(b0) {
        let (bs, be) = bucket_line_bounds(bucket_idx, total_lines, MAX_EDITOR_OVERVIEW_MARKS);
        let seg_s = if bucket_idx == b0 { s } else { bs };
        let seg_e = if bucket_idx == b1 { e } else { be };
        match slot {
            None => {
                *slot = Some(EditorOverviewBucket {
                    start_line: seg_s,
                    end_line: seg_e,
                    kind,
                    count: 1,
                });
            }
            Some(existing) => {
                existing.count = existing.count.saturating_add(1);
                if kind > existing.kind {
                    existing.kind = kind;
                    existing.start_line = seg_s;
                    existing.end_line = seg_e;
                } else if kind == existing.kind {
                    existing.start_line = existing.start_line.min(seg_s);
                    existing.end_line = existing.end_line.max(seg_e);
                }
            }
        }
    }
}

/// Buckets diagnostics, active Find matches, and Git gutter hunks into `<= 64` merged marks.
#[must_use]
pub(crate) fn bucket_overview_marks(input: &EditorOverviewInput<'_>) -> Vec<EditorOverviewBucket> {
    if input.total_lines == 0 || !input.track_height_px.is_finite() || input.track_height_px <= 0.0
    {
        return Vec::new();
    }
    let mut buckets: [Option<EditorOverviewBucket>; MAX_EDITOR_OVERVIEW_MARKS] =
        [None; MAX_EDITOR_OVERVIEW_MARKS];

    if let Some(snapshot) = input.git_gutter {
        let hunks = snapshot.hunks();
        if !hunks.is_empty() {
            for hunk in hunks {
                insert_range(
                    &mut buckets,
                    hunk.start_line,
                    hunk.end_line,
                    git_status_mark_kind(hunk.status),
                    input.total_lines,
                );
            }
        } else {
            for (line, status) in snapshot.lines_with_status() {
                insert_range(
                    &mut buckets,
                    line,
                    line,
                    git_status_mark_kind(status),
                    input.total_lines,
                );
            }
        }
    }
    if input.find_active {
        for &line in input.find_match_lines {
            insert_range(
                &mut buckets,
                line,
                line,
                EditorOverviewMarkKind::SearchMatch,
                input.total_lines,
            );
        }
    }
    for diagnostic in input.diagnostics {
        let kind = if diagnostic.is_error {
            EditorOverviewMarkKind::DiagnosticError
        } else {
            EditorOverviewMarkKind::DiagnosticWarning
        };
        insert_range(&mut buckets, diagnostic.line, diagnostic.line, kind, input.total_lines);
    }

    buckets.into_iter().flatten().collect()
}

/// Resolves a Git gutter status to its overview ruler mark priority category.
#[inline]
const fn git_status_mark_kind(status: GitLineStatus) -> EditorOverviewMarkKind {
    match status {
        GitLineStatus::Added => EditorOverviewMarkKind::GitAdded,
        GitLineStatus::Modified => EditorOverviewMarkKind::GitModified,
        GitLineStatus::Deleted => EditorOverviewMarkKind::GitDeleted,
    }
}

/// Returns whether the active theme palette represents a dark appearance.
#[inline]
fn is_dark_theme(colors: ThemeColors) -> bool {
    let [r, g, b, _] = colors.card.to_rgba8_premul();
    let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
    luma < 128.0
}

/// Maps an editor overview mark kind onto its theme-aware indicator color.
#[must_use]
pub(crate) fn overview_mark_color(kind: EditorOverviewMarkKind, colors: ThemeColors) -> Color {
    match kind {
        EditorOverviewMarkKind::DiagnosticError => colors.err,
        EditorOverviewMarkKind::DiagnosticWarning => colors.warn,
        EditorOverviewMarkKind::SearchMatch => {
            if is_dark_theme(colors) {
                SEARCH_MATCH_GOLD_DARK
            } else {
                SEARCH_MATCH_GOLD_LIGHT
            }
        }
        EditorOverviewMarkKind::GitAdded => colors.git_a,
        EditorOverviewMarkKind::GitModified => colors.git_m,
        EditorOverviewMarkKind::GitDeleted => colors.git_d,
    }
}

/// Formats a concise screen-reader label describing one clickable overview mark.
fn format_mark_a11y(bucket: EditorOverviewBucket) -> String {
    let noun = match bucket.kind {
        EditorOverviewMarkKind::DiagnosticError => "Error",
        EditorOverviewMarkKind::DiagnosticWarning => "Warning",
        EditorOverviewMarkKind::SearchMatch => "Match",
        EditorOverviewMarkKind::GitAdded => "Added",
        EditorOverviewMarkKind::GitModified => "Modified",
        EditorOverviewMarkKind::GitDeleted => "Deleted",
    };
    if bucket.count > 1 {
        format!("{noun} line {} ({} marks)", bucket.start_line, bucket.count)
    } else {
        format!("{noun} line {}", bucket.start_line)
    }
}

/// Builds the live editor `OverviewRuler` model, returning `None` when a calm file has no marks
/// and fits entirely inside the viewport.
#[must_use]
pub(crate) fn build_editor_overview_ruler(
    input: &EditorOverviewInput<'_>,
    colors: ThemeColors,
    jump_route: Route<u64>,
) -> Option<OverviewRuler> {
    let buckets = bucket_overview_marks(input);
    if buckets.is_empty() && input.total_display_rows <= input.visible_rows {
        return None;
    }
    if input.total_lines == 0 || !input.track_height_px.is_finite() || input.track_height_px <= 0.0
    {
        return None;
    }
    let marks = buckets
        .into_iter()
        .map(|bucket| {
            let (start_frac, end_frac) = compute_mark_fractions(
                bucket.start_line.saturating_sub(1),
                bucket.end_line.saturating_sub(1),
                input.total_lines,
                input.visible_rows,
                input.track_height_px,
                bucket.kind.is_point(),
            );
            OverviewMark::new(
                start_frac,
                end_frac,
                overview_mark_color(bucket.kind, colors),
            )
            .with_a11y_label(format_mark_a11y(bucket))
            .with_action(jump_route.bind(bucket.start_line))
        })
        .collect();

    // Omit `OverviewViewport` so `emit_scrollbar` owns the single draggable thumb in this track.
    Some(
        OverviewRuler::new(marks)
            .with_a11y_label("Editor overview ruler")
            .with_width_px(OVERVIEW_MARK_WIDTH_PX)
            .with_min_mark_height_px(MIN_EDITOR_OVERVIEW_MARK_H_PX),
    )
}

/// Emits the unified `14px` track background, `1px` left divider hairline, and right-aligned `4px` marks.
pub(super) fn emit_editor_overview_ruler(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    visible_lines: usize,
    total_rows: usize,
) {
    let total_lines = context.view.editor_total_lines as usize;
    let track_h =
        (visible_lines.max(1) as f32 * context.editor_font_tier.row_height_px.max(12.0)).max(24.0);
    let active_view_raw = context
        .view
        .tabs
        .iter()
        .find(|tab| tab.active)
        .map_or(u64::MAX, |tab| tab.view_id.raw());
    let find_active = (context.shell.w6.find_replace.open || context.shell.w6.find_open)
        && find_bar_layout::status_matches_active_view(
            context.shell.w6.find_replace.match_view_raw,
            active_view_raw,
        );
    let input = EditorOverviewInput {
        total_lines,
        visible_rows: visible_lines,
        total_display_rows: total_rows,
        track_height_px: track_h,
        diagnostics: &context.view.problems_current,
        find_active,
        find_match_lines: &context.shell.w6.find_replace.match_lines,
        git_gutter: super::gutter_diff::active_git_gutter(context),
    };
    let colors = context.shell.theme.colors();
    let Some(ruler) = build_editor_overview_ruler(&input, colors, context.routes.jump_to_line)
    else {
        return;
    };
    // Use `StyleId::DEFAULT` (`AlignItems::Stretch`, zero padding) instead of `fit_row`
    // (`AlignItems::Center`), which otherwise shifted each zero-height Canvas down by `height / 2`.
    let ruler_styles = OverviewRulerStyles::uniform(StyleId::DEFAULT);
    let track_style = context.styles.shell.editor.overview_ruler_track;

    writer.begin_container(parent, track_style);
    if let Ok(ov) = LayoutOverride::new_checked(
        OVERVIEW_SCROLLBAR_WIDTH_PX,
        track_h,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    if !ruler.marks().is_empty() || ruler.viewport().is_some() {
        writer.begin_container(parent.child(3), StyleId::DEFAULT);
        LocalOffset::apply_box(
            writer,
            OVERVIEW_MARK_OFFSET_X_PX,
            0.0,
            OVERVIEW_MARK_WIDTH_PX,
            track_h,
        );
        ruler.emit(writer, parent.child(2), track_h, ruler_styles);
        writer.end();
    }
    writer.end();
}
