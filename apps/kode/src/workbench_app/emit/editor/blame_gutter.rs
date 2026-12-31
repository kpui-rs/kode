// @author kongweiguang
#![deny(unsafe_code)]

//! Compact `176px` gutter Git Blame annotation column with hunk collapsing, 5-step age shading,
//! hover tooltip formatting, and click-to-reveal commit lookup.
//!
//! Zero cost when closed: callers gate emission and hit-testing on `shell.w6.blame_visible`.

use kode_git::BlameLineInfo;
use kpui::kit::{LocalOffset, with_alpha};
use kpui::prelude::{
    EventCtx, LayoutOverride, LayoutOverrideFlags, LocalNodeKey, NodeKey, Point, Px, Rect,
    SemanticRole, SlotWriter, StyleId,
};
use kpui::types::{Color, VectorCommand};

use super::blame_ui::truncate_author;
use crate::workbench_app::controller::git_log::reveal::short_commit_oid;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::emit::overlays::tooltip::TooltipTargetId;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::theme::ThemeColors;

/// Compact fixed width for the gutter blame annotation column (logical px).
pub(crate) const BLAME_GUTTER_WIDTH_PX: f32 = 176.0;
/// Left padding inside the blame annotation cell (logical px).
pub(crate) const BLAME_LEFT_PAD_PX: f32 = 6.0;
/// Right padding reserved before the `1px` right divider so text never grazes line numbers.
pub(crate) const BLAME_RIGHT_PAD_PX: f32 = 8.0;
/// Width of the crisp vertical divider separating blame annotations from line numbers.
pub(crate) const BLAME_DIVIDER_WIDTH_PX: f32 = 1.0;
/// Clipped inner text width guaranteeing `>= 8px` clearance before the right divider.
pub(crate) const BLAME_TEXT_WIDTH_PX: f32 =
    BLAME_GUTTER_WIDTH_PX - BLAME_LEFT_PAD_PX - BLAME_RIGHT_PAD_PX - BLAME_DIVIDER_WIDTH_PX;
/// Reserved semantic child index for the blame gutter cell inside each editor visual row.
pub(crate) const BLAME_CELL_CHILD_INDEX: u64 = 11;
/// Base payload offset routed through `gutter_popup_op` when clicking a blame row.
pub(crate) const BLAME_REVEAL_LINE_BASE: u64 = 1_000_000;
/// Maximum author chars emitted beside `YYYY-MM-DD  ` inside the `176px` gutter column.
const BLAME_AUTHOR_MAX_CHARS: usize = 11;
/// Number of distinct commit-age heat shading steps (0 = newest, 4 = oldest).
pub(crate) const AGE_SHADE_STEPS: u8 = 5;

/// Left-aligned editor row container base matching `emit/editor.rs`.
const EDITOR_LINES_KEY: NodeKey = NodeKey::from_str("kode/editor/surface").child(10);

/// Looks up blame attribution for a 1-based line number (`O(1)` fast path when sequential).
#[must_use]
pub(crate) fn lookup_blame_line(
    lines: &[(u64, BlameLineInfo, i64)],
    line_number: u64,
) -> Option<&(u64, BlameLineInfo, i64)> {
    let idx = line_number.checked_sub(1)? as usize;
    if let Some(entry) = lines.get(idx)
        && entry.0 == line_number
    {
        return Some(entry);
    }
    lines.iter().find(|(ln, _, _)| *ln == line_number)
}

/// Returns `true` when `line_number` continues the exact same commit hunk as `line_number - 1`.
#[must_use]
pub(crate) fn is_hunk_continuation(
    lines: &[(u64, BlameLineInfo, i64)],
    line_number: u64,
    current_oid: &str,
) -> bool {
    let Some(prev_line) = line_number.checked_sub(1).filter(|&n| n >= 1) else {
        return false;
    };
    lookup_blame_line(lines, prev_line)
        .is_some_and(|(_, prev_info, _)| prev_info.oid.as_str() == current_oid)
}

/// Formats Unix epoch seconds into an exact UTC civil date `YYYY-MM-DD`.
#[must_use]
pub(crate) fn format_iso_date(epoch_secs: i64) -> String {
    let days = epoch_secs.div_euclid(86_400);
    // Howard Hinnant's civil_from_days algorithm (exact Gregorian calendar, zero deps).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}")
}

/// Maps commit age to a 5-step bucket (`0` = newest `<= 1d`, `4` = oldest `> 180d`).
#[must_use]
pub(crate) fn age_shade_bucket(author_time_secs: i64, now_epoch_secs: i64) -> u8 {
    let age_secs = now_epoch_secs.saturating_sub(author_time_secs).max(0);
    if age_secs <= 86_400 {
        0
    } else if age_secs <= 7 * 86_400 {
        1
    } else if age_secs <= 30 * 86_400 {
        2
    } else if age_secs <= 180 * 86_400 {
        3
    } else {
        4
    }
}

/// Returns `true` when `colors.card` represents a dark-polarity workbench theme.
#[must_use]
pub(crate) fn is_dark_surface(colors: ThemeColors) -> bool {
    relative_luminance(colors.card) < 0.5
}

/// Computes the subtle 5-step age-shading tint preserving WCAG AA text contrast in Dark and Light.
#[must_use]
pub(crate) fn age_shade_color(bucket: u8, is_dark: bool, colors: ThemeColors) -> Color {
    let idx = usize::from(bucket.min(AGE_SHADE_STEPS - 1));
    let alpha = if is_dark {
        [0.13, 0.095, 0.065, 0.038, 0.015][idx]
    } else {
        [0.14, 0.105, 0.072, 0.04, 0.012][idx]
    };
    with_alpha(colors.accent, alpha)
}

/// Returns the uncommitted blame row background tint preserving `>= 4.5:1` contrast in both themes.
#[must_use]
pub(crate) fn uncommitted_tint_color(is_dark: bool, colors: ThemeColors) -> Color {
    with_alpha(colors.accent, if is_dark { 0.14 } else { 0.16 })
}

/// Returns the hover/selected highlight background for interactive blame annotation rows.
#[must_use]
pub(crate) fn blame_hover_color(colors: ThemeColors) -> Color {
    colors.hover_row
}

/// Formats the compact single-line `ShortDate  Author` annotation text (blank on continuations).
#[must_use]
pub(crate) fn format_blame_gutter_label(info: &BlameLineInfo, is_continuation: bool) -> String {
    if is_continuation {
        return String::new();
    }
    if info.is_uncommitted() {
        return tr("git-blame-uncommitted");
    }
    let date = format_iso_date(info.author_time_secs);
    let author = truncate_author(info.author.trim(), BLAME_AUTHOR_MAX_CHARS);
    if author.is_empty() {
        date
    } else {
        format!("{date}  {author}")
    }
}

/// Formats the crisp floating hover tooltip (`<short_oid> · <author> · <date>\n<subject>`).
#[must_use]
pub(crate) fn format_blame_tooltip(info: &BlameLineInfo) -> String {
    if info.is_uncommitted() {
        return format!(
            "{}\n{}",
            info.author.trim(),
            tr("git-blame-uncommitted-summary")
        );
    }
    let short_oid = short_commit_oid(info.oid.as_str());
    let author = info.author.trim();
    let date = format_iso_date(info.author_time_secs);
    let summary = info.summary.trim();
    if summary.is_empty() {
        format!("{short_oid} · {author} · {date}")
    } else {
        format!("{short_oid} · {author} · {date}\n{summary}")
    }
}

/// Returns `true` when the active editor has matching blame lines ready for column rendering.
#[must_use]
pub(crate) fn is_blame_gutter_active(context: &RenderContext<'_>) -> bool {
    context.shell.w6.blame_visible
        && context
            .shell
            .w6
            .git_gutter_sync
            .blame_matches_active(&context.view.active_path)
}

/// Emits one compact `176px` blame annotation cell as the leftmost slot inside the editor gutter.
pub(crate) fn emit_blame_gutter_cell(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row_node: NodeKey,
    line_number: u64,
    show_line_content: bool,
) {
    let cell_node = row_node.child(BLAME_CELL_CHILD_INDEX);
    let row_h = context.editor_font_tier.row_height_px.max(16.0);
    let entry = show_line_content
        .then(|| lookup_blame_line(&context.shell.w6.blame_lines, line_number))
        .flatten();
    let committed = entry.is_some_and(|(_, info, _)| !info.is_uncommitted());
    let selected = context
        .shell
        .w6
        .git_gutter_sync
        .blame_popover()
        .is_some_and(|p| p.line_number == line_number);
    let slot_style = if entry.is_some() {
        context.styles.shell.editor.tab_close
    } else {
        context.styles.shell.frame.fit_row
    };
    writer.begin_container(cell_node, slot_style);
    if let Ok(ov) = LayoutOverride::new_checked(
        BLAME_GUTTER_WIDTH_PX,
        row_h,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    if let Some((_, info, now_secs)) = entry {
        let continuation = is_hunk_continuation(
            &context.shell.w6.blame_lines,
            line_number,
            info.oid.as_str(),
        );
        let colors = context.shell.theme.colors();
        let is_dark = is_dark_surface(colors);
        let bucket = if info.is_uncommitted() {
            0
        } else {
            age_shade_bucket(info.author_time_secs, *now_secs)
        };
        let tint = if selected {
            blame_hover_color(colors)
        } else if info.is_uncommitted() {
            uncommitted_tint_color(is_dark, colors)
        } else {
            age_shade_color(bucket, is_dark, colors)
        };
        emit_cell_background(writer, cell_node.child(0), row_h, tint, !continuation, colors);
        // Bind a real blame open/toggle command so UIA Invoke works; `record_pointer_down_handled_line` prevents mouse double-toggle.
        let click_action = crate::workbench_app::emit::overlays::blame_popover::blame_open_op(line_number)
            .map_or_else(
                || crate::workbench_app::emit::common::command_action(context, crate::workbench_app::messages::Command::Noop),
                |op| context.routes.w10.gutter_popup_op.bind(op),
            );
        writer.on_click(click_action);
        let a11y = if committed {
            let short = short_commit_oid(info.oid.as_str());
            tr_args(
                "git-blame-hunk-a11y",
                &[
                    ("short", kode_core::i18n::ArgValue::Str(short)),
                    ("author", kode_core::i18n::ArgValue::Str(info.author.trim())),
                    ("summary", kode_core::i18n::ArgValue::Str(info.summary.trim())),
                ],
            )
        } else {
            tr_args(
                "git-blame-uncommitted-a11y",
                &[("line", kode_core::i18n::ArgValue::Int(line_number as i64))],
            )
        };
        writer.a11y(SemanticRole::Button, &a11y);
        let label = format_blame_gutter_label(info, continuation);
        if !label.is_empty() {
            emit_blame_label(writer, context, cell_node, row_h, info.is_uncommitted() || selected, &label);
        }
    } else {
        let colors = context.shell.theme.colors();
        emit_cell_background(writer, cell_node.child(0), row_h, Color::TRANSPARENT, false, colors);
    }
    writer.end();
}

/// Emits the clipped blame annotation text leaving `>= 8px` right clearance before the divider.
fn emit_blame_label(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    cell_node: NodeKey,
    row_h: f32,
    emphasize: bool,
    label: &str,
) {
    // Use `text.body` for uncommitted/selected rows and `text.status` (`colors.text_muted` at 12px)
    // for committed rows so every age-shade bucket clears WCAG AA >= 4.5:1 in Dark and Light.
    let fg = if emphasize {
        context.styles.text.body
    } else {
        context.styles.text.status
    };
    let font_px = crate::workbench_app::chrome::tokens::font_scale().sm().0;
    let fitted = crate::workbench_app::font_metrics::truncate_prefix_with_ellipsis(
        label,
        BLAME_TEXT_WIDTH_PX,
        font_px,
    );
    writer.begin_container(cell_node.child(1), context.styles.shell.frame.fit_row);
    LocalOffset::apply_box(writer, BLAME_LEFT_PAD_PX, 0.0, BLAME_TEXT_WIDTH_PX, row_h);
    writer.text_styled(cell_node.child(2), fg, &fitted);
    writer.end();
}

/// Paints the tinted age background, optional hunk top separator, and crisp `1px` right divider.
fn emit_cell_background(
    writer: &mut SlotWriter,
    node: NodeKey,
    row_h: f32,
    tint: Color,
    draw_top_separator: bool,
    colors: ThemeColors,
) {
    let mut cmds = Vec::with_capacity(3);
    if tint.alpha() > 0 {
        cmds.push(VectorCommand::FillRect {
            rect: Rect::from_xywh(0.0, 0.0, BLAME_GUTTER_WIDTH_PX - 1.0, row_h),
            color: tint,
        });
    }
    if draw_top_separator {
        cmds.push(VectorCommand::Line {
            from: Point::new(Px(0.0), Px(0.5)),
            to: Point::new(Px(BLAME_GUTTER_WIDTH_PX - 1.0), Px(0.5)),
            stroke_width: Px(1.0),
            color: with_alpha(colors.divider, 0.55),
        });
    }
    cmds.push(VectorCommand::Line {
        from: Point::new(Px(BLAME_GUTTER_WIDTH_PX - 0.5), Px(0.0)),
        to: Point::new(Px(BLAME_GUTTER_WIDTH_PX - 0.5), Px(row_h)),
        stroke_width: Px(1.0),
        color: with_alpha(colors.divider, 0.85),
    });
    writer.begin_container(node, StyleId::DEFAULT);
    LocalOffset::apply_box(writer, 0.0, 0.0, BLAME_GUTTER_WIDTH_PX, row_h);
    writer.canvas(node.child(1), StyleId::DEFAULT, cmds);
    if let Ok(ov) = LayoutOverride::new_checked(
        BLAME_GUTTER_WIDTH_PX,
        row_h,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.end();
}

/// Hit-tests a visible blame annotation cell for hover tooltips (zero overhead when closed).
pub(crate) fn hit_test_blame_tooltip(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> Option<(TooltipTargetId, Rect<Px>, Option<String>)> {
    if !state.shell.w6.blame_visible
        || crate::workbench_app::emit::overlays::blame_popover::is_blame_popover_open(state)
    {
        return None;
    }
    let target = super::blame_ui::resolve_active_blame_target(state)?;
    if !state.shell.w6.git_gutter_sync.blame_matches_active(&target.display_path) {
        return None;
    }
    let (line_number, rect) = hit_test_blame_cell_rect(state, ctx, pos)?;
    let (_, info, _) = lookup_blame_line(&state.shell.w6.blame_lines, line_number)?;
    let text = format_blame_tooltip(info);
    Some((TooltipTargetId::BlameGutterLine(line_number), rect, Some(text)))
}

/// Handles primary click on a blame annotation row to open, switch, or toggle its commit popover.
pub(crate) fn try_handle_blame_primary_click(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> bool {
    if !state.shell.w6.blame_visible {
        return false;
    }
    let Some(target) = super::blame_ui::resolve_active_blame_target(state) else {
        return false;
    };
    if !state.shell.w6.git_gutter_sync.blame_matches_active(&target.display_path) {
        return false;
    }
    let Some((line_number, rect)) = hit_test_blame_cell_rect(state, ctx, pos) else {
        return false;
    };
    let Some((_, info, _)) = lookup_blame_line(&state.shell.w6.blame_lines, line_number) else {
        return false;
    };
    let popover = crate::workbench_app::emit::overlays::blame_popover::BlamePopoverState {
        line_number,
        anchor_rect: rect,
        repo_root: Some(target.repo_root),
        repo_rel_path: target.repo_rel_path,
        display_path: target.display_path,
        info: info.clone(),
    };
    crate::workbench_app::emit::overlays::blame_popover::record_pointer_down_handled_line(line_number);
    let _ = crate::workbench_app::emit::overlays::blame_popover::toggle_or_switch_blame_popover(
        state, popover,
    );
    true
}

/// Resolves `(line_number, cell_rect)` when `pos` lies inside a visible blame gutter cell.
pub(crate) fn hit_test_blame_cell_rect(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> Option<(u64, Rect<Px>)> {
    let visible = state.controller.try_borrow().ok()?.active_visible_line_numbers(120);
    for line_number in visible {
        let row_key = kode_editor::visual_row_node_key(EDITOR_LINES_KEY, line_number, 0);
        let cell_key = LocalNodeKey::semantic(row_key.child(BLAME_CELL_CHILD_INDEX));
        let Some(rect) = ctx.node_bounds(cell_key) else {
            continue;
        };
        if pos.x.0 >= rect.origin.x.0
            && pos.x.0 < rect.origin.x.0 + rect.size.width.0
            && pos.y.0 >= rect.origin.y.0
            && pos.y.0 < rect.origin.y.0 + rect.size.height.0
        {
            return Some((line_number, rect));
        }
    }
    None
}

fn srgb_channel_to_linear(c: u8) -> f32 {
    let s = f32::from(c) / 255.0;
    if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
}

fn relative_luminance(c: Color) -> f32 {
    let [r, g, b, _] = c.to_rgba8_premul();
    0.2126 * srgb_channel_to_linear(r)
        + 0.7152 * srgb_channel_to_linear(g)
        + 0.0722 * srgb_channel_to_linear(b)
}

#[cfg(test)]
fn alpha_blend(fg: Color, bg: Color) -> Color {
    let [fr, fg_g, fb, fa] = fg.to_rgba8_premul();
    let [br, bg_g, bb, _] = bg.to_rgba8_premul();
    let inv = 1.0 - f32::from(fa) / 255.0;
    Color::from_rgba8_unpremultiplied(
        (f32::from(fr) + f32::from(br) * inv).round().min(255.0) as u8,
        (f32::from(fg_g) + f32::from(bg_g) * inv).round().min(255.0) as u8,
        (f32::from(fb) + f32::from(bb) * inv).round().min(255.0) as u8,
        255,
    )
}

#[cfg(test)]
fn wcag_contrast_ratio(a: Color, b: Color) -> f32 {
    let l1 = relative_luminance(a);
    let l2 = relative_luminance(b);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

/// Estimates tooltip dimensions cleanly for single- and multi-line blame tooltip cards.
#[cfg(test)]
pub(crate) fn blame_gutter_cell_size() -> kpui::prelude::Size<Px> {
    kpui::prelude::Size::new(Px(BLAME_GUTTER_WIDTH_PX), Px(22.0))
}

#[cfg(test)]
#[path = "blame_gutter_clearance_tests.rs"]
mod clearance_tests;

#[cfg(test)]
#[path = "blame_gutter_tests.rs"]
mod integration_tests;
