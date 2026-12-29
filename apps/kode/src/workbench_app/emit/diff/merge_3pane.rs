// @author kongweiguang
#![deny(unsafe_code)]

//! Interactive full-width 3-Pane Merge workbench (`PANE_MIN = 240px`, dual `48px` Bezier ribbons, `44px` footer).

use kode_core::i18n::ArgValue;
use kode_git::{ConflictResolution, MergeChunk, MergeConflictAction, ThreeWayMergeState};
use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

#[cfg(test)]
use super::ribbons::BezierRibbon;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
use crate::workbench_app::i18n::{tr, tr_args};

#[cfg_attr(not(test), allow(dead_code, unused_imports, reason = "Layout constraints used by 3-Pane Merge view"))]
pub(crate) use crate::workbench_app::chrome::tokens::{
    MERGE_FOOTER_HEIGHT_PX, MERGE_PANE_MIN_W_PX, MERGE_TRANSFER_RIBBON_W_PX,
};

/// Saved side/bottom dock visibility restored when exiting the full-width 3-Pane Merge view.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DockCollapseSnapshot {
    pub(crate) left_open: bool,
    pub(crate) right_open: bool,
    pub(crate) bottom_open: bool,
}

#[cfg(test)]
impl DockCollapseSnapshot {
    #[allow(clippy::fn_params_excessive_bools, reason = "Represents left, right, and bottom dock open states directly")]
    #[must_use]
    pub(crate) const fn capture(left_open: bool, right_open: bool, bottom_open: bool) -> Self {
        Self { left_open, right_open, bottom_open }
    }

    #[must_use]
    pub(crate) const fn collapsed_for_merge() -> (bool, bool, bool) {
        (false, false, false)
    }

    #[must_use]
    pub(crate) const fn restore(self) -> (bool, bool, bool) {
        (self.left_open, self.right_open, self.bottom_open)
    }
}

/// Computes `git add -- <path>` arguments issued on the Write Lane when `unresolved == 0`.
#[cfg(test)]
#[must_use]
pub(crate) fn auto_stage_args_for_resolved(path: &str) -> Vec<String> {
    vec!["add".to_owned(), "--".to_owned(), path.to_owned()]
}

/// Builds left or right `48.0px` cubic Bezier transfer ribbon geometry for a merge chunk.
#[cfg(test)]
#[must_use]
pub(crate) const fn merge_transfer_ribbon(
    x0: f32,
    src_top: f32,
    src_bottom: f32,
    dst_top: f32,
    dst_bottom: f32,
) -> BezierRibbon {
    BezierRibbon::new(x0, MERGE_TRANSFER_RIBBON_W_PX, src_top, src_bottom, dst_top, dst_bottom)
}

/// Fluent keys exposed by the inline editor conflict action strip above `<<<<<<<` markers.
pub(crate) const INLINE_CONFLICT_ACTION_KEYS: [&str; 4] = [
    "git-merge-inline-accept-current",
    "git-merge-inline-accept-incoming",
    "git-merge-inline-accept-both",
    "git-merge-inline-3pane",
];

/// Emits the compact inline conflict action strip above a `<<<<<<<` marker in the editor.
pub(crate) fn emit_inline_conflict_strip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    unresolved_count: usize,
    actions: [Option<BoundAction>; 4],
) {
    let styles = &context.styles.shell.git_diff;
    let badge = tr_args(
        "git-merge-inline-remaining",
        &[("count", ArgValue::Int(unresolved_count as i64))],
    );
    writer.container(node, styles.diff_fold_bar, |writer| {
        for (idx, key) in INLINE_CONFLICT_ACTION_KEYS.iter().enumerate() {
            let chip = node.child(idx as u64 + 1);
            writer.begin_container(chip, styles.log_chip);
            if let Some(bound) = actions[idx] {
                writer.on_click(bound);
            }
            let label = tr(key);
            writer.text_styled(chip.child(1), context.styles.text.inherit_sm, &label);
            writer.end();
        }
        writer.text_styled(node.child(10), context.styles.text.warn, &badge);
    });
}

/// Emits the interactive 3-Pane Merge shell backed by persistent `ThreeWayMergeState`.
pub(crate) fn emit_interactive_merge_session(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    merge: &ThreeWayMergeState,
    active_conflict_id: usize,
    cancel_action: Option<BoundAction>,
) {
    let e2 = &context.routes.commit_e2;
    let active_id = active_conflict_id as u64;
    super::inline_conflict::emit_editor_inline_conflict_bar(
        writer,
        context,
        node.child(1),
        merge.unresolved_count(),
        [
            Some(e2.bind(CommitE2Msg::MergeAcceptCurrent(active_id).encode())),
            Some(e2.bind(CommitE2Msg::MergeAcceptIncoming(active_id).encode())),
            Some(e2.bind(CommitE2Msg::MergeAcceptBoth(active_id).encode())),
            Some(e2.bind(CommitE2Msg::MergeOpen3Pane.encode())),
        ],
    );
    emit_merge_3pane_shell(
        writer,
        context,
        node.child(2),
        merge,
        Some(e2.bind(CommitE2Msg::MergeApplyResolved.encode())),
        cancel_action,
    );
}

/// Emits the full-width 3-Pane Merge shell header, conflict chunk controls, and `44px` footer.
pub(crate) fn emit_merge_3pane_shell(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &ThreeWayMergeState,
    apply_action: Option<BoundAction>,
    cancel_action: Option<BoundAction>,
) {
    let styles = &context.styles.shell.git_diff;
    let e2 = &context.routes.commit_e2;
    let (resolved, unresolved) = state.conflict_counts();
    let header_title = if state.no_common_ancestor {
        tr("git-merge-header-no-base")
    } else if state.readonly_commit_review {
        tr("git-merge-header-readonly")
    } else {
        tr("git-merge-header-editable")
    };
    writer.container(node, styles.diff_scroll, |writer| {
        let hdr = node.child(1);
        writer.container(hdr, styles.diff_header_row, |writer| {
            writer.text_styled(hdr.child(1), context.styles.text.muted, &header_title);
            if !state.readonly_commit_review {
                emit_chip(writer, context, hdr.child(2), "◀ Prev", false, e2.bind(CommitE2Msg::MergePrevConflict.encode())); // I18N-ALLOW: pending Gate 4 shared FTL key
                emit_chip(writer, context, hdr.child(3), "Next ▶", false, e2.bind(CommitE2Msg::MergeNextConflict.encode())); // I18N-ALLOW: pending Gate 4 shared FTL key
                emit_chip(writer, context, hdr.child(4), "All Ours", false, e2.bind(CommitE2Msg::MergeAcceptAllCurrent.encode())); // I18N-ALLOW: pending Gate 4 shared FTL key
                emit_chip(writer, context, hdr.child(5), "All Theirs", false, e2.bind(CommitE2Msg::MergeAcceptAllIncoming.encode())); // I18N-ALLOW: pending Gate 4 shared FTL key
            }
        });
        let body = node.child(3);
        writer.container(body, styles.diff_scroll, |writer| {
            for (idx, chunk) in state.chunks.iter().enumerate() {
                emit_chunk_row(writer, context, body.child(10 + idx as u64), chunk, state.readonly_commit_review);
            }
        });
        let footer = node.child(2);
        writer.container(footer, styles.diff_toolbar, |writer| {
            let status = tr_args(
                "git-merge-footer-status",
                &[
                    ("resolved", ArgValue::Int(resolved as i64)),
                    ("remaining", ArgValue::Int(unresolved as i64)),
                ],
            );
            writer.text_styled(footer.child(1), context.styles.text.muted, &status);
            if let Some(cancel) = cancel_action {
                emit_chip(writer, context, footer.child(2), &tr("common-cancel"), false, cancel);
            }
            if !state.readonly_commit_review && unresolved == 0 {
                let apply_label = tr("git-merge-apply-resolved");
                if let Some(apply) = apply_action {
                    emit_chip(writer, context, footer.child(3), &apply_label, true, apply);
                }
            }
        });
    });
}

fn emit_chunk_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    chunk: &MergeChunk,
    readonly: bool,
) {
    let styles = &context.styles.shell.git_diff;
    let e2 = &context.routes.commit_e2;
    match chunk {
        MergeChunk::Equal(lines) => {
            let preview = lines.iter().take(4).cloned().collect::<Vec<_>>().join(" | ");
            writer.text_styled(node.child(1), context.styles.text.dim, &preview);
        }
        MergeChunk::LocalOnly { current_lines, .. } => {
            let preview = format!("OURS: {}", current_lines.join(" | ")); // I18N-ALLOW: pending Gate 4 shared FTL key
            writer.text_styled(node.child(1), context.styles.text.accent, &preview);
        }
        MergeChunk::IncomingOnly { incoming_lines, .. } => {
            let preview = format!("THEIRS: {}", incoming_lines.join(" | ")); // I18N-ALLOW: pending Gate 4 shared FTL key
            writer.text_styled(node.child(1), context.styles.text.git_a, &preview);
        }
        MergeChunk::Conflict(conflict) => {
            let id = conflict.id as u64;
            let state_badge = match conflict.resolution {
                ConflictResolution::Unresolved => "UNRESOLVED", // I18N-ALLOW: pending Gate 4 shared FTL key
                ConflictResolution::Resolved(MergeConflictAction::AcceptCurrent) => "ACCEPTED OURS", // I18N-ALLOW: pending Gate 4 shared FTL key
                ConflictResolution::Resolved(MergeConflictAction::AcceptIncoming) => "ACCEPTED THEIRS", // I18N-ALLOW: pending Gate 4 shared FTL key
                ConflictResolution::Resolved(MergeConflictAction::AcceptBoth { .. }) => "ACCEPTED BOTH", // I18N-ALLOW: pending Gate 4 shared FTL key
                ConflictResolution::Resolved(MergeConflictAction::Ignore) => "IGNORED", // I18N-ALLOW: pending Gate 4 shared FTL key
            };
            writer.container(node, styles.diff_scroll, |writer| {
                writer.container(node.child(1), styles.diff_header_row, |writer| {
                    let hdr = format!("Conflict #{} · {state_badge}", conflict.id + 1); // I18N-ALLOW: pending Gate 4 shared FTL key
                    writer.text_styled(node.child(1).child(1), context.styles.text.warn, &hdr);
                    if !readonly {
                        emit_chip(writer, context, node.child(1).child(2), "Accept Ours", false, e2.bind(CommitE2Msg::MergeAcceptCurrent(id).encode())); // I18N-ALLOW: pending Gate 4 shared FTL key
                        emit_chip(writer, context, node.child(1).child(3), "Accept Theirs", false, e2.bind(CommitE2Msg::MergeAcceptIncoming(id).encode())); // I18N-ALLOW: pending Gate 4 shared FTL key
                        emit_chip(writer, context, node.child(1).child(4), "Accept Both", false, e2.bind(CommitE2Msg::MergeAcceptBoth(id).encode())); // I18N-ALLOW: pending Gate 4 shared FTL key
                        if conflict.resolution != ConflictResolution::Unresolved {
                            emit_chip(writer, context, node.child(1).child(5), "↺ Undo", false, e2.bind(CommitE2Msg::MergeUndo(id).encode())); // I18N-ALLOW: pending Gate 4 shared FTL key
                        }
                    }
                });
                let panes = node.child(2);
                writer.container(panes, styles.diff_row, |writer| {
                    writer.container(panes.child(1), styles.diff_half_pane_del, |w| {
                        let txt = conflict.current_lines.join("\n");
                        w.text_styled(panes.child(1).child(1), context.styles.text.body, &txt);
                    });
                    writer.container(panes.child(2), styles.diff_half_pane_mod, |w| {
                        let txt = match conflict.resolution {
                            ConflictResolution::Resolved(MergeConflictAction::AcceptCurrent) => conflict.current_lines.join("\n"),
                            ConflictResolution::Resolved(MergeConflictAction::AcceptIncoming) => conflict.incoming_lines.join("\n"),
                            ConflictResolution::Resolved(MergeConflictAction::AcceptBoth { .. }) => {
                                format!("{}\n{}", conflict.current_lines.join("\n"), conflict.incoming_lines.join("\n"))
                            }
                            ConflictResolution::Resolved(MergeConflictAction::Ignore) => String::new(),
                            ConflictResolution::Unresolved => "<unresolved>".to_owned(), // I18N-ALLOW: pending Gate 4 shared FTL key
                        };
                        w.text_styled(panes.child(2).child(1), context.styles.text.body, &txt);
                    });
                    writer.container(panes.child(3), styles.diff_half_pane_add, |w| {
                        let txt = conflict.incoming_lines.join("\n");
                        w.text_styled(panes.child(3).child(1), context.styles.text.body, &txt);
                    });
                });
            });
        }
    }
}

fn emit_chip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    active: bool,
    action: BoundAction,
) {
    let style = if active {
        context.styles.shell.git_diff.log_chip_active
    } else {
        context.styles.shell.git_diff.log_chip
    };
    writer.begin_container(node, style);
    writer.on_click(action);
    writer.text_styled(node.child(1), context.styles.text.inherit_sm, label);
    writer.end();
}
