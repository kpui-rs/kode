// @author kongweiguang
#![deny(unsafe_code)]

//! Vector checkbox, rollback arrow, fixed icon, and path helpers for the Commit panel.

use std::f32::consts::FRAC_PI_2;

use kode_git::{ChangeTreeEntry, StageCheckState};
use kpui::base::CheckboxState;
use kpui::kit::checkbox_state_a11y_value;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter, StyleId};
use kpui::types::{Color, LayoutOverride, LayoutOverrideFlags, Point, Px, VectorCommand};

use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::{RenderContext, icon_button_a11y};
use crate::workbench_app::shell_state::CommitGroup;
use crate::workbench_app::theme::ThemeColors;

/// Visual checkbox edge size matching IDEA's `14x14` rounded-square checkbox.
pub(crate) const CHECKBOX_SIZE_PX: f32 = 14.0;
/// Click hit-target wrapper around the `14x14` vector checkbox.
pub(crate) const CHECKBOX_HIT_PX: f32 = 18.0;
/// Uniform `16x16` icon slot size for tree rows and toolbar buttons.
pub(crate) const FIXED_ICON_PX: f32 = 16.0;
/// Uniform `12x12` disclosure chevron slot next to the Group By icon.
pub(crate) const MINI_CHEVRON_PX: f32 = 12.0;
/// Corner radius for the `14x14` vector checkbox.
const CHECKBOX_RADIUS_PX: f32 = 2.5;
/// Stroke weight matching `KodeIcon` chrome paths (`1.3 px`).
const ICON_STROKE_PX: f32 = 1.3;

/// Aggregated tri-state and count for a Commit root bucket (`Changes` or `Unversioned Files`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BucketSummary {
    pub(crate) total: usize,
    pub(crate) state: StageCheckState,
}

impl BucketSummary {
    /// Summarizes a slice of entries into an exact Git index tri-state without mutating state.
    #[must_use]
    pub(crate) fn from_entries(entries: &[&ChangeTreeEntry]) -> Self {
        let mut staged = 0_usize;
        let mut unstaged = 0_usize;
        let mut partial = 0_usize;
        let mut conflict = 0_usize;
        for entry in entries {
            match entry.stage_state() {
                StageCheckState::FullyStaged => staged += 1,
                StageCheckState::Unstaged => unstaged += 1,
                StageCheckState::PartiallyStaged => partial += 1,
                StageCheckState::Conflict => conflict += 1,
                _ => unstaged += 1,
            }
        }
        let state = if conflict > 0 {
            StageCheckState::Conflict
        } else if staged > 0 && unstaged == 0 && partial == 0 {
            StageCheckState::FullyStaged
        } else if staged == 0 && partial == 0 {
            StageCheckState::Unstaged
        } else {
            StageCheckState::PartiallyStaged
        };
        Self {
            total: entries.len(),
            state,
        }
    }
}

/// Splits a forward-slash relative path into `(parent_dir, file_name)`.
#[must_use]
pub(crate) fn split_parent_and_name(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some((parent, name)) if !name.is_empty() => (parent, name),
        _ => ("", path),
    }
}

/// Builds a closed rounded-rectangle polyline for smooth vector checkboxes.
fn rounded_rect_points(x: f32, y: f32, w: f32, h: f32, r: f32, close: bool) -> Vec<Point<Px>> {
    let radius = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let corners = [
        (x + w - radius, y + radius, -FRAC_PI_2),
        (x + w - radius, y + h - radius, 0.0),
        (x + radius, y + h - radius, FRAC_PI_2),
        (x + radius, y + radius, FRAC_PI_2 * 2.0),
    ];
    let steps = 3_usize;
    let mut pts = Vec::with_capacity(corners.len() * (steps + 1) + usize::from(close));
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
    if close && let Some(&first) = pts.first() {
        pts.push(first);
    }
    pts
}

/// Computes the unchecked checkbox border color with reliable contrast in Dark and Light themes.
#[must_use]
pub(crate) fn checkbox_border_color(colors: ThemeColors) -> Color {
    kpui::kit::mix(colors.text_muted, colors.input_border, 0.55)
}

/// Generates crisp `14x14` vector checkbox primitives for any `StageCheckState`.
///
/// Uses live `ThemeColors` so checked, indeterminate, unchecked, and conflict states stay
/// sharply distinguishable in both Dark and Light themes without Unicode box glyphs.
/// Unchecked borders emit an even-odd hollow rounded-rectangle `FillPolygon` so all four
/// sides lower to axis-aligned spans and never lose their bottom edge on rotated quad paths.
#[must_use]
pub(crate) fn checkbox_commands(state: StageCheckState, colors: ThemeColors) -> Vec<VectorCommand> {
    let fill_pts = rounded_rect_points(0.5, 0.5, 13.0, 13.0, CHECKBOX_RADIUS_PX, false);
    match state {
        StageCheckState::FullyStaged => vec![
            VectorCommand::FillPolygon {
                points: fill_pts,
                color: colors.accent_fill,
            },
            VectorCommand::StrokePolyline {
                points: vec![
                    Point::new(Px(3.3), Px(7.1)),
                    Point::new(Px(5.9), Px(9.8)),
                    Point::new(Px(10.8), Px(4.4)),
                ],
                stroke_width: Px(1.7),
                color: Color::WHITE,
            },
        ],
        StageCheckState::PartiallyStaged => vec![
            VectorCommand::FillPolygon {
                points: fill_pts,
                color: colors.accent_fill,
            },
            VectorCommand::Line {
                from: Point::new(Px(3.5), Px(7.0)),
                to: Point::new(Px(10.5), Px(7.0)),
                stroke_width: Px(1.7),
                color: Color::WHITE,
            },
        ],
        StageCheckState::Conflict => vec![
            VectorCommand::FillPolygon {
                points: fill_pts,
                color: colors.err,
            },
            VectorCommand::Line {
                from: Point::new(Px(7.0), Px(3.2)),
                to: Point::new(Px(7.0), Px(8.2)),
                stroke_width: Px(1.7),
                color: Color::WHITE,
            },
            VectorCommand::FillCircle {
                center: Point::new(Px(7.0), Px(10.6)),
                radius: Px(1.0),
                color: Color::WHITE,
            },
        ],
        _ => {
            let stroke = 1.25_f32;
            let outer = rounded_rect_points(1.0, 1.0, 12.0, 12.0, CHECKBOX_RADIUS_PX, true);
            let inner = rounded_rect_points(
                1.0 + stroke,
                1.0 + stroke,
                12.0 - stroke * 2.0,
                12.0 - stroke * 2.0,
                (CHECKBOX_RADIUS_PX - stroke * 0.7).max(0.8),
                true,
            );
            let mut ring = Vec::with_capacity(outer.len() + inner.len());
            ring.extend(outer);
            ring.extend(inner.into_iter().rev());
            vec![VectorCommand::FillPolygon {
                points: ring,
                color: checkbox_border_color(colors),
            }]
        }
    }
}

/// Generates a crisp `16x16` IDEA-style U-turn rollback arrow matching `KodeIcon` stroke weight.
#[must_use]
pub(crate) fn rollback_icon_commands(color: Color) -> Vec<VectorCommand> {
    vec![
        VectorCommand::StrokePolyline {
            points: vec![
                Point::new(Px(5.5), Px(3.2)),
                Point::new(Px(2.8), Px(6.0)),
                Point::new(Px(5.5), Px(8.8)),
            ],
            stroke_width: Px(ICON_STROKE_PX),
            color,
        },
        VectorCommand::StrokePolyline {
            points: vec![
                Point::new(Px(3.2), Px(6.0)),
                Point::new(Px(9.8), Px(6.0)),
                Point::new(Px(11.8), Px(6.6)),
                Point::new(Px(12.8), Px(8.4)),
                Point::new(Px(12.4), Px(10.6)),
                Point::new(Px(10.6), Px(12.0)),
                Point::new(Px(5.4), Px(12.0)),
            ],
            stroke_width: Px(ICON_STROKE_PX),
            color,
        },
    ]
}

/// Emits a fixed-size clickable `14x14` vector checkbox wrapped inside an `18x18` hit target.
pub(crate) fn emit_checkbox(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: StageCheckState,
    action: Option<BoundAction>,
    a11y_label: &str,
) {
    let colors = context.shell.theme.colors();
    let (role, a11y_value) = match state {
        StageCheckState::Conflict => (SemanticRole::Button, "conflict"),
        StageCheckState::FullyStaged => (
            SemanticRole::ToggleButton,
            checkbox_state_a11y_value(CheckboxState::Checked),
        ),
        StageCheckState::PartiallyStaged => (
            SemanticRole::ToggleButton,
            checkbox_state_a11y_value(CheckboxState::Mixed),
        ),
        _ => (
            SemanticRole::ToggleButton,
            checkbox_state_a11y_value(CheckboxState::Unchecked),
        ),
    };
    writer.begin_container(node, context.styles.shell.frame.topbar_group);
    apply_fixed_size(writer, CHECKBOX_HIT_PX, CHECKBOX_HIT_PX);
    if let Some(bound) = action {
        writer.on_click(bound);
    }
    writer.a11y(role, a11y_label);
    writer.a11y_value(a11y_value);
    writer.canvas(
        node.child(1),
        context.styles.shell.frame.topbar_group,
        checkbox_commands(state, colors),
    );
    apply_fixed_size(writer, CHECKBOX_SIZE_PX, CHECKBOX_SIZE_PX);
    writer.end();
}

/// Emits the IDEA-style Rollback toolbar icon button backed by crisp vector geometry.
pub(crate) fn emit_rollback_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    enabled: bool,
    action: BoundAction,
    a11y_label: &str,
) {
    let colors = context.shell.theme.colors();
    let fg = if enabled {
        colors.text_muted
    } else {
        colors.text_dim
    };
    writer.begin_container(node, context.styles.shell.controls.icon_button);
    writer.on_click(action);
    writer.a11y(SemanticRole::Button, a11y_label);
    writer.canvas(
        node.child(1),
        context.styles.shell.frame.topbar_group,
        rollback_icon_commands(fg),
    );
    apply_fixed_size(writer, FIXED_ICON_PX, FIXED_ICON_PX);
    writer.end();
}

/// Emits a fixed-dimension `IconSource` slot so file/folder/chevron glyphs never stretch.
pub(crate) fn emit_fixed_icon(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    source: kpui::render::IconSource,
    icon_style: StyleId,
    size_px: f32,
) {
    writer.begin_container(node, context.styles.shell.frame.topbar_group);
    apply_fixed_size(writer, size_px, size_px);
    writer.icon_source(node.child(1), source, icon_style);
    writer.end();
}

/// Returns the icon variant representing the active Commit grouping mode.
#[must_use]
#[cfg_attr(not(test), allow(dead_code, reason = "Retained for Commit grouping icon parity tests."))]
pub(crate) const fn group_icon(group: CommitGroup) -> KodeIcon {
    match group {
        CommitGroup::Status => KodeIcon::GroupByStatus,
        CommitGroup::Directory => KodeIcon::GroupByDir,
        CommitGroup::Flat => KodeIcon::ListFlat,
    }
}

/// Emits the compact `[GroupIcon ⌄]` toolbar dropdown trigger collapsing three toggle buttons.
#[allow(dead_code, reason = "Retained helper; 1:1 toolbar uses compact crosshair trigger.")]
pub(crate) fn emit_group_by_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    group: CommitGroup,
    menu_open: bool,
    action: BoundAction,
    a11y_label: &str,
) {
    let icon_style = if menu_open {
        context.styles.text.accent
    } else {
        context.styles.text.muted
    };
    writer.begin_container(node, context.styles.shell.controls.icon_button);
    apply_fixed_size(writer, 32.0, 24.0);
    writer.on_click(action);
    writer.a11y(SemanticRole::ToggleButton, a11y_label);
    emit_fixed_icon(
        writer,
        context,
        node.child(1),
        group_icon(group).source(),
        icon_style,
        FIXED_ICON_PX,
    );
    emit_fixed_icon(
        writer,
        context,
        node.child(2),
        KodeIcon::ChevronDown.source(),
        context.styles.text.dim,
        MINI_CHEVRON_PX,
    );
    writer.end();
}

/// Emits a compact `22x22` icon action button for Commit drawer toolbars and rows.
pub(crate) fn emit_compact_icon_action(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    icon: KodeIcon,
    icon_style: StyleId,
    action: BoundAction,
    label: &str,
) {
    icon_button_a11y(
        writer,
        node,
        context.styles.shell.git_diff.diff_icon_btn,
        icon,
        icon_style,
        action,
        (SemanticRole::Button, label),
    );
}

/// Applies an exact `FIXED_W | FIXED_H` layout override to the most recently emitted slot.
pub(crate) fn apply_fixed_size(writer: &mut SlotWriter, width_px: f32, height_px: f32) {
    if let Ok(ov) = LayoutOverride::new_checked(
        width_px,
        height_px,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
}
