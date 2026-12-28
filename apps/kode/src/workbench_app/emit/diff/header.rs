// @author kongweiguang
#![deny(unsafe_code)]

//! Approved v5 2-Row Diff Header (`30px + 28px`), `DiffCross` `1.8s` guard, and sync/async rediff gate.

use crate::icons::KodeIcon;
use std::time::{Duration, Instant};

use kode_core::i18n::ArgValue;
use kpui::prelude::{BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, SlotWriter};

use crate::workbench_app::emit::common::{RenderContext, icon_button};
use crate::workbench_app::i18n::{tr, tr_args};

/// Top and lower row heights of the v5 2-Row Diff Header (logical px).
#[allow(dead_code, reason = "Used by standalone emit_two_row_header wrapper")]
pub(crate) use crate::workbench_app::chrome::tokens::HEADER_ROW1_HEIGHT_PX;
pub(crate) use crate::workbench_app::chrome::tokens::HEADER_ROW2_HEIGHT_PX;
/// Double-press timeout guarding cross-file hunk navigation (`F7` / `Shift+F7`).
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by Diff F7/Shift+F7 keymap handler"))]
pub(crate) const DIFF_CROSS_TIMEOUT: Duration = Duration::from_millis(1800);
/// Line count threshold switching from synchronous in-place rediff to async `HeavyRead`.
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by async HeavyRead rediff scheduler"))]
pub(crate) const SYNC_REDIFF_MAX_LINES: usize = 3_000;

/// Direction of a boundary hunk navigation press armed by `DiffCross`.
#[allow(dead_code, reason = "Consumed by Diff F7/Shift+F7 keymap handler")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiffCrossDir {
    Prev,
    Next,
}

/// Stateful `1.8s` double-press guard preventing accidental jumps across files at hunk boundaries.
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by Diff F7/Shift+F7 keymap handler"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiffCrossState {
    armed: Option<(DiffCrossDir, Instant)>,
}

#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by Diff F7/Shift+F7 keymap handler"))]
impl DiffCrossState {
    /// Creates an unarmed cross-file navigation state.
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self { armed: None }
    }

    /// Evaluates one boundary navigation attempt at `now`.
    ///
    /// Returns `true` only when the same direction was pressed again within `1.8s`.
    /// Otherwise arms the state and returns `false`.
    pub(crate) fn try_cross(&mut self, dir: DiffCrossDir, now: Instant) -> bool {
        if let Some((armed_dir, armed_at)) = self.armed
            && armed_dir == dir
            && now.saturating_duration_since(armed_at) <= DIFF_CROSS_TIMEOUT
        {
            self.armed = None;
            return true;
        }
        self.armed = Some((dir, now));
        false
    }

    /// Clears any armed state (call on non-boundary navigation or focus change).
    #[allow(dead_code, reason = "Called when switching tabs or focusing away from Diff")]
    pub(crate) fn reset(&mut self) {
        self.armed = None;
    }

    /// Returns the currently armed direction when not expired at `now`.
    #[must_use]
    pub(crate) fn active_hint(&self, now: Instant) -> Option<DiffCrossDir> {
        self.armed.and_then(|(dir, at)| {
            (now.saturating_duration_since(at) <= DIFF_CROSS_TIMEOUT).then_some(dir)
        })
    }
}

/// Execution lane selected when re-computing a diff after a right-pane edit.
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by async HeavyRead rediff scheduler"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RediffStrategy {
    SyncInPlace,
    AsyncHeavyRead,
}

#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by async HeavyRead rediff scheduler"))]
impl RediffStrategy {
    /// Routes documents `<= 3000` lines to sync in-place rediff and larger files to `HeavyRead`.
    #[must_use]
    pub(crate) const fn for_line_count(total_lines: usize) -> Self {
        if total_lines <= SYNC_REDIFF_MAX_LINES {
            Self::SyncInPlace
        } else {
            Self::AsyncHeavyRead
        }
    }
}

/// Monotonic generation gate discarding stale async `HeavyRead` diff results.
#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by async HeavyRead rediff scheduler"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RediffGenerationGate {
    active_gen: u64,
}

#[cfg_attr(not(test), allow(dead_code, reason = "Consumed by async HeavyRead rediff scheduler"))]
impl RediffGenerationGate {
    /// Advances and returns the newly active generation token.
    pub(crate) fn next_generation(&mut self) -> u64 {
        self.active_gen = self.active_gen.saturating_add(1);
        self.active_gen
    }

    /// Returns `true` only when `candidate_gen` matches the latest dispatched generation.
    #[must_use]
    pub(crate) const fn accept(&self, candidate_gen: u64) -> bool {
        candidate_gen == self.active_gen
    }
}

/// Display inputs and optional callbacks for the v5 2-Row Diff Header.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TwoRowHeaderProps<'a> {
    #[allow(dead_code, reason = "Used by standalone emit_two_row_header wrapper")]
    pub(crate) source_label: &'a str,
    #[allow(dead_code, reason = "Used by standalone emit_two_row_header wrapper")]
    pub(crate) show_back_to_log: bool,
    pub(crate) left_rev: &'a str,
    pub(crate) right_rev: &'a str,
    pub(crate) hunk_index: usize,
    pub(crate) hunk_count: usize,
    pub(crate) added_lines: u64,
    pub(crate) removed_lines: u64,
    pub(crate) selected_line_count: usize,
    #[allow(dead_code, reason = "Used by standalone emit_two_row_header wrapper")]
    pub(crate) back_to_log: Option<BoundAction>,
    pub(crate) prev_file: Option<BoundAction>,
    pub(crate) next_file: Option<BoundAction>,
    pub(crate) prev_hunk: Option<BoundAction>,
    pub(crate) next_hunk: Option<BoundAction>,
    pub(crate) stage_selected: Option<BoundAction>,
}

/// Emits the Approved v5 2-Row Diff Header aligned to the `108.0px` center Ln+Bezier column.
#[allow(dead_code, reason = "Standalone two-row header wrapper alongside live emit_row2_header")]
pub(crate) fn emit_two_row_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: &TwoRowHeaderProps<'_>,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, styles.diff_scroll, |writer| {
        // Row 1 (30px): source context + optional Back to Log link.
        let r1 = node.child(1);
        writer.container(r1, styles.diff_toolbar, |writer| {
            if let Ok(ov) = LayoutOverride::new_checked(0.0, HEADER_ROW1_HEIGHT_PX, 0.0, 0.0, LayoutOverrideFlags::FIXED_H) {
                writer.set_layout_override(ov);
            }
            writer.text_styled(r1.child(1), context.styles.text.muted, props.source_label);
            if props.show_back_to_log
                && let Some(action) = props.back_to_log
            {
                writer.begin_container(r1.child(2), styles.log_chip);
                writer.on_click(action);
                let back_label = tr("git-diff-back-to-log");
                writer.text_styled(r1.child(2).child(1), context.styles.text.inherit_sm, &back_label);
                writer.end();
            }
        });
        emit_row2_header(writer, context, node.child(2), props);
    });
}

/// Emits Row 2 (`28px`) of the Approved v5 Diff Header aligned with the `108.0px` center column.
pub(crate) fn emit_row2_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    r2: NodeKey,
    props: &TwoRowHeaderProps<'_>,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(r2, styles.diff_header_row, |writer| {
        if let Ok(ov) = LayoutOverride::new_checked(0.0, HEADER_ROW2_HEIGHT_PX, 0.0, 0.0, LayoutOverrideFlags::FIXED_H) {
            writer.set_layout_override(ov);
        }
        writer.container(r2.child(1), styles.diff_half_header, |writer| {
            writer.text_styled(r2.child(1).child(1), context.styles.text.muted, props.left_rev);
        });
        writer.container(r2.child(2), styles.diff_gutter, |writer| {
            let ln_label = tr("git-diff-ln-ln");
            writer.text_styled(r2.child(2).child(1), context.styles.text.dim, &ln_label);
        });
        writer.container(r2.child(3), styles.diff_half_header, |writer| {
            writer.text_styled(r2.child(3).child(1), context.styles.text.muted, props.right_rev);
            let hunk_txt = format!("{}/{}", props.hunk_index + 1, props.hunk_count.max(1));
            let add_txt = format!("+{}", props.added_lines);
            let del_txt = format!("-{}", props.removed_lines);
            writer.text_styled(r2.child(3).child(2), context.styles.text.dim, &hunk_txt);
            writer.text_styled(r2.child(3).child(3), context.styles.text.git_a, &add_txt);
            writer.text_styled(r2.child(3).child(4), context.styles.text.git_d, &del_txt);
            emit_nav_btn(writer, context, r2.child(3).child(5), KodeIcon::ArrowLeft, props.prev_file);
            emit_nav_btn(writer, context, r2.child(3).child(6), KodeIcon::ArrowRight, props.next_file);
            emit_nav_btn(writer, context, r2.child(3).child(7), KodeIcon::ArrowUp, props.prev_hunk);
            emit_nav_btn(writer, context, r2.child(3).child(8), KodeIcon::ArrowDown, props.next_hunk);
            if props.selected_line_count > 0
                && let Some(action) = props.stage_selected
            {
                let label = tr_args(
                    "git-diff-stage-count",
                    &[("count", ArgValue::Int(props.selected_line_count as i64))],
                );
                writer.begin_container(r2.child(3).child(9), styles.log_chip_active);
                writer.on_click(action);
                writer.text_styled(r2.child(3).child(9).child(1), context.styles.text.inherit_sm, &label);
                writer.end();
            }
        });
    });
}

fn emit_nav_btn(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    icon: KodeIcon,
    action: Option<BoundAction>,
) {
    if let Some(bound) = action {
        icon_button(
            writer,
            node,
            context.styles.shell.git_diff.diff_icon_btn,
            icon,
            context.styles.text.inherit_sm,
            bound,
        );
    }
}
