// @author kongweiguang
#![deny(unsafe_code)]

//! Inline change preview popover (`360..540px`, `Elevation::Medium`) triggered by clicking
//! a Git gutter change bar (`3.0px` visual / `7.0px` hit target).

use kpui::kit::Anchored;
use kpui::prelude::{BoundAction, EventCtx, LocalNodeKey, NodeKey, Point, Px, SemanticRole, SlotWriter};

use super::gutter_bars::GitHunkInfo;
use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::{
    RenderContext, command_action, icon_button_a11y, spacer, text_button,
};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{Command, WorkbenchState};

pub(crate) use crate::workbench_app::chrome::tokens::{
    GUTTER_POPUP_MAX_WIDTH_PX, GUTTER_POPUP_MIN_WIDTH_PX,
};

/// Stable semantic key for the click-outside scrim covering the editor surface.
pub(crate) const GUTTER_DIFF_POPUP_SCRIM_KEY: NodeKey =
    NodeKey::from_str("kode/editor/gutter-diff-popup/scrim");
/// Stable semantic key for the floating inline change preview card.
pub(crate) const GUTTER_DIFF_POPUP_CARD_KEY: NodeKey =
    NodeKey::from_str("kode/editor/gutter-diff-popup/card");

const POPUP_HEADER_HEIGHT_PX: f32 = 34.0;
const POPUP_PREVIEW_ROW_HEIGHT_PX: f32 = 21.0;
const POPUP_OVERFLOW_ROW_HEIGHT_PX: f32 = 18.0;
const POPUP_ROW_GAP_PX: f32 = 2.0;
/// Vertical padding and top/bottom border contributed by `preview.toc_floating` (`2*(8+1)`).
const POPUP_CARD_CHROME_V_PX: f32 = 18.0;
const POPUP_RIGHT_MARGIN_PX: f32 = 16.0;
const POPUP_VERTICAL_MARGIN_PX: f32 = 8.0;
/// Maximum original HEAD lines rendered before collapsing the remainder into `+N more lines`.
pub(crate) const POPUP_MAX_DIFF_LINES: usize = 12;

/// Clamped floating geometry for the inline Git change preview popover inside the editor viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GutterPopupRect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

/// Toolbar actions bound inside the inline Git change preview popover header.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GutterPopupActions {
    pub(crate) prev_hunk: Option<BoundAction>,
    pub(crate) next_hunk: Option<BoundAction>,
    pub(crate) stage_hunk: Option<BoundAction>,
    pub(crate) revert_hunk: Option<BoundAction>,
    pub(crate) copy_old_text: Option<BoundAction>,
    pub(crate) show_full_diff: Option<BoundAction>,
    pub(crate) close_popup: Option<BoundAction>,
}

/// Computes the clamped popover width strictly within `[360, 540]` px.
#[must_use]
pub(crate) fn compute_popup_width_px(editor_width_px: f32) -> f32 {
    (editor_width_px - 48.0).clamp(GUTTER_POPUP_MIN_WIDTH_PX, GUTTER_POPUP_MAX_WIDTH_PX)
}

/// Computes the floating popover rect anchored beside the hunk without squeezing editor rows.
#[must_use]
pub(crate) fn compute_popup_rect(
    editor_width_px: f32,
    editor_height_px: f32,
    anchor_x_px: f32,
    anchor_y_px: f32,
    hunk: &GitHunkInfo,
) -> GutterPopupRect {
    let safe_w = editor_width_px.max(GUTTER_POPUP_MIN_WIDTH_PX + POPUP_RIGHT_MARGIN_PX);
    let max_fit_w = (safe_w - POPUP_RIGHT_MARGIN_PX - 8.0).max(280.0);
    let width = compute_popup_width_px(safe_w).min(max_fit_w);
    let body_rows = if hunk.removed_lines.is_empty() {
        1
    } else {
        hunk.removed_lines.len().min(POPUP_MAX_DIFF_LINES)
    };
    let has_more = hunk.removed_lines.len() > POPUP_MAX_DIFF_LINES;
    let total_children = 1 + body_rows + usize::from(has_more);
    let gaps_h = total_children.saturating_sub(1) as f32 * POPUP_ROW_GAP_PX;
    let body_h = body_rows as f32 * POPUP_PREVIEW_ROW_HEIGHT_PX
        + if has_more { POPUP_OVERFLOW_ROW_HEIGHT_PX } else { 0.0 };
    let raw_h = POPUP_CARD_CHROME_V_PX + POPUP_HEADER_HEIGHT_PX + gaps_h + body_h;
    let safe_h = editor_height_px.max(POPUP_HEADER_HEIGHT_PX + POPUP_VERTICAL_MARGIN_PX * 2.0);
    let max_fit_h = (safe_h - POPUP_VERTICAL_MARGIN_PX * 2.0).max(POPUP_HEADER_HEIGHT_PX);
    let height = raw_h.min(max_fit_h);
    let max_x = (safe_w - width - POPUP_RIGHT_MARGIN_PX).max(8.0);
    let x = anchor_x_px.clamp(8.0, max_x);
    let max_y = (safe_h - height - POPUP_VERTICAL_MARGIN_PX).max(POPUP_VERTICAL_MARGIN_PX);
    let y = anchor_y_px.clamp(POPUP_VERTICAL_MARGIN_PX, max_y);
    GutterPopupRect { x, y, width, height }
}

/// Returns `true` when a primary press lands inside the open gutter diff popover card so the card
/// stays mounted until pointer-up dispatches its toolbar button `on_click` route.
#[must_use]
pub(crate) fn keep_open_on_primary_down(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> bool {
    if state.shell.w6.gutter_popup_hunk.is_none() {
        return false;
    }
    let card_key = LocalNodeKey::semantic(GUTTER_DIFF_POPUP_CARD_KEY);
    if ctx.node_bounds(card_key).is_some_and(|r| {
        pos.x.0 >= r.origin.x.0
            && pos.x.0 < r.origin.x.0 + r.size.width.0
            && pos.y.0 >= r.origin.y.0
            && pos.y.0 < r.origin.y.0 + r.size.height.0
    }) {
        return true;
    }
    ctx.hit_test(pos).is_some_and(|hit| {
        hit.local_key() == card_key || ctx.ancestors(hit).any(|a| a.local_key() == card_key)
    })
}

/// Emits the floating inline Git change preview popover anchored to the active hunk line.
pub(crate) fn emit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    _node: NodeKey,
    hunk: &GitHunkInfo,
    hunk_index: usize,
    total_hunks: usize,
    actions: GutterPopupActions,
) {
    let editor_w = super::helpers::compute_editor_surface_width(context);
    let editor_h = context.view.pane_heights.editor_surface_height_px(
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
    );
    let cell_w = crate::workbench_app::font_metrics::TextMetrics::for_font_size(f32::from(
        context.shell.settings.font_size.max(8),
    ))
    .cell_width_px();
    let gutter_w = super::guides::gutter_width_px(context.view.editor_total_lines, cell_w);
    let row_h = context.editor_font_tier.row_height_px.max(16.0);
    let first_visible = context.view.editor_lines.first().map_or(1, |l| l.number);
    let rel_line = hunk.start_line.saturating_sub(first_visible) as f32;
    let anchor_y = (rel_line + 1.0) * row_h + 4.0;
    let rect = compute_popup_rect(editor_w, editor_h, gutter_w + 8.0, anchor_y, hunk);
    let counter = format!("{}/{}", hunk_index.saturating_add(1), total_hunks.max(1));

    // Transparent scrim covers the editor surface so clicking outside dismisses the popover.
    // Assign a container role so UIA never exposes it as a phantom Button concatenating card text.
    writer.begin_container(GUTTER_DIFF_POPUP_SCRIM_KEY, context.styles.shell.controls.popup_scrim);
    let _ = Anchored::apply_box(writer, 0.0, 0.0, editor_w.max(1.0), editor_h.max(1.0));
    let dismiss_label = tr("common-settings-sc-dismiss");
    writer.a11y(SemanticRole::Region, &dismiss_label);
    if let Some(close_act) = actions.close_popup {
        writer.on_click(close_act);
    }

    // Reuse `preview.toc_floating` for opaque `colors.popup`, `1px` border, and `Elevation::Medium`
    // without inheriting the `296px` max-width cap from `controls.menu`.
    let card = GUTTER_DIFF_POPUP_CARD_KEY;
    writer.begin_container(card, context.styles.shell.preview.toc_floating);
    let _ = Anchored::apply_box(writer, rect.x, rect.y, rect.width, rect.height);
    let dialog_label = tr("git-hunk-label");
    writer.a11y(SemanticRole::Dialog, &dialog_label);
    writer.on_click(command_action(context, Command::Noop));

    emit_header_bar(writer, context, card.child(1), &counter, actions);
    emit_preview_body(writer, context, card, hunk);

    writer.end();
    writer.end();
}

fn emit_header_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    header_node: NodeKey,
    counter: &str,
    actions: GutterPopupActions,
) {
    writer.container(header_node, context.styles.shell.dock.banner_bar, |hw| {
        hw.text_styled(header_node.child(2), context.styles.text.dim, counter);
        let chip_normal = context.styles.shell.git_diff.log_chip;
        let chip_primary = context.styles.shell.git_diff.log_chip_active;
        // Compact arrow glyphs keep every toolbar control inside the 540px card budget.
        for (slot, glyph, label_key, act) in [
            (10, "↑", "git-hunk-prev", actions.prev_hunk),
            (11, "↓", "git-hunk-next", actions.next_hunk),
        ] {
            if let Some(bound) = act {
                let label = tr(label_key);
                compact_glyph_button(
                    hw,
                    header_node.child(slot),
                    chip_normal,
                    glyph,
                    context.styles.text.body,
                    bound,
                    &label,
                );
            }
        }
        for (slot, label_key, act, primary) in [
            (12, "git-diff-stage-hunk", actions.stage_hunk, true),
            (13, "git-diff-revert-hunk", actions.revert_hunk, false),
            (14, "common-copy", actions.copy_old_text, false),
            (15, "git-hunk-show-full-diff", actions.show_full_diff, false),
        ] {
            if let Some(bound) = act {
                let label = tr(label_key);
                let container_style = if primary { chip_primary } else { chip_normal };
                let label_style = if primary {
                    context.styles.text.accent
                } else {
                    context.styles.text.body
                };
                text_button(hw, header_node.child(slot), container_style, &label, label_style, bound);
            }
        }
        spacer(hw, context, header_node.child(19));
        if let Some(close_act) = actions.close_popup {
            let close_label = tr("common-close");
            icon_button_a11y(
                hw,
                header_node.child(20),
                context.styles.shell.controls.header_icon_button,
                KodeIcon::Close,
                context.styles.text.muted,
                close_act,
                (SemanticRole::Button, &close_label),
            );
        }
    });
}

fn compact_glyph_button(
    writer: &mut SlotWriter,
    node: NodeKey,
    container_style: kpui::prelude::StyleId,
    glyph: &str,
    label_style: kpui::prelude::StyleId,
    action: BoundAction,
    a11y_label: &str,
) {
    writer.begin_container(node, container_style);
    writer.on_click(action);
    writer.a11y(SemanticRole::Button, a11y_label);
    writer.text_styled(node.child(1), label_style, glyph);
    writer.end();
}

fn emit_preview_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    card: NodeKey,
    hunk: &GitHunkInfo,
) {
    if hunk.removed_lines.is_empty() {
        let count = hunk.added_lines.len().max(1);
        let summary = format!("Added {count} line{}", if count == 1 { "" } else { "s" });
        let row_node = card.child(100);
        writer.container(row_node, context.styles.shell.git_diff.diff_row_add, |rw| {
            rw.text_styled(row_node.child(1), context.styles.text.git_a, &summary);
        });
        return;
    }
    for (idx, removed) in hunk.removed_lines.iter().take(POPUP_MAX_DIFF_LINES).enumerate() {
        let row_node = card.child(100 + idx as u64);
        writer.container(row_node, context.styles.shell.git_diff.diff_row_del, |rw| {
            rw.text_styled(row_node.child(1), context.styles.text.git_d, "-");
            rw.text_styled(row_node.child(2), context.styles.text.body, removed);
        });
    }
    if hunk.removed_lines.len() > POPUP_MAX_DIFF_LINES {
        let extra = hunk.removed_lines.len() - POPUP_MAX_DIFF_LINES;
        let more_text = format!("+{extra} more line{}", if extra == 1 { "" } else { "s" });
        writer.text_styled(card.child(199), context.styles.text.dim, &more_text);
    }
}

/// Returns `true` when `pos` lands inside a visible clickable Git hunk bar in the editor gutter
/// so primary-down does not fall through and select the entire line underneath the indicator.
#[must_use]
pub(crate) fn is_git_hunk_bar_hit(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
    visible_lines: &[u64],
) -> bool {
    let Some(snap) = state.shell.w6.git_gutter.as_ref() else { return false; };
    if snap.hunks().is_empty() { return false; }
    let active_matches = state.controller.try_borrow().ok()
        .and_then(|c| c.active_display_path())
        .zip(state.shell.w6.git_gutter_path.as_deref())
        .is_some_and(|(cur, cached)| cur.replace('\\', "/") == cached);
    if !active_matches { return false; }
    let lines_key = NodeKey::from_str("kode/editor/surface").child(10);
    visible_lines.iter().copied().any(|line| {
        if !snap.hunks().iter().any(|h| line >= h.start_line && line <= h.end_line) {
            return false;
        }
        let slot = kode_editor::visual_row_node_key(lines_key, line, 0).child(7);
        ctx.node_bounds(LocalNodeKey::semantic(slot)).is_some_and(|r| {
            pos.x.0 >= r.origin.x.0
                && pos.x.0 < r.origin.x.0 + r.size.width.0
                && pos.y.0 >= r.origin.y.0
                && pos.y.0 < r.origin.y.0 + r.size.height.0
        })
    })
}

/// Restores the active gutter hunk's original HEAD lines as one atomic undoable edit.
pub(crate) fn rollback_active_gutter_hunk(state: &mut WorkbenchState) {
    let target = active_hunk_snapshot(state).map(|(_, h)| h);
    state.shell.w6.gutter_popup_hunk = None;
    let Some(hunk) = target else { return; };
    // Pure deletions leave `added_lines` empty while `end_line == start_line` marks the anchor
    // wedge; pass `start_line - 1` so revert restores removed lines without deleting the anchor.
    let end_line = if hunk.added_lines.is_empty() {
        hunk.start_line.saturating_sub(1)
    } else {
        hunk.end_line
    };
    let mut path = String::new();
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| tr("dialog-lsp-controller-busy"))
        .and_then(|mut c| {
            path = c.active_display_path().unwrap_or_default();
            c.revert_line_hunk_active(
                hunk.start_line,
                end_line,
                &hunk.removed_lines,
                hunk.added_lines.len(),
            )
        });
    match result {
        Ok(true) => {
            let _ = super::gutter_diff::recompute_active_gutter(state);
            let msg = crate::workbench_app::i18n::tr_args(
                "git-diff-hunk-reverted",
                &[("path", kode_core::i18n::ArgValue::Str(&path))],
            );
            push_gutter_hunk_toast(
                state,
                crate::workbench_app::services::notifications::ToastSeverity::Success,
                &msg,
            );
        }
        Ok(false) => {
            let msg = tr("git-diff-no-changes");
            push_gutter_hunk_toast(
                state,
                crate::workbench_app::services::notifications::ToastSeverity::Info,
                &msg,
            );
        }
        Err(err) => {
            push_gutter_hunk_toast(
                state,
                crate::workbench_app::services::notifications::ToastSeverity::Error,
                &err,
            );
        }
    }
}

/// Emits a Git-sourced toast notification and mirrors it into `shell.notice` for inline tests.
pub(crate) fn push_gutter_hunk_toast(
    state: &mut WorkbenchState,
    severity: crate::workbench_app::services::notifications::ToastSeverity,
    msg: &str,
) {
    state.shell.notifications.push_bridged_notice(
        severity,
        msg,
        "Git",
        crate::workbench_app::messages::feedback::current_epoch_ms(),
    );
    state.shell.notice = Some(msg.to_owned());
}

/// Copies the active gutter hunk's removed HEAD lines to the clipboard with a crisp toast notice.
pub(crate) fn copy_active_gutter_old_text(state: &mut WorkbenchState) {
    let Some((_, hunk)) = active_hunk_snapshot(state) else { return; };
    if hunk.removed_lines.is_empty() { return; }
    let count = hunk.removed_lines.len();
    state.pending_commands.push(kpui::platform::PlatformCommand::SetClipboardText {
        text: hunk.removed_lines.join("\n"),
    });
    state.shell.notice = Some(format!("Copied {count} line{}", if count == 1 { "" } else { "s" }));
}

/// Opens the Side-by-Side `HEAD vs Worktree` diff focused on the active gutter hunk's line.
pub(crate) fn open_active_gutter_hunk_diff(state: &mut WorkbenchState) {
    let target = active_hunk_snapshot(state);
    let (hunk_idx, start_line) = target.map_or((0, 0), |(i, h)| (i, h.start_line));
    state.shell.w6.gutter_popup_hunk = None;
    let res = state
        .controller
        .try_borrow_mut()
        .map_err(|_| tr("dialog-lsp-controller-busy"))
        .and_then(|mut c| {
            let rel = c.active_display_path().ok_or_else(|| tr("git-repo-unavailable"))?;
            c.git_log_mut().open_diff_path(&rel, kode_git::DiffCompareMode::HeadVsWorktree)?;
            c.git_log_mut().set_diff_layout(kode_git::DiffViewLayout::SideBySide);
            let resolved = c
                .git_log()
                .diff_projection()
                .and_then(|p| find_diff_hunk_ordinal_for_line(&p.rows, start_line))
                .unwrap_or(hunk_idx);
            c.git_log_mut().scroll_to_hunk(resolved);
            Ok(())
        });
    if let Err(err) = res {
        state.shell.notice = Some(err);
    }
}

fn active_hunk_snapshot(state: &WorkbenchState) -> Option<(usize, GitHunkInfo)> {
    let idx = state.shell.w6.gutter_popup_hunk?;
    let hunk = state.shell.w6.git_gutter.as_ref()?.hunks().get(idx)?.clone();
    Some((idx, hunk))
}

/// Maps a 1-based worktree line number to its owning visible diff hunk ordinal (since `-U3` may
/// merge nearby gutter hunks into a single unified hunk).
fn find_diff_hunk_ordinal_for_line(rows: &[kode_git::DiffViewRow], target_line: u64) -> Option<usize> {
    if target_line == 0 { return None; }
    let mut seen: Vec<kode_git::HunkId> = Vec::new();
    for entry in rows {
        let kode_git::DiffViewRow::Content { row, hunk_id: Some(hid), .. } = entry else {
            continue;
        };
        let ord = match seen.iter().position(|h| h == hid) {
            Some(pos) => pos,
            None => {
                seen.push(*hid);
                seen.len() - 1
            }
        };
        let matches = match row {
            kode_git::DiffRow::Added(l) => l.new_line_number() == target_line,
            kode_git::DiffRow::Modified { new, .. } => new.new_line_number() == target_line,
            kode_git::DiffRow::Removed(l) => l.line_number() == target_line,
            kode_git::DiffRow::Equal(_) | kode_git::DiffRow::Gap => false,
        };
        if matches {
            return Some(ord);
        }
    }
    None
}

#[cfg(test)]
#[path = "gutter_diff_popup_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "gutter_diff_popup_e2e_tests.rs"]
mod e2e_tests;
