// @author kongweiguang

//! Crisp Winc-exact vector primitives rendered via `SlotWriter::canvas`.
//!
//! Keeps custom Winc rail glyphs, `RefMark` icons, djb2-colored author avatars,
//! 6x6 diffstat blocks, checkmarks, stars, and rail dividers strictly inside `git_log/**`
//! without touching shared `apps/kode/src/icons.rs`.

use kode_git::DiffstatBlock;
use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SlotWriter, StyleId};
use kpui::types::{Color, Point, Px, Rect, VectorCommand};

use super::winc_palette::WincLogPalette;

/// Reference kind glyph drawn at `9x9` inside soft-tinted ref badges and branch rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WincRefMark {
    Branch,
    Remote,
    Tag,
    Commit,
}

/// Exact rail icon shapes matching Winc's 3-group, 10-icon vertical utility rail.
#[allow(dead_code, reason = "Retained legacy rail glyph enum")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WincRailGlyph {
    Refresh,
    Fetch,
    CompareWorktree,
    CherryPick,
    Columns,
    BranchesToggle { active: bool },
    DetailsToggle { active: bool },
    LocateHead,
    ExpandAll,
    CollapseAll,
}

/// Sets a fixed logical `(width, height)` box on the most recently opened slot.
pub(crate) fn apply_fixed_size(writer: &mut SlotWriter, width: f32, height: f32) {
    if let Ok(ov) = LayoutOverride::new_checked(
        width,
        height,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
}

/// Sets a fixed logical width on the most recently opened slot.
pub(crate) fn apply_fixed_w(writer: &mut SlotWriter, width: f32) {
    if let Ok(ov) = LayoutOverride::new_checked(width, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W)
    {
        writer.set_layout_override(ov);
    }
}

/// Sets a fixed logical height on the most recently opened slot.
pub(crate) fn apply_fixed_h(writer: &mut SlotWriter, height: f32) {
    if let Ok(ov) = LayoutOverride::new_checked(0.0, height, 0.0, 0.0, LayoutOverrideFlags::FIXED_H)
    {
        writer.set_layout_override(ov);
    }
}

/// Emits a fixed-size vector canvas slot using the provided `VectorCommand` list.
pub(crate) fn emit_canvas(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    width: f32,
    height: f32,
    commands: Vec<VectorCommand>,
) {
    writer.canvas(node, style, commands);
    apply_fixed_size(writer, width, height);
}

fn pt(x: f32, y: f32) -> Point<Px> {
    Point::new(Px(x), Px(y))
}

fn line(x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: Color) -> VectorCommand {
    VectorCommand::Line {
        from: pt(x0, y0),
        to: pt(x1, y1),
        stroke_width: Px(width),
        color,
    }
}

fn poly(pts: &[(f32, f32)], width: f32, color: Color) -> VectorCommand {
    VectorCommand::StrokePolyline {
        points: pts.iter().map(|&(x, y)| pt(x, y)).collect(),
        stroke_width: Px(width),
        color,
    }
}

#[allow(dead_code, reason = "Retained vector helper")]
fn fill_rect(x: f32, y: f32, w: f32, h: f32, color: Color) -> VectorCommand {
    VectorCommand::FillRect {
        rect: Rect {
            origin: pt(x, y),
            size: kpui::types::Size::new(Px(w), Px(h)),
        },
        color,
    }
}

fn circle_ring(cx: f32, cy: f32, r: f32, stroke: f32, color: Color) -> VectorCommand {
    let steps = 16_usize;
    let mut pts: Vec<Point<Px>> = (0..steps)
        .map(|i| {
            let a = core::f32::consts::TAU * i as f32 / steps as f32;
            pt(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    if let Some(first) = pts.first().copied() {
        pts.push(first);
    }
    VectorCommand::StrokePolyline {
        points: pts,
        stroke_width: Px(stroke),
        color,
    }
}

/// Emits a `1px` horizontal divider inside the `34px` vertical rail (`SIZE - 10 = 14px` wide).
#[allow(dead_code, reason = "Retained legacy rail divider helper")]
pub(crate) fn emit_rail_divider(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    color: Color,
) {
    emit_canvas(
        writer,
        node,
        style,
        14.0,
        7.0,
        vec![fill_rect(0.0, 3.0, 14.0, 1.0, color)],
    );
}

/// Emits a crisp `16x16` rail icon matching Winc's exact glyph semantics.
#[allow(dead_code, reason = "Retained legacy rail glyph emitter")]
pub(crate) fn emit_rail_glyph(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    glyph: WincRailGlyph,
    color: Color,
) {
    let cmds = rail_glyph_commands(glyph, color);
    emit_canvas(writer, node, style, 16.0, 16.0, cmds);
}

#[allow(dead_code, reason = "Retained legacy rail glyph commands")]
fn rail_glyph_commands(glyph: WincRailGlyph, c: Color) -> Vec<VectorCommand> {
    let sw = 1.3;
    match glyph {
        WincRailGlyph::Refresh => {
            let mut pts = Vec::new();
            for i in 0..=11 {
                let a = -0.3 + core::f32::consts::TAU * 0.78 * (i as f32 / 11.0);
                pts.push((8.0 + 4.5 * a.cos(), 8.0 + 4.5 * a.sin()));
            }
            vec![
                poly(&pts, sw, c),
                poly(&[(10.2, 3.1), (12.6, 3.4), (12.2, 5.8)], sw, c),
            ]
        }
        WincRailGlyph::Fetch => vec![
            line(8.0, 2.5, 8.0, 10.2, sw, c),
            poly(&[(5.0, 7.6), (8.0, 10.6), (11.0, 7.6)], sw, c),
            poly(&[(3.0, 11.0), (3.0, 13.0), (13.0, 13.0), (13.0, 11.0)], sw, c),
        ],
        WincRailGlyph::CompareWorktree => vec![
            line(3.5, 5.5, 11.5, 5.5, sw, c),
            poly(&[(9.2, 3.2), (11.8, 5.5), (9.2, 7.8)], sw, c),
            line(12.5, 10.5, 4.5, 10.5, sw, c),
            poly(&[(6.8, 8.2), (4.2, 10.5), (6.8, 12.8)], sw, c),
        ],
        WincRailGlyph::CherryPick => vec![
            poly(&[(5.2, 9.6), (7.6, 4.2), (11.2, 9.6)], sw, c),
            line(7.6, 4.2, 10.0, 2.6, sw, c),
            circle_ring(5.0, 11.4, 2.0, sw, c),
            circle_ring(11.0, 11.4, 2.0, sw, c),
        ],
        WincRailGlyph::Columns => vec![
            VectorCommand::FillCircle { center: pt(4.0, 8.0), radius: Px(1.1), color: c },
            VectorCommand::FillCircle { center: pt(8.0, 8.0), radius: Px(1.1), color: c },
            VectorCommand::FillCircle { center: pt(12.0, 8.0), radius: Px(1.1), color: c },
        ],
        WincRailGlyph::BranchesToggle { active } => {
            let mut v = vec![
                poly(&[(2.5, 3.0), (13.5, 3.0), (13.5, 13.0), (2.5, 13.0), (2.5, 3.0)], sw, c),
                line(6.0, 3.0, 6.0, 13.0, sw, c),
            ];
            if active {
                v.push(fill_rect(3.0, 3.5, 2.7, 9.0, kpui::kit::with_alpha(c, 0.35)));
            }
            v
        }
        WincRailGlyph::DetailsToggle { active } => {
            let mut v = vec![
                poly(&[(2.5, 3.0), (13.5, 3.0), (13.5, 13.0), (2.5, 13.0), (2.5, 3.0)], sw, c),
                line(10.0, 3.0, 10.0, 13.0, sw, c),
            ];
            if active {
                v.push(fill_rect(10.3, 3.5, 2.7, 9.0, kpui::kit::with_alpha(c, 0.35)));
            }
            v
        }
        WincRailGlyph::LocateHead => vec![
            circle_ring(8.0, 8.0, 4.0, sw, c),
            line(8.0, 1.8, 8.0, 4.0, sw, c),
            line(8.0, 12.0, 8.0, 14.2, sw, c),
            line(1.8, 8.0, 4.0, 8.0, sw, c),
            line(12.0, 8.0, 14.2, 8.0, sw, c),
            VectorCommand::FillCircle { center: pt(8.0, 8.0), radius: Px(1.1), color: c },
        ],
        WincRailGlyph::ExpandAll => vec![
            poly(&[(4.5, 6.6), (8.0, 3.4), (11.5, 6.6)], sw, c),
            poly(&[(4.5, 9.4), (8.0, 12.6), (11.5, 9.4)], sw, c),
        ],
        WincRailGlyph::CollapseAll => vec![
            poly(&[(4.5, 3.6), (8.0, 6.8), (11.5, 3.6)], sw, c),
            poly(&[(4.5, 12.4), (8.0, 9.2), (11.5, 12.4)], sw, c),
        ],
    }
}

/// Emits Winc's `9x9` leading `RefMark` glyph for soft-tinted ref pills and branch rows.
pub(crate) fn emit_ref_mark(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    mark: WincRefMark,
    color: Color,
) {
    let sw = 1.05;
    let cmds = match mark {
        WincRefMark::Branch => vec![
            circle_ring(2.2, 2.0, 1.15, sw, color),
            circle_ring(2.2, 7.0, 1.15, sw, color),
            circle_ring(6.8, 2.6, 1.15, sw, color),
            line(2.2, 3.1, 2.2, 5.9, sw, color),
            poly(&[(6.8, 3.8), (6.8, 5.0), (5.5, 5.6), (2.3, 5.6)], sw, color),
        ],
        WincRefMark::Remote => vec![
            poly(
                &[(1.6, 6.5), (7.4, 6.5), (7.9, 5.5), (7.1, 4.3), (5.9, 4.2), (5.0, 2.6), (3.4, 2.8), (2.8, 4.2), (1.4, 4.6), (1.0, 5.6), (1.6, 6.5)],
                sw,
                color,
            ),
        ],
        WincRefMark::Tag => vec![
            poly(&[(1.5, 4.8), (4.8, 1.5), (7.7, 1.5), (7.7, 4.4), (4.4, 7.7), (1.5, 4.8)], sw, color),
            VectorCommand::FillCircle { center: pt(6.0, 3.2), radius: Px(0.75), color },
        ],
        WincRefMark::Commit => vec![
            circle_ring(4.5, 4.5, 2.2, sw, color),
            line(0.5, 4.5, 2.3, 4.5, sw, color),
            line(6.7, 4.5, 8.5, 4.5, sw, color),
        ],
    };
    emit_canvas(writer, node, style, 9.0, 9.0, cmds);
}

/// Emits Winc's `9x9` accent checkmark for the currently checked-out branch.
#[allow(dead_code, reason = "Retained checkmark primitive")]
pub(crate) fn emit_check_mark(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    color: Color,
) {
    emit_canvas(
        writer,
        node,
        style,
        10.0,
        10.0,
        vec![poly(&[(1.5, 5.2), (4.0, 7.8), (8.6, 2.4)], 1.4, color)],
    );
}

/// Emits Winc's favorite star (`11x11`, filled amber when starred).
pub(crate) fn emit_star_mark(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    filled: bool,
    color: Color,
) {
    let mut pts = Vec::with_capacity(11);
    for i in 0..10 {
        let r = if i % 2 == 0 { 4.8 } else { 2.0 };
        let a = -core::f32::consts::FRAC_PI_2 + core::f32::consts::TAU * (i as f32 / 10.0);
        pts.push(pt(5.5 + r * a.cos(), 5.8 + r * a.sin()));
    }
    let cmds = if filled {
        vec![VectorCommand::FillPolygon { points: pts, color }]
    } else {
        if let Some(first) = pts.first().copied() {
            pts.push(first);
        }
        vec![VectorCommand::StrokePolyline {
            points: pts,
            stroke_width: Px(1.0),
            color,
        }]
    };
    emit_canvas(writer, node, style, 11.0, 11.0, cmds);
}

/// Emits Winc's `5` `6x6 r=1.5` diffstat blocks with `1px` gaps (`34x6` logical pixels).
#[allow(dead_code, reason = "Retained diffstat blocks primitive")]
pub(crate) fn emit_winc_diffstat_blocks(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    bars: [DiffstatBlock; 5],
    palette: &WincLogPalette,
) {
    let mut cmds = Vec::with_capacity(5);
    for (idx, block) in bars.iter().enumerate() {
        let color = match block {
            DiffstatBlock::Added => palette.added,
            DiffstatBlock::Deleted => palette.deleted,
            DiffstatBlock::Empty => palette.separator,
        };
        let x = idx as f32 * 7.0;
        // Rounded 6x6 octagon approximates r=1.5 cleanly without needing a shader quad per block.
        let pts = vec![
            pt(x + 1.5, 0.0),
            pt(x + 4.5, 0.0),
            pt(x + 6.0, 1.5),
            pt(x + 6.0, 4.5),
            pt(x + 4.5, 6.0),
            pt(x + 1.5, 6.0),
            pt(x, 4.5),
            pt(x, 1.5),
        ];
        cmds.push(VectorCommand::FillPolygon { points: pts, color });
    }
    emit_canvas(writer, node, style, 34.0, 6.0, cmds);
}

/// Emits Winc's `14x14` (`r=7`) djb2 email-colored author avatar with crisp monogram glyph.
#[allow(dead_code, reason = "Retained author avatar primitive")]
pub(crate) fn emit_author_avatar(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    author: &str,
    email: &str,
    palette: &WincLogPalette,
) {
    let (fill, ink) = palette.avatar_colors(email);
    let mut cmds = vec![VectorCommand::FillCircle {
        center: pt(7.0, 7.0),
        radius: Px(7.0),
        color: fill,
    }];
    if let Some(ch) = author.chars().next() {
        append_avatar_initial(ch.to_ascii_uppercase(), ink, &mut cmds);
    }
    emit_canvas(writer, node, style, 14.0, 14.0, cmds);
}

/// Renders compact stroke monograms inside the `14x14` author avatar circle.
#[allow(dead_code, reason = "Retained author avatar monogram helper")]
fn append_avatar_initial(ch: char, ink: Color, out: &mut Vec<VectorCommand>) {
    let strokes: &[&[(f32, f32)]] = match ch {
        'A' => &[&[(4.7, 9.8), (7.0, 4.2), (9.3, 9.8)], &[(5.5, 7.8), (8.5, 7.8)]],
        'B' => &[&[(5.0, 9.8), (5.0, 4.2), (7.8, 4.2), (8.6, 5.1), (7.8, 6.8), (5.0, 6.8)], &[(7.8, 6.8), (8.9, 7.9), (7.9, 9.8), (5.0, 9.8)]],
        'C' => &[&[(9.0, 5.1), (7.9, 4.2), (6.0, 4.2), (4.9, 5.5), (4.9, 8.5), (6.0, 9.8), (7.9, 9.8), (9.0, 8.9)]],
        'D' => &[&[(4.9, 9.8), (4.9, 4.2), (7.3, 4.2), (8.9, 5.6), (8.9, 8.4), (7.3, 9.8), (4.9, 9.8)]],
        'E' => &[&[(8.8, 4.2), (5.0, 4.2), (5.0, 9.8), (8.8, 9.8)], &[(5.0, 7.0), (8.0, 7.0)]],
        'F' => &[&[(8.8, 4.2), (5.0, 4.2), (5.0, 9.8)], &[(5.0, 7.0), (8.0, 7.0)]],
        'G' => &[&[(9.0, 5.1), (7.9, 4.2), (6.0, 4.2), (4.9, 5.5), (4.9, 8.5), (6.0, 9.8), (8.1, 9.8), (9.0, 8.8), (9.0, 7.2), (7.2, 7.2)]],
        'H' => &[&[(5.0, 4.2), (5.0, 9.8)], &[(9.0, 4.2), (9.0, 9.8)], &[(5.0, 7.0), (9.0, 7.0)]],
        'I' => &[&[(5.8, 4.2), (8.2, 4.2)], &[(7.0, 4.2), (7.0, 9.8)], &[(5.8, 9.8), (8.2, 9.8)]],
        'J' => &[&[(8.5, 4.2), (8.5, 8.5), (7.4, 9.8), (5.8, 9.8), (4.9, 8.8)]],
        'K' => &[&[(5.0, 4.2), (5.0, 9.8)], &[(9.0, 4.2), (5.2, 7.2), (9.1, 9.8)]],
        'L' => &[&[(5.2, 4.2), (5.2, 9.8), (9.0, 9.8)]],
        'M' => &[&[(4.5, 9.8), (4.5, 4.2), (7.0, 7.5), (9.5, 4.2), (9.5, 9.8)]],
        'N' => &[&[(4.9, 9.8), (4.9, 4.2), (9.1, 9.8), (9.1, 4.2)]],
        'O' | '0' => &[&[(6.0, 4.2), (8.0, 4.2), (9.1, 5.6), (9.1, 8.4), (8.0, 9.8), (6.0, 9.8), (4.9, 8.4), (4.9, 5.6), (6.0, 4.2)]],
        'P' => &[&[(5.0, 9.8), (5.0, 4.2), (8.0, 4.2), (9.0, 5.4), (8.0, 7.0), (5.0, 7.0)]],
        'R' => &[&[(5.0, 9.8), (5.0, 4.2), (8.0, 4.2), (9.0, 5.4), (8.0, 6.9), (5.0, 6.9)], &[(7.2, 6.9), (9.0, 9.8)]],
        'S' => &[&[(8.8, 5.0), (7.8, 4.2), (5.9, 4.2), (5.0, 5.2), (5.8, 6.6), (8.2, 7.4), (9.0, 8.6), (8.0, 9.8), (5.9, 9.8), (4.9, 8.9)]],
        'T' => &[&[(4.6, 4.2), (9.4, 4.2)], &[(7.0, 4.2), (7.0, 9.8)]],
        'U' => &[&[(5.0, 4.2), (5.0, 8.4), (6.1, 9.8), (7.9, 9.8), (9.0, 8.4), (9.0, 4.2)]],
        'V' => &[&[(4.7, 4.2), (7.0, 9.8), (9.3, 4.2)]],
        'W' => &[&[(4.2, 4.2), (5.4, 9.8), (7.0, 6.5), (8.6, 9.8), (9.8, 4.2)]],
        'X' => &[&[(4.9, 4.2), (9.1, 9.8)], &[(9.1, 4.2), (4.9, 9.8)]],
        'Y' => &[&[(4.7, 4.2), (7.0, 7.0), (9.3, 4.2)], &[(7.0, 7.0), (7.0, 9.8)]],
        'Z' => &[&[(4.9, 4.2), (9.1, 4.2), (4.9, 9.8), (9.1, 9.8)]],
        _ => {
            out.push(VectorCommand::FillCircle {
                center: pt(7.0, 7.0),
                radius: Px(1.8),
                color: ink,
            });
            return;
        }
    };
    for segment in strokes {
        out.push(poly(segment, 1.05, ink));
    }
}
