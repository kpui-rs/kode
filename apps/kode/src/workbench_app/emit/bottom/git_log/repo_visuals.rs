// @author kongweiguang

//! Shared vector visual primitives for the 1:1 3-pane bottom Git Log rework.
//!
//! Provides deterministic `12x12` rounded repository color squares, `3px` commit-row repo stripes,
//! amber tag/branch glyphs, and compact `14x14` toolbar/rail vector icons.

use kpui::prelude::{NodeKey, SlotWriter, StyleId};
use kpui::types::{Color, Point, Px, Rect, Size, VectorCommand};

use super::graph_icons::emit_canvas;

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

fn fill_rect(x: f32, y: f32, w: f32, h: f32, color: Color) -> VectorCommand {
    VectorCommand::FillRect {
        rect: Rect {
            origin: pt(x, y),
            size: Size::new(Px(w), Px(h)),
        },
        color,
    }
}

fn circle_ring(cx: f32, cy: f32, r: f32, stroke: f32, color: Color) -> VectorCommand {
    let steps = 14_usize;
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

/// Emits a rounded `size x size` repository color square (typically `12x12` with `r=2.5`).
pub(super) fn emit_repo_square(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    size: f32,
    color: Color,
) {
    let r = (size * 0.22).clamp(1.5, 3.0);
    let pts = vec![
        pt(r, 0.0),
        pt(size - r, 0.0),
        pt(size, r),
        pt(size, size - r),
        pt(size - r, size),
        pt(r, size),
        pt(0.0, size - r),
        pt(0.0, r),
    ];
    emit_canvas(
        writer,
        node,
        style,
        size,
        size,
        vec![VectorCommand::FillPolygon { points: pts, color }],
    );
}

/// Emits the leftmost `3px` vertical repository color stripe (`height: 22px` commit row).
pub(super) fn emit_repo_stripe(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    height: f32,
    color: Color,
) {
    emit_canvas(
        writer,
        node,
        style,
        3.0,
        height,
        vec![fill_rect(0.0, 0.0, 3.0, height, color)],
    );
}

/// Emits a crisp `11x11` filled amber tag glyph for local branches, `HEAD`, and tags.
pub(super) fn emit_filled_tag(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    color: Color,
    cutout_bg: Color,
) {
    let pts = vec![
        pt(1.2, 5.5),
        pt(5.2, 1.5),
        pt(9.8, 1.5),
        pt(9.8, 6.1),
        pt(5.8, 10.1),
    ];
    let cmds = vec![
        VectorCommand::FillPolygon { points: pts, color },
        VectorCommand::FillCircle {
            center: pt(7.5, 3.8),
            radius: Px(1.0),
            color: cutout_bg,
        },
    ];
    emit_canvas(writer, node, style, 11.0, 11.0, cmds);
}

/// Compact `14x14` glyphs used by the 28px vertical rail and 26px/28px toolbars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CompactGlyph {
    CollapseLeft,
    Plus,
    Fetch,
    Trash,
    Compare,
    Search,
    GroupByRepo { active: bool },
    Favorites,
    Locate,
    Settings,
    ExpandCollapse,
    ShowDiff,
    GroupByDir { active: bool },
    SortArrows,
    Refresh,
    CherryPick,
}

/// Emits a compact `14x14` vector icon scaled to fit dense `24x24` rail and toolbar buttons.
pub(super) fn emit_compact_glyph(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    glyph: CompactGlyph,
    color: Color,
) {
    emit_canvas(writer, node, style, 14.0, 14.0, compact_glyph_cmds(glyph, color));
}

fn compact_glyph_cmds(glyph: CompactGlyph, c: Color) -> Vec<VectorCommand> {
    let sw = 1.25;
    match glyph {
        CompactGlyph::CollapseLeft => vec![poly(&[(9.2, 2.8), (4.8, 7.0), (9.2, 11.2)], sw, c)],
        CompactGlyph::Plus => vec![line(7.0, 2.4, 7.0, 11.6, sw, c), line(2.4, 7.0, 11.6, 7.0, sw, c)],
        CompactGlyph::Fetch => vec![
            line(10.5, 3.2, 4.2, 9.5, sw, c),
            poly(&[(4.0, 5.2), (4.0, 9.8), (8.6, 9.8)], sw, c),
            line(2.5, 11.8, 11.5, 11.8, sw, c),
        ],
        CompactGlyph::Trash => vec![
            line(2.5, 3.8, 11.5, 3.8, sw, c),
            poly(&[(5.0, 3.8), (5.5, 2.0), (8.5, 2.0), (9.0, 3.8)], sw, c),
            poly(&[(3.6, 3.8), (4.2, 11.8), (9.8, 11.8), (10.4, 3.8)], sw, c),
            line(6.0, 6.0, 6.0, 9.8, sw, c),
            line(8.0, 6.0, 8.0, 9.8, sw, c),
        ],
        CompactGlyph::Compare => vec![
            line(2.8, 4.8, 10.2, 4.8, sw, c),
            poly(&[(8.0, 2.8), (10.4, 4.8), (8.0, 6.8)], sw, c),
            line(11.2, 9.2, 3.8, 9.2, sw, c),
            poly(&[(6.0, 7.2), (3.6, 9.2), (6.0, 11.2)], sw, c),
        ],
        CompactGlyph::Search => vec![
            circle_ring(6.0, 6.0, 3.4, sw, c),
            line(8.6, 8.6, 11.8, 11.8, sw, c),
        ],
        CompactGlyph::GroupByRepo { active } => {
            let mut v = vec![
                poly(&[(2.0, 2.4), (12.0, 2.4), (12.0, 11.6), (2.0, 11.6), (2.0, 2.4)], sw, c),
                line(5.8, 2.4, 5.8, 11.6, sw, c),
            ];
            if active {
                v.push(fill_rect(2.4, 2.8, 3.2, 8.4, kpui::kit::with_alpha(c, 0.35)));
            }
            v
        }
        other => compact_extra_glyph_cmds(other, sw, c),
    }
}

fn compact_extra_glyph_cmds(glyph: CompactGlyph, sw: f32, c: Color) -> Vec<VectorCommand> {
    match glyph {
        CompactGlyph::Favorites => {
            let mut pts = Vec::with_capacity(11);
            for i in 0..10 {
                let r = if i % 2 == 0 { 5.0 } else { 2.2 };
                let a = -core::f32::consts::FRAC_PI_2 + core::f32::consts::TAU * (i as f32 / 10.0);
                pts.push(pt(7.0 + r * a.cos(), 7.2 + r * a.sin()));
            }
            if let Some(first) = pts.first().copied() {
                pts.push(first);
            }
            vec![VectorCommand::StrokePolyline { points: pts, stroke_width: Px(1.1), color: c }]
        }
        CompactGlyph::Locate => vec![
            circle_ring(7.0, 7.0, 3.6, sw, c),
            line(7.0, 1.4, 7.0, 3.4, sw, c),
            line(7.0, 10.6, 7.0, 12.6, sw, c),
            line(1.4, 7.0, 3.4, 7.0, sw, c),
            line(10.6, 7.0, 12.6, 7.0, sw, c),
            VectorCommand::FillCircle { center: pt(7.0, 7.0), radius: Px(1.0), color: c },
        ],
        CompactGlyph::Settings => vec![
            circle_ring(7.0, 7.0, 3.0, sw, c),
            circle_ring(7.0, 7.0, 1.1, sw, c),
            line(7.0, 1.8, 7.0, 3.4, sw, c),
            line(7.0, 10.6, 7.0, 12.2, sw, c),
            line(1.8, 7.0, 3.4, 7.0, sw, c),
            line(10.6, 7.0, 12.2, 7.0, sw, c),
        ],
        CompactGlyph::ExpandCollapse => vec![
            poly(&[(4.0, 5.6), (7.0, 2.6), (10.0, 5.6)], sw, c),
            poly(&[(4.0, 8.4), (7.0, 11.4), (10.0, 8.4)], sw, c),
        ],
        CompactGlyph::ShowDiff => vec![
            poly(&[(1.6, 7.0), (4.2, 3.8), (9.8, 3.8), (12.4, 7.0), (9.8, 10.2), (4.2, 10.2), (1.6, 7.0)], sw, c),
            circle_ring(7.0, 7.0, 1.7, sw, c),
        ],
        CompactGlyph::GroupByDir { active } => {
            let mut v = vec![
                poly(&[(2.0, 3.0), (5.4, 3.0), (6.6, 4.4), (12.0, 4.4), (12.0, 11.0), (2.0, 11.0), (2.0, 3.0)], sw, c),
            ];
            if active {
                v.push(fill_rect(3.2, 5.8, 7.6, 4.2, kpui::kit::with_alpha(c, 0.28)));
            }
            v
        }
        CompactGlyph::SortArrows => vec![
            line(4.4, 2.6, 4.4, 11.2, sw, c),
            poly(&[(2.5, 9.0), (4.4, 11.2), (6.3, 9.0)], sw, c),
            line(9.6, 11.4, 9.6, 2.8, sw, c),
            poly(&[(7.7, 5.0), (9.6, 2.8), (11.5, 5.0)], sw, c),
        ],
        CompactGlyph::Refresh => {
            let mut pts = Vec::new();
            for i in 0..=11 {
                let a = -0.3 + core::f32::consts::TAU * 0.78 * (i as f32 / 11.0);
                pts.push((7.0 + 4.0 * a.cos(), 7.0 + 4.0 * a.sin()));
            }
            vec![
                poly(&pts, sw, c),
                poly(&[(9.2, 2.8), (11.4, 3.1), (11.0, 5.2)], sw, c),
            ]
        }
        CompactGlyph::CherryPick => vec![
            poly(&[(4.4, 8.6), (6.6, 3.6), (9.8, 8.6)], sw, c),
            line(6.6, 3.6, 8.8, 2.2, sw, c),
            circle_ring(4.2, 10.2, 1.7, sw, c),
            circle_ring(9.6, 10.2, 1.7, sw, c),
        ],
        _ => Vec::new(),
    }
}
