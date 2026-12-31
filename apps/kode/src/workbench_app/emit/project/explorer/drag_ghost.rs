// @author kongweiguang
#![deny(unsafe_code)]

//! Explorer drag ghost badge pill and multi-select trash-batch UI mirrors.

use std::cell::RefCell;

use kode_core::i18n::ArgValue;
use kpui::prelude::{NodeKey, Px, SemanticRole, SlotWriter};
use kpui::types::{Color, LayoutOverride, LayoutOverrideFlags};

use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::theme::ThemeColors;

/// Transfer mode displayed on the Explorer drag ghost pill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DragGhostMode {
    Move,
    Copy,
}

impl DragGhostMode {
    /// Converts a boolean modifier flag (`Ctrl`/`Alt` held) into a typed transfer mode.
    #[must_use]
    pub(crate) const fn from_copy_flag(copy_mode: bool) -> Self {
        if copy_mode { Self::Copy } else { Self::Move }
    }
}

/// Visual validity state of the hovered Explorer drop target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DropHoverValidity {
    Valid,
    Invalid,
}

impl DropHoverValidity {
    /// Converts a boolean invalid flag into a typed hover validity state.
    #[must_use]
    pub(crate) const fn from_invalid_flag(invalid: bool) -> Self {
        if invalid { Self::Invalid } else { Self::Valid }
    }
}

/// Snapshot of an armed Explorer drag session rendered as a crisp floating badge pill.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DragGhostSnapshot {
    pub(crate) count: usize,
    pub(crate) primary_label: String,
    pub(crate) copy_mode: bool,
    pub(crate) pointer_xy: Option<(f32, f32)>,
    pub(crate) hover_invalid: bool,
}

impl DragGhostSnapshot {
    /// Builds a snapshot from deduplicated drag source paths and active drag flags.
    #[must_use]
    pub(crate) fn from_sources(
        sources: &[String],
        mode: DragGhostMode,
        pointer_xy: Option<(f32, f32)>,
        validity: DropHoverValidity,
    ) -> Option<Self> {
        let first = sources.first()?;
        let leaf = first
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(first.as_str());
        Some(Self {
            count: sources.len(),
            primary_label: leaf.to_owned(),
            copy_mode: mode == DragGhostMode::Copy,
            pointer_xy,
            hover_invalid: validity == DropHoverValidity::Invalid,
        })
    }
}

#[derive(Default)]
struct DragGhostMirror {
    ghost: Option<DragGhostSnapshot>,
    trash_batch: Vec<String>,
}

thread_local! {
    static DRAG_GHOST_MIRROR: RefCell<DragGhostMirror> =
        RefCell::new(DragGhostMirror::default());
}

/// Publishes the active drag ghost badge snapshot (`None` hides the pill immediately).
pub(crate) fn set_drag_ghost_mirror(snapshot: Option<DragGhostSnapshot>) {
    DRAG_GHOST_MIRROR.with(|cell| cell.borrow_mut().ghost = snapshot);
}

/// Returns the active drag ghost snapshot when an armed drag is in progress.
#[must_use]
pub(crate) fn snapshot_drag_ghost() -> Option<DragGhostSnapshot> {
    DRAG_GHOST_MIRROR.with(|cell| cell.borrow().ghost.clone())
}

/// Updates only the validity flag of the current drag ghost snapshot, if present.
pub(crate) fn set_drag_ghost_invalid(invalid: bool) {
    DRAG_GHOST_MIRROR.with(|cell| {
        if let Some(ref mut ghost) = cell.borrow_mut().ghost {
            ghost.hover_invalid = invalid;
        }
    });
}

/// Publishes the deduplicated batch of paths awaiting multi-select Recycle Bin confirmation.
pub(crate) fn set_trash_batch_mirror(paths: Vec<String>) {
    DRAG_GHOST_MIRROR.with(|cell| cell.borrow_mut().trash_batch = paths);
}

/// Returns the deduplicated batch of paths currently shown in the Trash confirmation dialog.
#[must_use]
pub(crate) fn snapshot_trash_batch() -> Vec<String> {
    DRAG_GHOST_MIRROR.with(|cell| cell.borrow().trash_batch.clone())
}

/// Computes an invalidation hash folded into `REGION_LEFT` drag impact signatures.
#[must_use]
pub(crate) fn drag_ghost_impact_hash() -> u64 {
    DRAG_GHOST_MIRROR.with(|cell| {
        let m = cell.borrow();
        let Some(ref g) = m.ghost else {
            return 0;
        };
        let mut h = (g.count as u64).wrapping_add(1);
        h ^= u64::from(g.copy_mode) << 16;
        h ^= u64::from(g.hover_invalid) << 17;
        for b in g.primary_label.bytes() {
            h = h.rotate_left(5) ^ u64::from(b);
        }
        if let Some((x, y)) = g.pointer_xy {
            h ^= (x.round() as i32 as u32 as u64) << 20;
            h ^= (y.round() as i32 as u32 as u64) << 36;
        }
        h | (1_u64 << 62)
    })
}

/// Formats the localized badge copy (`Moving foo.rs`, `Moving 3 items`, `Copying …`).
#[must_use]
pub(crate) fn format_drag_ghost_label(snap: &DragGhostSnapshot) -> String {
    match (snap.copy_mode, snap.count) {
        (false, 1) => tr_args(
            "explorer-drag-ghost-move-one",
            &[("name", ArgValue::Str(&snap.primary_label))],
        ),
        (false, n) => tr_args(
            "explorer-drag-ghost-move-many",
            &[("count", ArgValue::Int(n as i64))],
        ),
        (true, 1) => tr_args(
            "explorer-drag-ghost-copy-one",
            &[("name", ArgValue::Str(&snap.primary_label))],
        ),
        (true, n) => tr_args(
            "explorer-drag-ghost-copy-many",
            &[("count", ArgValue::Int(n as i64))],
        ),
    }
}

/// Returns high-contrast `(fill, border, text_color)` for Dark and Light themes.
///
/// Valid move/copy drags use an accent-tinted pill; invalid hovers (cycle, self, same-parent)
/// shift cleanly to error tinting so users spot blocked drops immediately.
#[must_use]
pub(crate) fn drag_ghost_colors(
    validity: DropHoverValidity,
    mode: DragGhostMode,
    colors: ThemeColors,
) -> (Color, Color, Color) {
    if validity == DropHoverValidity::Invalid {
        return (
            kpui::kit::with_alpha(colors.err, 0.16),
            colors.err,
            colors.err,
        );
    }
    if mode == DragGhostMode::Copy {
        return (
            kpui::kit::with_alpha(colors.git_a, 0.16),
            colors.git_a,
            colors.text_body,
        );
    }
    (
        kpui::kit::with_alpha(colors.accent, 0.18),
        colors.accent,
        colors.text_body,
    )
}

/// Emits the clamped floating drag ghost pill inside the Explorer tree surface.
pub(super) fn emit_drag_ghost_badge(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    dock_w: f32,
    top_y: f32,
) {
    let Some(snap) = snapshot_drag_ghost() else {
        return;
    };
    let label = format_drag_ghost_label(&snap);
    let badge_h = 24.0_f32;
    let est_w = (crate::workbench_app::font_metrics::text_width_px(&label, 12.0) + 24.0)
        .clamp(96.0, (dock_w - 16.0).max(96.0));
    let (local_x, local_y) = match snap.pointer_xy {
        Some((px, py)) => (
            (px + 10.0).clamp(8.0, (dock_w - est_w - 8.0).max(8.0)),
            (py - 56.0).clamp(top_y + 4.0, (context.viewport.height.0 - 96.0).max(top_y + 4.0)),
        ),
        None => (8.0, top_y + 4.0),
    };
    let (fill, border, _) = drag_ghost_colors(
        DropHoverValidity::from_invalid_flag(snap.hover_invalid),
        DragGhostMode::from_copy_flag(snap.copy_mode),
        context.shell.theme.colors(),
    );
    let pts = super::row_helpers::rounded_rect_points(est_w, badge_h, 6.0);
    let mut stroke = pts.clone();
    if let Some(&first) = stroke.first() {
        stroke.push(first);
    }
    let text_style = if snap.hover_invalid {
        context.styles.text.error
    } else if snap.copy_mode {
        context.styles.text.accent
    } else {
        context.styles.text.body
    };
    writer.begin_container(node, context.styles.shell.editor.rename_input);
    writer.a11y(SemanticRole::Tooltip, &label);
    if let Ok(ov) = LayoutOverride::new_checked(
        est_w,
        badge_h,
        local_x,
        local_y,
        LayoutOverrideFlags::FIXED_W
            | LayoutOverrideFlags::FIXED_H
            | LayoutOverrideFlags::LOCAL_OFFSET,
    ) {
        writer.set_layout_override(ov);
    }
    writer.canvas(
        node.child(1),
        context.styles.shell.dock.body,
        vec![
            kpui::types::VectorCommand::FillPolygon {
                points: pts,
                color: fill,
            },
            kpui::types::VectorCommand::StrokePolyline {
                points: stroke,
                stroke_width: Px(1.5),
                color: border,
            },
        ],
    );
    if let Ok(ov) = LayoutOverride::new_checked(
        est_w,
        badge_h,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W
            | LayoutOverrideFlags::FIXED_H
            | LayoutOverrideFlags::LOCAL_OFFSET,
    ) {
        writer.set_layout_override(ov);
    }
    writer.text_styled(node.child(2), text_style, &label);
    writer.end();
}
