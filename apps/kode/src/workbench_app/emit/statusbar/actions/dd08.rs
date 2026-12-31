// @author kongweiguang
#![deny(unsafe_code)]

//! DD-08 handlers for conflict resolution, permanent delete confirmation, EOL rewrite, and
//! split Reopen/Save-with-Encoding workflows routed through `StatusbarMsg`.

use kode_buffer::{LineEnding, TextEncoding};
use kode_core::i18n::ArgValue;

use super::super::pickers::{
    ENCODING_OPTIONS, EOL_OPTIONS, EncodingPickerMode, ExternalConflictBannerState,
};
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::messages::WorkbenchState;

/// Rewrites the active buffer's line endings through an undoable transaction.
pub(super) fn apply_eol_choice(state: &mut WorkbenchState, idx: u8) {
    use crate::workbench_app::messages::feedback::current_epoch_ms;
    use crate::workbench_app::services::notifications::ToastSeverity;

    state.shell.statusbar_picker.close();
    let Some(target) = line_ending_from_index(idx) else {
        let label = EOL_OPTIONS.get(idx as usize).copied().unwrap_or("unknown");
        let msg = tr_args(
            "statusbar-eol-unsupported",
            &[("label", ArgValue::Str(label))],
        );
        state
            .shell
            .notifications
            .push_bridged_notice(ToastSeverity::Warning, &msg, "Editor", current_epoch_ms());
        state.shell.notice = Some(msg);
        return;
    };
    let label = EOL_OPTIONS[idx as usize];
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| c.convert_active_line_ending_undoable(target));
    let (severity, msg) = match result {
        Ok(true) => (
            ToastSeverity::Success,
            tr_args("statusbar-eol-switched", &[("label", ArgValue::Str(label))]),
        ),
        Ok(false) => (
            ToastSeverity::Info,
            tr_args("statusbar-eol-switched", &[("label", ArgValue::Str(label))]),
        ),
        Err(err) => (
            ToastSeverity::Error,
            tr_args("statusbar-eol-failed", &[("err", ArgValue::Str(&err))]),
        ),
    };
    state
        .shell
        .notifications
        .push_bridged_notice(severity, &msg, "Editor", current_epoch_ms());
    state.shell.notice = Some(msg);
}

/// Dispatches legacy `SetEncoding` through the lossy-guarded Save-with-Encoding pipeline.
///
/// Preserves existing callers that expect `SetEncoding` to update the active file's encoding while
/// keeping explicit `ReopenWithEncoding` separated on its own message tag.
pub(super) fn apply_encoding_for_mode(state: &mut WorkbenchState, idx: u8) {
    apply_save_with_encoding(state, idx);
}

/// Switches the Encoding picker between Reopen and Save modes and clears stale prompts.
pub(super) fn set_encoding_mode(state: &mut WorkbenchState, mode: EncodingPickerMode) {
    let picker = &mut state.shell.statusbar_picker;
    picker.encoding_mode = mode;
    picker.clear_encoding_confirm();
}

/// Cancels any active dirty-reopen or lossy-save confirmation prompt.
pub(super) fn cancel_encoding_confirm(state: &mut WorkbenchState) {
    state.shell.statusbar_picker.clear_encoding_confirm();
}

/// Re-decodes the active file using the chosen encoding, guarding unsaved edits first.
pub(super) fn apply_reopen_with_encoding(state: &mut WorkbenchState, idx: u8) {
    let Some(target) = text_encoding_from_index(idx) else {
        unsupported_encoding_notice(state, idx);
        return;
    };
    let is_dirty = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.is_active_document_dirty());
    if is_dirty {
        let picker = &mut state.shell.statusbar_picker;
        picker.encoding_mode = EncodingPickerMode::Reopen;
        picker.encoding_dirty_confirm = true;
        picker.encoding_lossy_warning = false;
        picker.pending_reopen_encoding = Some(idx);
        picker.pending_lossy_encoding = None;
        return;
    }
    execute_reopen(state, idx, target);
}

/// Confirms discarding unsaved edits to reopen the file with the queued encoding.
pub(super) fn confirm_reopen_dirty_encoding(state: &mut WorkbenchState) {
    let Some(idx) = state.shell.statusbar_picker.pending_reopen_encoding else {
        state.shell.statusbar_picker.clear_encoding_confirm();
        return;
    };
    let Some(target) = text_encoding_from_index(idx) else {
        unsupported_encoding_notice(state, idx);
        return;
    };
    execute_reopen(state, idx, target);
}

/// Saves the active file using the chosen encoding, warning before any lossy substitution.
pub(super) fn apply_save_with_encoding(state: &mut WorkbenchState, idx: u8) {
    let Some(target) = text_encoding_from_index(idx) else {
        unsupported_encoding_notice(state, idx);
        return;
    };
    let lossy = state
        .controller
        .try_borrow()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|c| c.check_encoding_lossy_for_active(target));
    match lossy {
        Ok(true) => {
            let picker = &mut state.shell.statusbar_picker;
            picker.encoding_mode = EncodingPickerMode::Save;
            picker.encoding_lossy_warning = true;
            picker.encoding_dirty_confirm = false;
            picker.pending_lossy_encoding = Some(idx);
            picker.pending_reopen_encoding = None;
        }
        Ok(false) => execute_save_with_encoding(state, idx, target),
        Err(err) => {
            state.shell.statusbar_picker.close();
            state.shell.notice = Some(tr_args(
                "statusbar-encoding-failed",
                &[("err", ArgValue::Str(&err))],
            ));
        }
    }
}

/// Confirms a lossy Save-with-Encoding operation after the user explicitly acknowledged the warning.
pub(super) fn confirm_lossy_save_encoding(state: &mut WorkbenchState) {
    let Some(idx) = state.shell.statusbar_picker.pending_lossy_encoding else {
        state.shell.statusbar_picker.clear_encoding_confirm();
        return;
    };
    let Some(target) = text_encoding_from_index(idx) else {
        unsupported_encoding_notice(state, idx);
        return;
    };
    execute_save_with_encoding(state, idx, target);
}

/// Refreshes the projected external-conflict banner from the active document's conflict state.
pub(crate) fn sync_conflict_banner(state: &mut WorkbenchState) {
    let banner = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_external_conflict_banner())
        .map(|b| ExternalConflictBannerState {
            display_name: b.display_name,
            disk_bytes: b.disk_bytes,
            local_bytes: b.local_bytes,
            byte_delta: b.byte_delta,
        });
    state.shell.statusbar_picker.conflict_banner = banner;
}

/// Opens the side-by-side Disk vs Local diff for the active document's external conflict.
pub(super) fn handle_conflict_compare(state: &mut WorkbenchState) {
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| c.open_active_external_conflict_diff());
    if let Err(err) = result {
        state.shell.notice = Some(err);
    }
}

/// Reloads the disk version for the active document's external conflict and clears the banner.
pub(super) fn handle_conflict_reload_disk(state: &mut WorkbenchState) {
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| c.resolve_active_external_conflict_reload_disk());
    sync_conflict_banner(state);
    state.shell.notice = Some(match result {
        Ok(()) => "Reloaded disk version and cleared external conflict".to_string(),
        Err(err) => err,
    });
}

/// Overwrites disk with the local buffer for the active conflict and clears the banner.
pub(super) fn handle_conflict_keep_mine(state: &mut WorkbenchState) {
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| c.resolve_active_external_conflict_keep_mine());
    sync_conflict_banner(state);
    state.shell.notice = Some(match result {
        Ok(()) => "Saved your buffer over the external file change".to_string(),
        Err(err) => err,
    });
}

/// Saves the local buffer to a unique sibling copy and clears the active conflict banner.
pub(super) fn handle_conflict_save_as(state: &mut WorkbenchState) {
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| c.resolve_active_external_conflict_save_as_copy());
    sync_conflict_banner(state);
    state.shell.notice = Some(match result {
        Ok(rel) => format!("Saved local buffer copy as {rel}"),
        Err(err) => err,
    });
}

/// Hides the conflict banner visually while keeping the conflict snapshot intact for safety.
pub(super) fn handle_conflict_dismiss(state: &mut WorkbenchState) {
    state.shell.statusbar_picker.conflict_banner = None;
}

/// Executes the explicitly confirmed second-stage permanent delete and refreshes workspace state.
pub(super) fn handle_permanent_delete_confirm(state: &mut WorkbenchState) {
    let Some(pending) = state.shell.statusbar_picker.permanent_delete_confirm.take() else {
        return;
    };
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| {
            c.confirm_permanent_delete(&pending.path, pending.is_dir, pending.expected_gen)
        });
    state.shell.notice = Some(match result {
        Ok(path) => format!("Permanently deleted {path}"),
        Err(err) => err,
    });
}

/// Cancels the second-stage permanent delete modal without touching disk.
pub(super) fn handle_permanent_delete_cancel(state: &mut WorkbenchState) {
    state.shell.statusbar_picker.permanent_delete_confirm = None;
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        c.explorer_ops_mut().state_mut().cancel_trash();
    }
}

fn execute_reopen(state: &mut WorkbenchState, idx: u8, target: TextEncoding) {
    let label = ENCODING_OPTIONS[idx as usize];
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| c.reopen_active_with_encoding(target));
    state.shell.statusbar_picker.close();
    sync_conflict_banner(state);
    state.shell.notice = Some(match result {
        Ok(()) => format!("Reopened file with {label}"),
        Err(err) => tr_args(
            "statusbar-encoding-failed",
            &[("err", ArgValue::Str(&err))],
        ),
    });
}

fn execute_save_with_encoding(state: &mut WorkbenchState, idx: u8, target: TextEncoding) {
    let label = ENCODING_OPTIONS[idx as usize];
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| c.save_active_with_encoding(target));
    state.shell.statusbar_picker.close();
    sync_conflict_banner(state);
    state.shell.notice = Some(match result {
        Ok(_) => tr_args(
            "statusbar-encoding-switched",
            &[("label", ArgValue::Str(label))],
        ),
        Err(err) => tr_args(
            "statusbar-encoding-failed",
            &[("err", ArgValue::Str(&err))],
        ),
    });
}

fn unsupported_encoding_notice(state: &mut WorkbenchState, idx: u8) {
    state.shell.statusbar_picker.close();
    let label = ENCODING_OPTIONS
        .get(idx as usize)
        .copied()
        .unwrap_or("unknown");
    state.shell.notice = Some(tr_args(
        "statusbar-encoding-switch-unsupported",
        &[("label", ArgValue::Str(label))],
    ));
}

/// Maps an `EOL_OPTIONS` index to its `LineEnding` variant.
pub(super) const fn line_ending_from_index(idx: u8) -> Option<LineEnding> {
    match idx {
        0 => Some(LineEnding::Lf),
        1 => Some(LineEnding::CrLf),
        _ => None,
    }
}

/// Maps an `ENCODING_OPTIONS` index to its `TextEncoding` variant.
pub(super) const fn text_encoding_from_index(idx: u8) -> Option<TextEncoding> {
    match idx {
        0 => Some(TextEncoding::Utf8),
        1 => Some(TextEncoding::Utf16Le),
        2 => Some(TextEncoding::Utf16Be),
        3 => Some(TextEncoding::Gbk),
        4 => Some(TextEncoding::Gb18030),
        5 => Some(TextEncoding::ShiftJis),
        _ => None,
    }
}
