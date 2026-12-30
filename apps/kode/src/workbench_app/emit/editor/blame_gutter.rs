// @author kongweiguang
#![deny(unsafe_code)]

//! Compact `160px` gutter Git Blame annotation column with hunk collapsing, 5-step age shading,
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
pub(crate) const BLAME_GUTTER_WIDTH_PX: f32 = 160.0;
/// Reserved semantic child index for the blame gutter cell inside each editor visual row.
pub(crate) const BLAME_CELL_CHILD_INDEX: u64 = 11;
/// Base payload offset routed through `gutter_popup_op` when clicking a blame row.
pub(crate) const BLAME_REVEAL_LINE_BASE: u64 = 1_000_000;
/// Maximum horizontal author chars fitting beside `YYYY-MM-DD  ` inside `160px`.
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
        [0.20, 0.145, 0.10, 0.055, 0.018][idx]
    } else {
        [0.14, 0.105, 0.072, 0.04, 0.012][idx]
    };
    with_alpha(colors.accent, alpha)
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

/// Emits one compact `160px` blame annotation cell as the leftmost slot inside the editor gutter.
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
    let slot_style = if committed {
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
        let bucket = if info.is_uncommitted() {
            0
        } else {
            age_shade_bucket(info.author_time_secs, *now_secs)
        };
        let tint = if info.is_uncommitted() {
            with_alpha(colors.accent, if is_dark_surface(colors) { 0.24 } else { 0.16 })
        } else {
            age_shade_color(bucket, is_dark_surface(colors), colors)
        };
        emit_cell_background(writer, cell_node.child(0), row_h, tint, !continuation, colors);
        if committed {
            writer.on_click(
                context
                    .routes
                    .w10
                    .gutter_popup_op
                    .bind(BLAME_REVEAL_LINE_BASE.saturating_add(line_number)),
            );
            let short = short_commit_oid(info.oid.as_str());
            let a11y = tr_args(
                "git-blame-hunk-a11y",
                &[
                    ("short", kode_core::i18n::ArgValue::Str(short)),
                    ("author", kode_core::i18n::ArgValue::Str(info.author.trim())),
                    ("summary", kode_core::i18n::ArgValue::Str(info.summary.trim())),
                ],
            );
            writer.a11y(SemanticRole::Button, &a11y);
        }
        let label = format_blame_gutter_label(info, continuation);
        if !label.is_empty() {
            let fg = if info.is_uncommitted() {
                context.styles.text.accent
            } else {
                context.editor_font_tier.gutter_dim
            };
            writer.begin_container(cell_node.child(1), context.styles.shell.frame.fit_row);
            LocalOffset::apply_box(writer, 6.0, 0.0, BLAME_GUTTER_WIDTH_PX - 12.0, row_h);
            writer.text_styled(cell_node.child(2), fg, &label);
            writer.end();
        }
    } else {
        let colors = context.shell.theme.colors();
        emit_cell_background(writer, cell_node.child(0), row_h, Color::TRANSPARENT, false, colors);
    }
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
    if !state.shell.w6.blame_visible {
        return None;
    }
    let rel = super::gutter_diff::active_repo_rel_path(state).map(|(_, p)| p)?;
    if !state.shell.w6.git_gutter_sync.blame_matches_active(&rel) {
        return None;
    }
    let (line_number, rect) = hit_test_blame_cell_rect(state, ctx, pos)?;
    let (_, info, _) = lookup_blame_line(&state.shell.w6.blame_lines, line_number)?;
    let text = format_blame_tooltip(info);
    Some((TooltipTargetId::BlameGutterLine(line_number), rect, Some(text)))
}

/// Handles primary click on a blame annotation row to reveal that commit in Git Log.
pub(crate) fn try_handle_blame_primary_click(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> bool {
    if !state.shell.w6.blame_visible {
        return false;
    }
    let Some(rel) = super::gutter_diff::active_repo_rel_path(state).map(|(_, p)| p) else {
        return false;
    };
    if !state.shell.w6.git_gutter_sync.blame_matches_active(&rel) {
        return false;
    }
    let Some((line_number, _)) = hit_test_blame_cell_rect(state, ctx, pos) else {
        return false;
    };
    let Some(oid) = lookup_blame_line(&state.shell.w6.blame_lines, line_number)
        .filter(|(_, info, _)| !info.is_uncommitted())
        .map(|(_, info, _)| info.oid.as_str().to_owned())
    else {
        state.shell.notice = Some(tr("git-blame-commit-unavailable"));
        return true;
    };
    crate::workbench_app::controller::git_log::reveal::reveal_active_file_commit_in_git_log(
        state, &oid,
    );
    true
}

/// Resolves `(line_number, cell_rect)` when `pos` lies inside a visible blame gutter cell.
fn hit_test_blame_cell_rect(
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
mod tests {
    use super::*;
    use crate::workbench_app::theme::UiTheme;

    fn sample_blame(porcelain: &str, now_secs: i64) -> Vec<(u64, BlameLineInfo, i64)> {
        kode_git::parse_blame_porcelain(porcelain)
            .into_iter()
            .enumerate()
            .map(|(i, info)| ((i + 1) as u64, info, now_secs))
            .collect()
    }

    #[test]
    fn iso_date_and_consecutive_hunk_collapsing_work_accurately() {
        assert_eq!(format_iso_date(0), "1970-01-01");
        assert_eq!(format_iso_date(1_709_164_800), "2024-02-29");
        assert_eq!(format_iso_date(1_798_588_800), "2026-12-30");

        let porcelain = concat!(
            "1111111111111111111111111111111111111111 1 1 2\n",
            "author Alice Dev\n",
            "author-time 1798588800\n",
            "summary feat: add blame gutter\n",
            "filename src/lib.rs\n",
            "\tfn a() {}\n",
            "1111111111111111111111111111111111111111 2 2\n",
            "\tfn b() {}\n",
            "2222222222222222222222222222222222222222 3 3 1\n",
            "author Bob\n",
            "author-time 1790000000\n",
            "summary fix: spacing\n",
            "filename src/lib.rs\n",
            "\tfn c() {}\n",
        );
        let lines = sample_blame(porcelain, 1_798_588_800);
        assert!(!is_hunk_continuation(&lines, 1, lines[0].1.oid.as_str()));
        assert!(is_hunk_continuation(&lines, 2, lines[1].1.oid.as_str()));
        assert!(!is_hunk_continuation(&lines, 3, lines[2].1.oid.as_str()));

        let first = format_blame_gutter_label(&lines[0].1, false);
        assert_eq!(first, "2026-12-30  Alice Dev");
        assert!(format_blame_gutter_label(&lines[1].1, true).is_empty());
        assert_eq!(
            format_blame_tooltip(&lines[0].1),
            "1111111 · Alice Dev · 2026-12-30\nfeat: add blame gutter"
        );
        assert!(format_blame_tooltip(&BlameLineInfo::uncommitted()).contains("Not Committed Yet"));
    }

    #[test]
    fn five_step_age_shading_preserves_wcag_aa_in_dark_and_light_themes() {
        let now = 2_000_000_000_i64;
        assert_eq!(age_shade_bucket(now - 3_600, now), 0);
        assert_eq!(age_shade_bucket(now - 3 * 86_400, now), 1);
        assert_eq!(age_shade_bucket(now - 14 * 86_400, now), 2);
        assert_eq!(age_shade_bucket(now - 90 * 86_400, now), 3);
        assert_eq!(age_shade_bucket(now - 365 * 86_400, now), 4);

        for theme in [UiTheme::Dark, UiTheme::Light] {
            let colors = theme.colors();
            let is_dark = is_dark_surface(colors);
            let mut prev_alpha = u8::MAX;
            for bucket in 0..AGE_SHADE_STEPS {
                let tint = age_shade_color(bucket, is_dark, colors);
                assert!(tint.alpha() <= prev_alpha, "shading alpha must decrease with age");
                prev_alpha = tint.alpha();
                let bg = alpha_blend(tint, colors.card);
                let ratio = wcag_contrast_ratio(colors.text_body, bg);
                assert!(
                    ratio >= 4.5,
                    "{theme:?} bucket {bucket}: contrast {ratio:.2} < 4.5"
                );
            }
        }
        assert_eq!(blame_gutter_cell_size().width.0, 160.0);
    }
}

#[cfg(test)]
#[path = "blame_gutter_tests.rs"]
mod integration_tests;
