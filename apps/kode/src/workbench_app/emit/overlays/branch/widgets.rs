// @author kongweiguang
#![deny(unsafe_code)]

//! Custom vector widgets and deterministic multi-repo palette for the topbar Branch Popup.

use std::f32::consts::FRAC_PI_2;

use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SlotWriter};
use kpui::types::{Color, Point, Px, Rect, Size, VectorCommand};

use crate::workbench_app::emit::common::RenderContext;

/// Shared 10-color repository badge palette matching Commit Panel and Git Log 100%.
pub(super) const GIT_REPO_BADGE_PALETTE: [u32; 10] = [
    0xFF4D_8A5A, // TOKEN-ALLOW: shared Wave 21b repo badge palette
    0xFF6E_63B5, // TOKEN-ALLOW: shared Wave 21b repo badge palette
    0xFF3F_8E85, // TOKEN-ALLOW: shared Wave 21b repo badge palette
    0xFF8C_539E, // TOKEN-ALLOW: shared Wave 21b repo badge palette
    0xFF8D_5E46, // TOKEN-ALLOW: shared Wave 21b repo badge palette
    0xFF8A_7643, // TOKEN-ALLOW: shared Wave 21b repo badge palette
    0xFF8A_566B, // TOKEN-ALLOW: shared Wave 21b repo badge palette
    0xFF2B_8C5B, // TOKEN-ALLOW: shared Wave 21b repo badge palette
    0xFF4C_7BBF, // TOKEN-ALLOW: shared Wave 21b repo badge palette
    0xFF7D_6E5D, // TOKEN-ALLOW: shared Wave 21b repo badge palette
];

/// Warm amber color for the current HEAD tag icon matching the reference popup.
pub(super) const AMBER_HEAD_TAG_ARGB: u32 = 0xFFD9_A74A; // TOKEN-ALLOW: reference HEAD tag amber

/// Reference dark-mode horizontal divider line color between popup sections.
const DARK_DIVIDER_ARGB: u32 = 0xFF39_3B40; // TOKEN-ALLOW: reference dark popup divider

/// Deterministic FNV-1a lowercase hash fallback when no workspace repository list is present.
#[must_use]
fn repo_badge_hash_u32(repo_name: &str) -> u32 {
    let mut h: u32 = 2_166_136_261;
    for b in repo_name.bytes() {
        h ^= u32::from(b.to_ascii_lowercase());
        h = h.wrapping_mul(16_777_619);
    }
    GIT_REPO_BADGE_PALETTE[(h as usize) % GIT_REPO_BADGE_PALETTE.len()]
}

/// Maps a repository name to its deterministic badge ARGB color using sorted workspace indexing.
///
/// Sorting unique lowercase names across all discovered workspace repositories assigns distinct
/// palette slots with zero collisions for up to ten repositories, falling back to FNV-1a only
/// when the discovered list is empty or omits the requested name.
#[must_use]
pub(super) fn repo_badge_color_in_workspace_u32<'a>(
    repo_name: &str,
    workspace_repo_names: impl IntoIterator<Item = &'a str>,
) -> u32 {
    let mut sorted: Vec<String> = workspace_repo_names
        .into_iter()
        .map(str::to_lowercase)
        .collect();
    if sorted.is_empty() {
        return repo_badge_hash_u32(repo_name);
    }
    sorted.sort();
    sorted.dedup();
    let target = repo_name.to_lowercase();
    match sorted.binary_search(&target) {
        Ok(idx) => GIT_REPO_BADGE_PALETTE[idx % GIT_REPO_BADGE_PALETTE.len()],
        Err(_) => repo_badge_hash_u32(repo_name),
    }
}

/// Converts a packed `0xAARRGGBB` integer into a KPUI `Color`.
#[must_use]
pub(super) const fn argb_to_color(argb: u32) -> Color {
    let a = ((argb >> 24) & 0xFF) as u8;
    let r = ((argb >> 16) & 0xFF) as u8;
    let g = ((argb >> 8) & 0xFF) as u8;
    let b = (argb & 0xFF) as u8;
    Color::from_rgba8_unpremultiplied(r, g, b, a)
}

/// Action glyphs drawn with crisp diagonal vector strokes for exact reference parity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BranchActionGlyph {
    /// Diagonal bottom-left update/pull arrow with corner L-stop (`↙`).
    UpdateDownLeft,
    /// Diagonal top-right push arrow (`↗`).
    PushUpRight,
    /// Compact header update down-left arrow into an open bottom-left bracket.
    HeaderUpdate,
}

/// Builds a closed rounded-rectangle polygon for crisp `FillPolygon` badges.
fn rounded_rect_points(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<Point<Px>> {
    let radius = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let corners = [
        (x + w - radius, y + radius, -FRAC_PI_2),
        (x + w - radius, y + h - radius, 0.0),
        (x + radius, y + h - radius, FRAC_PI_2),
        (x + radius, y + radius, FRAC_PI_2 * 2.0),
    ];
    let steps = 3_usize;
    let mut pts = Vec::with_capacity(corners.len() * (steps + 1));
    for (cx, cy, start) in corners {
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let angle = start + t * FRAC_PI_2;
            pts.push(Point::new(
                Px(cx + radius * angle.cos()),
                Px(cy + radius * angle.sin()),
            ));
        }
    }
    pts
}

/// Applies an exact `FIXED_W | FIXED_H` layout override to the most recently emitted node.
pub(super) fn apply_fixed_size(writer: &mut SlotWriter, width_px: f32, height_px: f32) {
    if let Ok(over) = LayoutOverride::new_checked(
        width_px,
        height_px,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(over);
    }
}

/// Emits a fixed-width invisible horizontal spacer for exact icon/branch text alignment.
pub(super) fn emit_fixed_spacer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    width_px: f32,
) {
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    if let Ok(over) =
        LayoutOverride::new_checked(width_px, 1.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W)
    {
        writer.set_layout_override(over);
    }
    writer.end();
}

/// Emits the exact `12×12` rounded (`radius: 2px`) repository color square.
pub(super) fn emit_repo_color_square(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    repo_name: &str,
) {
    let all_names = context
        .shell
        .w6
        .git_multi
        .repos
        .iter()
        .map(|repo| repo.name.as_str());
    let color = argb_to_color(repo_badge_color_in_workspace_u32(repo_name, all_names));
    let cmds = vec![VectorCommand::FillPolygon {
        points: rounded_rect_points(0.0, 0.0, 12.0, 12.0, 2.0),
        color,
    }];
    writer.canvas(node, context.styles.shell.frame.fit_row, cmds);
    apply_fixed_size(writer, 12.0, 12.0);
}

/// Emits the solid amber (`#D9A74A`) tag icon used for the current checked-out HEAD branch.
pub(super) fn emit_amber_tag_icon(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let amber = argb_to_color(AMBER_HEAD_TAG_ARGB);
    let hole_bg = context.shell.theme.colors().popup;
    let tag_pts = vec![
        Point::new(Px(2.0), Px(7.8)),
        Point::new(Px(7.4), Px(2.4)),
        Point::new(Px(13.2), Px(2.4)),
        Point::new(Px(13.2), Px(8.2)),
        Point::new(Px(7.8), Px(13.6)),
    ];
    let cmds = vec![
        VectorCommand::FillPolygon {
            points: tag_pts,
            color: amber,
        },
        VectorCommand::FillCircle {
            center: Point::new(Px(10.5), Px(5.1)),
            radius: Px(1.35),
            color: hole_bg,
        },
    ];
    writer.canvas(node, context.styles.shell.frame.fit_row, cmds);
    apply_fixed_size(writer, 16.0, 16.0);
}

/// Emits one crisp `16×16` diagonal action glyph matching the topbar Branch Popup reference.
pub(super) fn emit_action_glyph(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    glyph: BranchActionGlyph,
    color: Color,
) {
    let sw = Px(1.35);
    let cmds = match glyph {
        BranchActionGlyph::UpdateDownLeft => vec![
            VectorCommand::Line {
                from: Point::new(Px(12.2), Px(3.8)),
                to: Point::new(Px(4.2), Px(11.8)),
                stroke_width: sw,
                color,
            },
            VectorCommand::StrokePolyline {
                points: vec![
                    Point::new(Px(4.0), Px(6.2)),
                    Point::new(Px(4.0), Px(12.0)),
                    Point::new(Px(9.8), Px(12.0)),
                ],
                stroke_width: sw,
                color,
            },
        ],
        BranchActionGlyph::PushUpRight => vec![
            VectorCommand::Line {
                from: Point::new(Px(3.8), Px(12.2)),
                to: Point::new(Px(11.8), Px(4.2)),
                stroke_width: sw,
                color,
            },
            VectorCommand::StrokePolyline {
                points: vec![
                    Point::new(Px(6.2), Px(4.0)),
                    Point::new(Px(12.0), Px(4.0)),
                    Point::new(Px(12.0), Px(9.8)),
                ],
                stroke_width: sw,
                color,
            },
        ],
        BranchActionGlyph::HeaderUpdate => vec![
            // Single clean down-left arrow into a bottom-left bracket for razor-sharp 14-16px rendering.
            VectorCommand::Line {
                from: Point::new(Px(12.0), Px(4.0)),
                to: Point::new(Px(4.2), Px(11.8)),
                stroke_width: Px(1.25),
                color,
            },
            VectorCommand::StrokePolyline {
                points: vec![
                    Point::new(Px(4.0), Px(6.5)),
                    Point::new(Px(4.0), Px(12.0)),
                    Point::new(Px(9.5), Px(12.0)),
                ],
                stroke_width: Px(1.25),
                color,
            },
        ],
    };
    writer.canvas(node, context.styles.shell.frame.fit_row, cmds);
    apply_fixed_size(writer, 16.0, 16.0);
}

/// Emits a full-width `1px` horizontal divider (`#393B40` in Dark mode) with vertical margin.
pub(super) fn emit_section_divider(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    width_px: f32,
) {
    let color = if matches!(context.shell.theme, crate::workbench_app::theme::UiTheme::Dark) {
        argb_to_color(DARK_DIVIDER_ARGB)
    } else {
        context.shell.theme.colors().divider
    };
    let cmds = vec![VectorCommand::FillRect {
        rect: Rect {
            origin: Point::new(Px(0.0), Px(4.0)),
            size: Size::new(Px(width_px), Px(1.0)),
        },
        color,
    }];
    writer.canvas(node, context.styles.shell.frame.fit_row, cmds);
    apply_fixed_size(writer, width_px, 9.0);
}

/// Row trailing content descriptors used to compute available branch-name width.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BranchRowBudget<'a> {
    pub(crate) upstream: Option<&'a str>,
    pub(crate) sync_label: Option<&'a str>,
    pub(crate) has_worktree: bool,
    pub(crate) show_submenu_chevron: bool,
    pub(crate) has_scrollbar_gutter: bool,
}

/// Computes how many characters fit in the branch name column from live row width.
pub(crate) fn branch_name_max_chars(budget: BranchRowBudget<'_>) -> usize {
    let font_px = crate::workbench_app::chrome::tokens::font_scale().sm().0;
    let has_trailing = budget.upstream.is_some()
        || budget.sync_label.is_some()
        || budget.has_worktree
        || budget.show_submenu_chevron;
    let mut used_px = if has_trailing {
        52.0 + super::list_view::BRANCH_ROW_INDENT_PX
    } else {
        44.0 + super::list_view::BRANCH_ROW_INDENT_PX
    };
    if budget.has_scrollbar_gutter {
        used_px += super::BRANCH_SCROLLBAR_GUTTER_PX;
    }
    if budget.show_submenu_chevron {
        used_px += 22.0;
    }
    if let Some(up) = budget.upstream {
        used_px += crate::workbench_app::font_metrics::text_width_px(up, font_px).min(96.0) + 8.0;
    }
    if let Some(sync) = budget.sync_label {
        used_px += crate::workbench_app::font_metrics::text_width_px(sync, font_px) + 8.0;
    }
    if budget.has_worktree {
        used_px += 26.0;
    }
    let avail_px = (super::super::branch_actions::BRANCH_LIST_WIDTH_PX - used_px).max(60.0);
    let char_px = crate::workbench_app::font_metrics::ui_char_width_px(font_px, true).max(1.0);
    (avail_px / char_px).floor().clamp(12.0, 44.0) as usize
}

/// Formats a detached `HEAD` label via Fluent with a 7-character short OID.
pub(crate) fn format_detached_head(oid: &str) -> String {
    let short = oid.get(..7).unwrap_or(oid);
    crate::workbench_app::i18n::tr_args(
        "git-branch-detached-at",
        &[("short", kode_core::i18n::ArgValue::Str(short))],
    )
}

/// Formats compact `↑A` / `↓B` tracking counts, omitting zero values entirely.
#[must_use]
pub(super) fn format_ahead_behind(ahead: u64, behind: u64) -> Option<String> {
    match (ahead, behind) {
        (0, 0) => None,
        (a, 0) => Some(format!("↑{a}")),
        (0, b) => Some(format!("↓{b}")),
        (a, b) => Some(format!("↑{a} ↓{b}")),
    }
}

/// Truncates a long branch name cleanly at Unicode character boundaries.
pub(crate) fn truncate_branch_name(name: &str, max_chars: usize) -> String {
    if name.chars().count() <= max_chars {
        return name.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = name.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::format_ahead_behind;

    #[test]
    fn branch_popup_ahead_behind_omits_zeros_and_formats_compactly() {
        assert_eq!(format_ahead_behind(0, 0), None);
        assert_eq!(format_ahead_behind(4, 0), Some("↑4".to_owned()));
        assert_eq!(format_ahead_behind(0, 1), Some("↓1".to_owned()));
        assert_eq!(format_ahead_behind(4, 1), Some("↑4 ↓1".to_owned()));
    }
}
