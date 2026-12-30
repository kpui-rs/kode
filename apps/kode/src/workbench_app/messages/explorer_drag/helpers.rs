// @author kongweiguang
#![deny(unsafe_code)]

//! Validation and user-feedback helpers for Explorer drag-and-drop and Cut+Paste transfers.

use kode_core::i18n::ArgValue;

use super::WorkbenchState;
use crate::explorer::ops::{DropRejectReason, ExplorerPasteOutcome, is_same_or_descendant};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::feedback;
use crate::workbench_app::services::notifications::ToastSeverity;

/// Formats drag-and-drop rejection errors into localized user-facing copy (never raw `Debug`).
pub(super) fn format_drop_reject_reason(reason: &DropRejectReason) -> String {
    match reason {
        DropRejectReason::CycleIntoSelfOrDescendant { .. } => tr("explorer-drag-cycle"),
        DropRejectReason::Collision { destination } => {
            tr_args("explorer-drag-collision", &[("dest", ArgValue::Str(destination))])
        }
        DropRejectReason::StaleWorkspaceGeneration { .. } => tr("explorer-drag-stale"),
        DropRejectReason::RootProtected => tr("explorer-drag-root-protected"),
        DropRejectReason::InvalidDestination(_) => tr("explorer-drag-invalid-dest"),
        DropRejectReason::SameParentNoOp { .. } | DropRejectReason::NoActiveDrag => String::new(),
    }
}

/// Returns whether hovering `target_dir` is a valid drop destination for `sources`.
///
/// Mirrors `ExplorerDragState::validate_drop_target_mode` without touching the filesystem so
/// hover highlights stay pure and never stall UI frames on disk I/O.
#[must_use]
pub(crate) fn is_drop_target_valid(sources: &[String], target_dir: &str, copy_mode: bool) -> bool {
    if sources.is_empty() {
        return false;
    }
    let clean_dest = target_dir.trim().replace('\\', "/");
    let clean_dest = clean_dest.trim_matches('/');
    let clean_dest = if clean_dest == "." { "" } else { clean_dest };
    if clean_dest.split('/').any(|seg| seg == "..") {
        return false;
    }
    for raw in sources {
        let src = raw.trim().replace('\\', "/");
        let src = src.trim_matches('/');
        if src.is_empty() || is_same_or_descendant(src, clean_dest) {
            return false;
        }
        if !copy_mode && src.rsplit_once('/').map_or("", |(p, _)| p) == clean_dest {
            return false;
        }
    }
    true
}

/// Emits a non-destructive warning toast and status notice when a drop is rejected.
pub(super) fn notify_drag_rejected(state: &mut WorkbenchState, detail: &str) {
    let text = tr_args("explorer-drag-rejected", &[("reason", ArgValue::Str(detail))]);
    state.shell.notifications.push_bridged_notice(
        ToastSeverity::Warning,
        &text,
        "Explorer",
        feedback::current_epoch_ms(),
    );
    state.shell.notice = Some(text);
}

/// Reports paste completion or conflict warnings without claiming zero items were pasted.
pub(super) fn notify_paste_outcome(state: &mut WorkbenchState, outcome: &ExplorerPasteOutcome) {
    if outcome.applied.is_empty() && !outcome.conflicts.is_empty() {
        let reason = outcome.conflicts[0].as_str();
        let text = tr_args("explorer-drag-rejected", &[("reason", ArgValue::Str(reason))]);
        state.shell.notifications.push_bridged_notice(
            ToastSeverity::Warning,
            &text,
            "Explorer",
            feedback::current_epoch_ms(),
        );
        state.shell.notice = Some(text);
        return;
    }
    if !outcome.conflicts.is_empty() {
        let text = tr_args(
            "dialog-explorer-pasted",
            &[("count", ArgValue::Int(outcome.applied.len() as i64))],
        );
        let detail = format!("{text} ({})", outcome.conflicts[0]);
        state.shell.notifications.push_bridged_notice(
            ToastSeverity::Warning,
            &detail,
            "Explorer",
            feedback::current_epoch_ms(),
        );
        state.shell.notice = Some(detail);
        return;
    }
    if outcome.applied.is_empty() {
        state.shell.notice = Some(tr("explorer-drag-invalid-dest"));
        return;
    }
    state.shell.notice = Some(tr_args(
        "dialog-explorer-pasted",
        &[("count", ArgValue::Int(outcome.applied.len() as i64))],
    ));
}
