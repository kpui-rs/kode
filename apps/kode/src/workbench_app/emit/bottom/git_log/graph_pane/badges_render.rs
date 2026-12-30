// @author kongweiguang
#![deny(unsafe_code)]

//! Vector pill backdrop, stash mark, chip strip, and `+N` overflow popover emission.

use std::f32::consts::FRAC_PI_2;

use kode_core::i18n::ArgValue;
use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};
use kpui::types::{Color, Point, Px, VectorCommand};

use super::super::super::super::super::common::RenderContext;
use super::super::super::graph_lanes_ui::truncate_width;
use super::super::super::graph_icons::{GraphRefMark, apply_fixed_size, apply_fixed_w, emit_canvas, emit_ref_mark};
use super::super::super::graph_palette::GraphLogPalette;
use super::{
    PILL_GAP_PX, PILL_HEIGHT_PX, PILL_RADIUS_PX, RefChipShape, RefChipSpec, RefChipStyle,
    RefChipVisual, STASH_COLOR_DARK, STASH_COLOR_LIGHT, chip_style, is_stash_decoration,
    measure_chip_width_for_shape,
};
use crate::workbench_app::i18n::tr_args;

/// Maps a ref chip visual role to its registered pill container style (hollow remote uses `fit_row`).
fn container_style_for(
    styles: &crate::workbench_app::chrome::layout::GitDiffStyles,
    fit_row: kpui::prelude::StyleId,
    visual: RefChipVisual,
) -> kpui::prelude::StyleId {
    // Shared `log_ref_pill_remote` carries an opaque fill; remote chips intentionally render on
    // transparent `fit_row` with a hollow 1px vector outline so local vs remote read apart cleanly.
    let _opaque_remote = styles.log_ref_pill_remote;
    match visual {
        RefChipVisual::Head => styles.log_ref_pill_head,
        RefChipVisual::Local | RefChipVisual::LocalRemotePair | RefChipVisual::Stash => {
            styles.log_ref_pill_local
        }
        RefChipVisual::Remote => fit_row,
        RefChipVisual::Tag => styles.log_ref_pill_tag,
        RefChipVisual::Overflow => styles.log_ref_pill_overflow,
    }
}

/// Emits filled local/HEAD/tag/stash pills, hollow outlined remote pills, and `+N` overflow chips.
pub(in crate::workbench_app::emit::bottom::git_log::graph_pane) fn emit_ref_chips(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    chips: &[RefChipSpec],
    palette: &GraphLogPalette,
    node: NodeKey,
) {
    let git_styles = &context.styles.shell.git_diff;
    let fit_row = context.styles.shell.frame.fit_row;
    writer.container(node, fit_row, |writer| {
        for (index, chip) in chips.iter().enumerate() {
            if index > 0 {
                let gap = node.child(200 + index as u64);
                writer.begin_container(gap, fit_row);
                apply_fixed_w(writer, PILL_GAP_PX);
                writer.end();
            }
            let shown = truncate_width(&chip.label, 20);
            let has_mark = chip.visual != RefChipVisual::Overflow;
            // Hollow remote pills include +6px horizontal padding so the trailing glyph clears the 1px stroke.
            let pill_w = measure_chip_width_for_shape(&shown, has_mark, chip.shape);
            let style = chip_style(chip.visual, palette.is_dark, palette);
            let fg_style = match chip.visual {
                RefChipVisual::Head
                | RefChipVisual::Local
                | RefChipVisual::LocalRemotePair
                | RefChipVisual::Tag
                | RefChipVisual::Stash => context.styles.text.body,
                RefChipVisual::Remote | RefChipVisual::Overflow => context.styles.text.muted,
            };
            let is_hollow = chip.shape == RefChipShape::Hollow;
            let pill_style = container_style_for(git_styles, fit_row, chip.visual);
            let pill = node.child(index as u64 + 1);
            writer.begin_container(pill, pill_style);
            if is_hollow {
                apply_fixed_size(writer, pill_w, PILL_HEIGHT_PX);
            }
            writer.a11y(
                if chip.visual == RefChipVisual::Overflow {
                    SemanticRole::Button
                } else {
                    SemanticRole::ListItem
                },
                &chip.a11y_label,
            );
            if is_hollow {
                emit_pill_backdrop(writer, pill.child(1), fit_row, pill_w, PILL_HEIGHT_PX, 0.0, style);
                // `fit_row` adds a 4px flex gap between in-flow children, so a 1px spacer produces
                // the same 5px leading padding as filled pills without an extra icon gap node.
                let pad_l = pill.child(2);
                writer.begin_container(pad_l, fit_row);
                apply_fixed_w(writer, 1.0);
                writer.end();
            } else if matches!(chip.visual, RefChipVisual::Tag | RefChipVisual::Stash) {
                // Counter the container's 5px left padding so the tint covers the full pill box.
                emit_pill_backdrop(writer, pill.child(1), fit_row, pill_w, PILL_HEIGHT_PX, -5.0, style);
            }
            if has_mark {
                emit_chip_mark(writer, pill.child(3), fit_row, chip, style.mark_ink);
            }
            writer.text_styled(pill.child(5), fg_style, &shown);
            writer.end();
        }
    });
}

fn emit_chip_mark(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: kpui::prelude::StyleId,
    chip: &RefChipSpec,
    ink: Color,
) {
    match chip.visual {
        RefChipVisual::Stash => emit_stash_mark(writer, node, style, ink),
        RefChipVisual::Head => {
            let mark = if chip.label == "HEAD" {
                GraphRefMark::Commit
            } else {
                GraphRefMark::Branch
            };
            emit_ref_mark(writer, node, style, mark, ink);
        }
        RefChipVisual::Local | RefChipVisual::LocalRemotePair => {
            emit_ref_mark(writer, node, style, GraphRefMark::Branch, ink);
        }
        RefChipVisual::Remote => emit_ref_mark(writer, node, style, GraphRefMark::Remote, ink),
        RefChipVisual::Tag => emit_ref_mark(writer, node, style, GraphRefMark::Tag, ink),
        RefChipVisual::Overflow => {}
    }
}

/// Draws a crisp `9x9` stash shelf icon distinguishing stashes from branches and tags.
pub(super) fn emit_stash_mark(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: kpui::prelude::StyleId,
    color: Color,
) {
    let pt = |x: f32, y: f32| Point::new(Px(x), Px(y));
    let sw = Px(1.05);
    let cmds = vec![
        VectorCommand::StrokePolyline {
            points: vec![pt(1.5, 5.0), pt(1.5, 7.6), pt(7.5, 7.6), pt(7.5, 5.0)],
            stroke_width: sw,
            color,
        },
        VectorCommand::Line {
            from: pt(4.5, 1.4),
            to: pt(4.5, 5.8),
            stroke_width: sw,
            color,
        },
        VectorCommand::StrokePolyline {
            points: vec![pt(2.6, 4.0), pt(4.5, 5.9), pt(6.4, 4.0)],
            stroke_width: sw,
            color,
        },
    ];
    emit_canvas(writer, node, style, 9.0, 9.0, cmds);
}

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

fn emit_pill_backdrop(
    writer: &mut SlotWriter,
    node: NodeKey,
    style_id: kpui::prelude::StyleId,
    width: f32,
    height: f32,
    offset_x: f32,
    chip_style: RefChipStyle,
) {
    let inset = 0.5;
    let mut pts = rounded_rect_points(
        inset,
        inset,
        (width - 1.0).max(2.0),
        (height - 1.0).max(2.0),
        PILL_RADIUS_PX,
    );
    let mut cmds = Vec::with_capacity(2);
    if let Some(fill) = chip_style.fill {
        cmds.push(VectorCommand::FillPolygon {
            points: pts.clone(),
            color: fill,
        });
    }
    if let Some(first) = pts.first().copied() {
        pts.push(first);
    }
    cmds.push(VectorCommand::StrokePolyline {
        points: pts,
        stroke_width: Px(1.0),
        color: chip_style.border,
    });
    writer.canvas(node, style_id, cmds);
    if let Ok(sized) = LayoutOverride::new_checked(
        width,
        height,
        offset_x,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H | LayoutOverrideFlags::LOCAL_OFFSET,
    ) {
        writer.set_layout_override(sized);
    }
}

/// Emits the overflow `+N` refs popover list with typed `RefMark` and stash icons.
pub(in crate::workbench_app::emit::bottom::git_log::graph_pane) fn emit_overflow_ref_popover(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    refs: &[String],
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let is_dark = matches!(
        context.shell.theme,
        crate::workbench_app::theme::UiTheme::Dark
    );
    let palette = GraphLogPalette::from_theme(context.shell.theme.colors(), is_dark);
    writer.container(node, styles.log_options_bar, |writer| {
        let heading = tr_args(
            "git-log-all-refs",
            &[("count", ArgValue::Int(refs.len() as i64))],
        );
        writer.text_styled(node.child(1), context.styles.text.dim, &heading);
        for (idx, r) in refs.iter().enumerate() {
            let row = node.child(10 + idx as u64);
            writer.container(row, context.styles.shell.frame.fit_row, |writer| {
                if is_stash_decoration(r) {
                    let stash_ink = if is_dark {
                        STASH_COLOR_DARK
                    } else {
                        STASH_COLOR_LIGHT
                    };
                    emit_stash_mark(
                        writer,
                        row.child(1),
                        context.styles.shell.frame.fit_row,
                        stash_ink,
                    );
                } else {
                    let mark = if r.starts_with("tag:") {
                        GraphRefMark::Tag
                    } else if r.contains('/') {
                        GraphRefMark::Remote
                    } else {
                        GraphRefMark::Branch
                    };
                    emit_ref_mark(
                        writer,
                        row.child(1),
                        context.styles.shell.frame.fit_row,
                        mark,
                        palette.text_muted,
                    );
                }
                writer.text_styled(row.child(2), context.styles.text.body, r);
            });
        }
    });
}
