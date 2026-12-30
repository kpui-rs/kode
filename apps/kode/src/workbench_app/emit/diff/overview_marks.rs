// @author kongweiguang
#![deny(unsafe_code)]

//! Sleek `10px` right-edge overview change marks ruler, moved-code palette, and unified fold projection.

use kode_core::i18n::ArgValue;
use kode_git::diff_engine::MovedLineMask;
use kode_git::{DiffRow, DiffViewLayout, DiffViewRow, HunkId};
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};
use kpui::types::{Color, Point, Px, Rect, VectorCommand};

use super::gutter_widgets::fixed_box;
use super::rows::rows_wrap::{WrapPaneSide, sbs_visual_span, single_side_visual_span};
use super::viewport::wrap_line_segments;
use crate::workbench_app::controller::{DiffViewData, GitLogController};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::theme::ThemeColors;

/// Fixed width of the sleek right-edge overview change marks ruler in logical pixels.
pub(super) const OVERVIEW_RULER_WIDTH_PX: f32 = 10.0;
/// Minimum tick height keeping single-line changes visible at any file length.
pub(super) const MIN_OVERVIEW_TICK_H_PX: f32 = 3.0;
/// Horizontal inset inside the `10px` ruler track so ticks frame cleanly.
const OVERVIEW_TICK_INSET_X_PX: f32 = 2.0;
/// Maximum clickable tick elements emitted so massive files stay bounded.
const MAX_CLICKABLE_OVERVIEW_TICKS: usize = 64;
/// Side-by-side wrap column count matching `rows.rs`.
const SBS_WRAP_COLS: usize = 54;
/// Single-pane wrap column count matching `rows.rs`.
const SINGLE_WRAP_COLS: usize = 108;

/// Dark-theme calm soft violet fill for relocated code blocks (`#3A2D4F`).
pub(super) const MOVED_FILL_DARK: Color = Color::from_rgba8_unpremultiplied(0x3A, 0x2D, 0x4F, 0xFF);
/// Light-theme soft lavender fill for relocated code blocks (`#EAE2F8`).
pub(super) const MOVED_FILL_LIGHT: Color = Color::from_rgba8_unpremultiplied(0xEA, 0xE2, 0xF8, 0xFF);
/// Dark-theme soft violet accent used for ribbon strokes, edge markers, and overview ticks.
pub(super) const MOVED_ACCENT_DARK: Color = Color::from_rgba8_unpremultiplied(0x9D, 0x7F, 0xD9, 0xFF);
/// Light-theme violet accent used for ribbon strokes, edge markers, and overview ticks.
pub(super) const MOVED_ACCENT_LIGHT: Color = Color::from_rgba8_unpremultiplied(0x7C, 0x5C, 0xBF, 0xFF);

/// Visual classification for one overview ruler tick mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OverviewMarkKind {
    Added,
    Modified,
    Deleted,
    Moved,
}

/// Logical-to-visual overview tick merged across consecutive rows of the same change kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OverviewTick {
    pub(super) start_visual: usize,
    pub(super) end_visual: usize,
    pub(super) kind: OverviewMarkKind,
    pub(super) hunk_ordinal: usize,
}

/// Positioned overview tick rectangle inside the `10px` right-edge ruler.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct OverviewTickRect {
    pub(super) x_px: f32,
    pub(super) y_px: f32,
    pub(super) w_px: f32,
    pub(super) h_px: f32,
    pub(super) kind: OverviewMarkKind,
    pub(super) start_visual: usize,
    pub(super) hunk_ordinal: usize,
}

/// Layout-projected fold entry used to verify parity across Side-by-Side, Unified, and Top-Bottom.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ProjectedFoldEntry {
    pub(super) fold_id: u64,
    pub(super) line_count: u64,
    pub(super) expanded: bool,
    pub(super) visual_row: usize,
}

/// Returns whether the active theme palette represents a dark appearance.
#[must_use]
pub(super) fn is_dark_theme(colors: ThemeColors) -> bool {
    let [r, g, b, _] = colors.card.to_rgba8_premul();
    let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
    luma < 128.0
}

/// Returns the soft violet fill tint matching the active dark or light theme.
#[must_use]
pub(super) fn moved_fill_color(colors: ThemeColors) -> Color {
    if is_dark_theme(colors) {
        MOVED_FILL_DARK
    } else {
        MOVED_FILL_LIGHT
    }
}

/// Returns the soft violet accent/stroke color matching the active dark or light theme.
#[must_use]
pub(super) fn moved_accent_color(colors: ThemeColors) -> Color {
    if is_dark_theme(colors) {
        MOVED_ACCENT_DARK
    } else {
        MOVED_ACCENT_LIGHT
    }
}

/// Returns the crisp `3px` left accent bar + subtle violet tint commands for a moved code row.
#[must_use]
pub(super) fn moved_marker_commands(row_height_px: f32, colors: ThemeColors) -> Vec<VectorCommand> {
    let accent = moved_accent_color(colors);
    let fill_alpha = if is_dark_theme(colors) { 0.36 } else { 0.45 };
    vec![
        VectorCommand::FillRect {
            rect: Rect::from_xywh(0.0, 0.0, 3.0, row_height_px),
            color: accent,
        },
        VectorCommand::FillRect {
            rect: Rect::from_xywh(3.0, 0.0, 6.0, row_height_px),
            color: kpui::kit::with_alpha(moved_fill_color(colors), fill_alpha),
        },
    ]
}

/// Computes visual row span of one `DiffViewRow` identically across layout emitters.
#[must_use]
pub(super) fn layout_row_visual_span(
    row: &DiffViewRow,
    layout: DiffViewLayout,
    word_wrap: bool,
) -> usize {
    match layout {
        DiffViewLayout::SideBySide => sbs_visual_span(row, word_wrap, SBS_WRAP_COLS),
        DiffViewLayout::TopBottom => {
            single_side_visual_span(row, word_wrap, SINGLE_WRAP_COLS, WrapPaneSide::Right)
        }
        DiffViewLayout::Unified => match row {
            DiffViewRow::UnchangedFold { .. } => 1,
            DiffViewRow::Content { row: inner, .. } => match inner {
                DiffRow::Gap => 0,
                DiffRow::Modified { old, new, .. } => {
                    if !word_wrap {
                        2
                    } else {
                        wrap_line_segments(old.text(), SINGLE_WRAP_COLS).len().max(1)
                            + wrap_line_segments(new.text(), SINGLE_WRAP_COLS).len().max(1)
                    }
                }
                DiffRow::Equal(line) | DiffRow::Added(line) | DiffRow::Removed(line) => {
                    if !word_wrap {
                        1
                    } else {
                        wrap_line_segments(line.text(), SINGLE_WRAP_COLS).len().max(1)
                    }
                }
            },
        },
    }
}

/// Projects total visual rows and fold header offsets consistently for any diff layout.
///
/// Guarantees that every `UnchangedFold` bar keeps identical `(fold_id, line_count, expanded)`
/// identity when switching between Side-by-Side, Unified, and Top-Bottom layouts.
#[cfg(test)]
#[must_use]
pub(super) fn project_layout_folds(
    rows: &[DiffViewRow],
    layout: DiffViewLayout,
    word_wrap: bool,
) -> (usize, Vec<ProjectedFoldEntry>) {
    let mut cursor = 0_usize;
    let mut folds = Vec::new();
    for row in rows {
        if let DiffViewRow::UnchangedFold {
            fold_id,
            line_count,
            expanded,
            ..
        } = row
        {
            folds.push(ProjectedFoldEntry {
                fold_id: *fold_id,
                line_count: *line_count,
                expanded: *expanded,
                visual_row: cursor,
            });
        }
        cursor = cursor.saturating_add(layout_row_visual_span(row, layout, word_wrap));
    }
    (cursor, folds)
}

/// Collects merged proportional hunk ticks in exact layout-projected visual coordinates.
#[must_use]
pub(super) fn collect_overview_ticks(
    rows: &[DiffViewRow],
    moved: &MovedLineMask,
    layout: DiffViewLayout,
    word_wrap: bool,
) -> (Vec<OverviewTick>, usize) {
    let mut ticks: Vec<OverviewTick> = Vec::new();
    let mut cursor = 0_usize;
    let mut seen_hunks: Vec<HunkId> = Vec::new();

    for (row_idx, row) in rows.iter().enumerate() {
        let span = layout_row_visual_span(row, layout, word_wrap);
        let (kind, hunk_ordinal) = match row {
            DiffViewRow::Content {
                row: inner,
                whitespace_ignored: false,
                hunk_id,
                ..
            } => {
                let row_kind = if moved.is_row_moved(row_idx) {
                    Some(OverviewMarkKind::Moved)
                } else {
                    match inner {
                        DiffRow::Added(_) => Some(OverviewMarkKind::Added),
                        DiffRow::Removed(_) => Some(OverviewMarkKind::Deleted),
                        DiffRow::Modified { .. } => Some(OverviewMarkKind::Modified),
                        DiffRow::Equal(_) | DiffRow::Gap => None,
                    }
                };
                let ordinal = if row_kind.is_some() && span > 0 {
                    // Match `DiffDocument::visible_hunk_ids()` order even if a hunk splits across
                    // moved/modified ticks or equal context rows.
                    match *hunk_id {
                        Some(id) if seen_hunks.last().copied() == Some(id) => {
                            seen_hunks.len().saturating_sub(1)
                        }
                        Some(id) => {
                            if let Some(pos) = seen_hunks.iter().position(|existing| *existing == id) {
                                pos
                            } else {
                                let pos = seen_hunks.len();
                                seen_hunks.push(id);
                                pos
                            }
                        }
                        None => seen_hunks.len(),
                    }
                } else {
                    0
                };
                (row_kind, ordinal)
            }
            _ => (None, 0),
        };
        if let Some(mark_kind) = kind
            && span > 0
        {
            let start = cursor;
            let end = cursor.saturating_add(span);
            if let Some(prev) = ticks.last_mut()
                && prev.kind == mark_kind
                && prev.end_visual == start
                && prev.hunk_ordinal == hunk_ordinal
            {
                prev.end_visual = end;
            } else {
                ticks.push(OverviewTick {
                    start_visual: start,
                    end_visual: end,
                    kind: mark_kind,
                    hunk_ordinal,
                });
            }
        }
        cursor = cursor.saturating_add(span);
    }

    (ticks, cursor)
}

/// Scales overview ticks proportionally across `track_height_px` inside the `10px` ruler.
#[must_use]
pub(super) fn layout_overview_ticks(
    ticks: &[OverviewTick],
    total_visual: usize,
    track_height_px: f32,
) -> Vec<OverviewTickRect> {
    if total_visual == 0 || !track_height_px.is_finite() || track_height_px <= 0.0 {
        return Vec::new();
    }
    let denom = total_visual.max(1) as f32;
    let w_px = (OVERVIEW_RULER_WIDTH_PX - OVERVIEW_TICK_INSET_X_PX * 2.0).max(2.0);
    ticks
        .iter()
        .map(|tick| {
            let y0 = (tick.start_visual as f32 / denom) * track_height_px;
            let y1 = (tick.end_visual as f32 / denom) * track_height_px;
            let h_px = (y1 - y0).max(MIN_OVERVIEW_TICK_H_PX).min(track_height_px);
            let y_px = y0.clamp(0.0, (track_height_px - h_px).max(0.0));
            OverviewTickRect {
                x_px: OVERVIEW_TICK_INSET_X_PX,
                y_px,
                w_px,
                h_px,
                kind: tick.kind,
                start_visual: tick.start_visual,
                hunk_ordinal: tick.hunk_ordinal,
            }
        })
        .collect()
}

/// Computes `(top_px, height_px)` for the translucent viewport thumb overlaid on the ruler.
#[must_use]
pub(super) fn compute_viewport_thumb(
    scroll_row: usize,
    visible_rows: usize,
    total_visual: usize,
    track_height_px: f32,
) -> (f32, f32) {
    if total_visual == 0 || !track_height_px.is_finite() || track_height_px <= 0.0 {
        return (0.0, 0.0);
    }
    let denom = total_visual as f32;
    let raw_y = (scroll_row.min(total_visual) as f32 / denom) * track_height_px;
    let raw_h = ((visible_rows.max(1) as f32 / denom) * track_height_px)
        .max(14.0)
        .min(track_height_px);
    let y = raw_y.clamp(0.0, (track_height_px - raw_h).max(0.0));
    (y, raw_h)
}

/// Maps an overview ruler tick directly to the exact hunk ordinal jump message.
#[must_use]
pub(super) const fn resolve_tick_jump_msg(hunk_ordinal: usize) -> WorkbenchMsg {
    WorkbenchMsg::DiffJumpToHunk(hunk_ordinal as u64)
}

/// Resolves the theme-matched color for one overview ruler tick mark.
#[must_use]
pub(super) fn overview_mark_color(kind: OverviewMarkKind, colors: ThemeColors) -> Color {
    match kind {
        OverviewMarkKind::Added => colors.git_a,
        OverviewMarkKind::Modified => colors.git_m,
        OverviewMarkKind::Deleted => colors.git_d,
        OverviewMarkKind::Moved => moved_accent_color(colors),
    }
}

/// Builds vector draw commands for the `10px` overview ruler background, ticks, and thumb.
#[must_use]
pub(super) fn build_overview_ruler_commands(
    rects: &[OverviewTickRect],
    thumb: (f32, f32),
    track_height_px: f32,
    colors: ThemeColors,
) -> Vec<VectorCommand> {
    let mut cmds = Vec::with_capacity(rects.len() + 4);
    cmds.push(VectorCommand::FillRect {
        rect: Rect::from_xywh(0.0, 0.0, OVERVIEW_RULER_WIDTH_PX, track_height_px),
        color: kpui::kit::with_alpha(colors.card, 0.65),
    });
    cmds.push(VectorCommand::Line {
        from: Point::new(Px(0.5), Px(0.0)),
        to: Point::new(Px(0.5), Px(track_height_px)),
        stroke_width: Px(1.0),
        color: kpui::kit::with_alpha(colors.divider, 0.65),
    });
    for tick in rects {
        cmds.push(VectorCommand::FillRect {
            rect: Rect::from_xywh(tick.x_px, tick.y_px, tick.w_px, tick.h_px),
            color: overview_mark_color(tick.kind, colors),
        });
    }
    let (thumb_y, thumb_h) = thumb;
    if thumb_h > 0.0 {
        cmds.push(VectorCommand::FillRect {
            rect: Rect::from_xywh(1.0, thumb_y, OVERVIEW_RULER_WIDTH_PX - 2.0, thumb_h),
            color: kpui::kit::with_alpha(colors.text_muted, 0.16),
        });
    }
    cmds
}

/// Emits the sleek `10px` right-edge overview change marks ruler with clickable hunk jump targets.
pub(super) fn emit_overview_ruler(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    moved: &MovedLineMask,
    parent: NodeKey,
    visible_rows: usize,
    word_wrap: bool,
) {
    let (ticks, total_visual) = collect_overview_ticks(&diff.rows, moved, diff.layout, word_wrap);
    if ticks.is_empty() && total_visual <= visible_rows {
        return;
    }
    let track_h = (visible_rows.max(1) as f32 * GitLogController::DIFF_ROW_HEIGHT_PX as f32).max(24.0);
    let rects = layout_overview_ticks(&ticks, total_visual, track_h);
    let thumb = compute_viewport_thumb(diff.scroll_row, visible_rows, total_visual, track_h);
    let colors = context.shell.theme.colors();
    let style = context.styles.shell.git_diff.diff_center_gutter;

    writer.begin_container(parent, style);
    if let Some(ov) = fixed_box(OVERVIEW_RULER_WIDTH_PX, track_h) {
        writer.set_layout_override(ov);
    }
    writer.a11y(SemanticRole::Region, &tr("git-diff-overview-ruler-a11y"));

    let cmds = build_overview_ruler_commands(&rects, thumb, track_h, colors);
    writer.canvas(parent.child(1), style, cmds);
    if let Some(ov) = fixed_box(OVERVIEW_RULER_WIDTH_PX, track_h) {
        writer.set_layout_override(ov);
    }

    for (idx, tick) in rects.iter().take(MAX_CLICKABLE_OVERVIEW_TICKS).enumerate() {
        let WorkbenchMsg::DiffJumpToHunk(target_ordinal) = resolve_tick_jump_msg(tick.hunk_ordinal) else {
            continue;
        };
        let label = tr_args(
            "git-diff-overview-mark-a11y",
            &[("index", ArgValue::Int(tick.hunk_ordinal as i64 + 1))],
        );
        let hit_node = parent.child(100 + idx as u64);
        writer.begin_container(hit_node, context.styles.shell.git_diff.diff_gutter);
        kpui::kit::LocalOffset::apply_box(
            writer,
            0.0,
            tick.y_px,
            OVERVIEW_RULER_WIDTH_PX,
            tick.h_px.max(6.0),
        );
        writer.on_click(context.routes.diff_jump_to_hunk.bind(target_ordinal));
        writer.a11y(SemanticRole::Button, &label);
        writer.end();
    }
    writer.end();
}
