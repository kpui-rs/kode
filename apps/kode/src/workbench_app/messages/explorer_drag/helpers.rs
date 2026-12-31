// @author kongweiguang
#![deny(unsafe_code)]

//! Validation and user-feedback helpers for Explorer drag-and-drop and Cut+Paste transfers.

use std::path::Path;

use kode_core::i18n::ArgValue;

use super::WorkbenchState;
use crate::explorer::ops::{
    DropRejectReason, ExplorerMenuAction, ExplorerPasteOutcome, is_same_or_descendant,
};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::feedback;
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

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
        DropRejectReason::SameParentNoOp { .. } => tr("explorer-drag-same-parent"),
        DropRejectReason::NoActiveDrag => String::new(),
    }
}

/// Clears all transient Explorer drag mirrors atomically so overlays never linger stale.
pub(super) fn clear_drag_mirrors() {
    use crate::workbench_app::emit::project::explorer::{
        set_drag_active_mirror, set_drag_copy_mirror, set_drag_ghost_mirror,
        set_drag_hover_invalid_mirror,
    };
    set_drag_active_mirror(false);
    set_drag_copy_mirror(false);
    set_drag_hover_invalid_mirror(false);
    set_drag_ghost_mirror(None);
}

/// User-facing toast feedback emitted after a drag-and-drop move or copy batch finishes.
pub(super) enum DragCommitFeedback {
    Success(String),
    Warning(String),
}

/// Formats a concise `Success` (or `Warning` if partial source retained) drag commit toast.
pub(super) fn format_drag_commit_feedback(
    outcome: &crate::explorer::ops::DragDropOutcome,
    target_dir: &str,
    copy_mode: bool,
) -> Option<DragCommitFeedback> {
    if let Some(warning) = outcome.warnings.first() {
        return Some(DragCommitFeedback::Warning(warning.clone()));
    }
    let clean_dest = target_dir.trim().replace('\\', "/");
    let dest_trim = clean_dest.trim_matches('/');
    let dest_label = if dest_trim.is_empty() || dest_trim == "." {
        tr("explorer-drag-root-label")
    } else {
        dest_trim.to_owned()
    };
    let (count, single_path) = if copy_mode {
        (outcome.copied.len(), outcome.copied.first().map(String::as_str))
    } else {
        (
            outcome.rewrites.len(),
            outcome.rewrites.first().map(|rw| rw.new_path.as_str()),
        )
    };
    if count == 0 {
        return None;
    }
    let text = if count == 1 {
        let raw = single_path.unwrap_or("");
        let leaf = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
        let key = if copy_mode {
            "explorer-drag-copied-one"
        } else {
            "explorer-drag-moved-one"
        };
        tr_args(key, &[("name", ArgValue::Str(leaf))])
    } else {
        let key = if copy_mode {
            "explorer-drag-copied-batch"
        } else {
            "explorer-drag-moved-batch"
        };
        tr_args(
            key,
            &[
                ("count", ArgValue::Int(count as i64)),
                ("dest", ArgValue::Str(&dest_label)),
            ],
        )
    };
    Some(DragCommitFeedback::Success(text))
}

/// Publishes drag completion feedback to both toast notifications and `shell.notice`.
pub(super) fn notify_drag_committed(state: &mut WorkbenchState, feedback: DragCommitFeedback) {
    let (severity, text) = match feedback {
        DragCommitFeedback::Success(text) => (ToastSeverity::Success, text),
        DragCommitFeedback::Warning(text) => (ToastSeverity::Warning, text),
    };
    state.shell.notifications.push_bridged_notice(
        severity,
        &text,
        "Explorer",
        feedback::current_epoch_ms(),
    );
    state.shell.notice = Some(text);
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

/// Emits a crisp `Success` toast and notice displaying the copied file or directory path.
pub(super) fn notify_copied_path(state: &mut WorkbenchState, text: &str) {
    let msg = tr_args("explorer-copied-path", &[("path", ArgValue::Str(text))]);
    state.shell.notifications.push_bridged_notice(
        ToastSeverity::Success,
        &msg,
        "Explorer",
        feedback::current_epoch_ms(),
    );
    state.shell.notice = Some(msg);
}

/// Emits a localized `Error` toast and notice when an Explorer context-menu action fails.
pub(super) fn notify_explorer_error(
    state: &mut WorkbenchState,
    action: ExplorerMenuAction,
    target: &str,
    reason: &str,
) {
    let msg = match action {
        ExplorerMenuAction::RevealInFileManager => tr_args(
            "explorer-reveal-failed",
            &[
                ("path", ArgValue::Str(target)),
                ("reason", ArgValue::Str(reason)),
            ],
        ),
        ExplorerMenuAction::OpenInTerminal => tr_args(
            "explorer-open-terminal-failed",
            &[
                ("path", ArgValue::Str(target)),
                ("reason", ArgValue::Str(reason)),
            ],
        ),
        _ => format!("{target}: {reason}"),
    };
    state.shell.notifications.push_bridged_notice(
        ToastSeverity::Error,
        &msg,
        "Explorer",
        feedback::current_epoch_ms(),
    );
    state.shell.notice = Some(msg);
}

/// Transitions keyboard and dock focus cleanly from Explorer to the bottom Terminal panel.
pub(super) fn focus_terminal_from_explorer(state: &mut WorkbenchState) {
    state.shell.w6.explorer_tree_focused = false;
    state.shell.w6.explorer_filter_focused = false;
    state.shell.activate_panel(PanelId::Terminal);
    state.shell.panel_focus = Some(PanelId::Terminal);
    state.shell.active_input = ActiveInput::Terminal;
    crate::workbench_app::sync_terminal_geometry_for_state(state);
}

/// Opens or focuses a Terminal tab at `abs_dir`, reporting missing directories or spawn errors.
pub(super) fn apply_open_terminal_at(state: &mut WorkbenchState, abs_dir: &Path) {
    let display = kode_core::format_display_path(abs_dir);
    if !abs_dir.is_dir() {
        notify_explorer_error(
            state,
            ExplorerMenuAction::OpenInTerminal,
            &display,
            "directory does not exist",
        );
        return;
    }
    let cmd = state.shell.settings.terminal_shell.command();
    focus_terminal_from_explorer(state);
    let result = super::super::reduce::with_controller(state, |c| {
        c.terminal_slot_mut()
            .open_in_directory_preserving_root(cmd, abs_dir)
            .map(|_| ())
    });
    if let Err(err) = result {
        notify_explorer_error(state, ExplorerMenuAction::OpenInTerminal, &display, &err);
    }
}

/// Applies Explorer view-option menu actions (`sort_mode`, `folders_first`, `dotfiles`, `autoReveal`).
///
/// Centralizes state synchronization across controller, `ShellState`, and persisted JSONC so
/// every menu toggle triggers immediate re-sorting and survives restart.
pub(super) fn reduce_explorer_view_option(
    state: &mut WorkbenchState,
    tag: u64,
    payload: u64,
) -> Result<(), String> {
    use crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode;
    match tag {
        19 => apply_explorer_sort_mode(state, None),
        24 => apply_explorer_sort_mode(state, Some(ExplorerSortMode::from_payload(payload))),
        20 => {
            let mut next = None;
            super::super::reduce::with_controller(state, |c| {
                next = Some(c.toggle_explorer_dotfiles());
                Ok(())
            })?;
            if let Some(options) = next {
                state.shell.w6.explorer_view_options = options;
            }
            Ok(())
        }
        23 => {
            let next = !state.shell.settings.explorer_auto_reveal;
            let lit = if next { "true" } else { "false" };
            if let Err(err) = state.shell.settings.apply_jsonc_update("explorer.autoReveal", lit) {
                state.shell.notice = Some(err);
            }
            state.shell.settings.explorer_auto_reveal = next;
            if next {
                super::super::explorer_click::auto_reveal_active_file(state);
            }
            Ok(())
        }
        25 => {
            let mut next = None;
            super::super::reduce::with_controller(state, |c| {
                next = Some(c.toggle_explorer_folders_first());
                Ok(())
            })?;
            if let Some(options) = next {
                state.shell.w6.explorer_view_options = options;
                state.shell.settings.explorer_folders_first = options.folders_first;
                let lit = if options.folders_first { "true" } else { "false" };
                if let Err(err) = state.shell.settings.apply_jsonc_update("explorer.foldersFirst", lit) {
                    state.shell.notice = Some(err);
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Sets or toggles Explorer sort mode across controller, `ShellState`, and persisted JSONC.
fn apply_explorer_sort_mode(
    state: &mut WorkbenchState,
    explicit: Option<crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode>,
) -> Result<(), String> {
    let mut next = None;
    super::super::reduce::with_controller(state, |c| {
        next = Some(match explicit {
            Some(mode) => c.set_explorer_sort_mode(mode),
            None => c.toggle_explorer_sort_mode(),
        });
        Ok(())
    })?;
    if let Some(options) = next {
        state.shell.w6.explorer_view_options = options;
        state.shell.settings.explorer_sort_by = options.sort_mode;
        if let Err(err) = state
            .shell
            .settings
            .apply_jsonc_update("explorer.sortBy", options.sort_mode.json_literal())
        {
            state.shell.notice = Some(err);
        }
    }
    Ok(())
}
