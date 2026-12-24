// @author kongweiguang
#![deny(unsafe_code)]

//! Origin-validated clipboard paste and safe Cut acknowledgement handling.

use kode_buffer::SearchDirection;
use kpui::platform::PlatformCommand;

use super::super::filter::{editor_owns_input, normalize_multiline_text};
use super::super::{diff_toolbar_active, has_blocking_overlay, with_notice};
use super::run_find;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::overlays::PendingPasteTarget;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

/// Maximum single-line query length accepted into Find, Search, and Git Log Filter inputs.
const MAX_QUERY_BYTES: usize = 1024;

/// Captures the originating sink identity only when visible, focused, and unblocked.
pub(super) fn capture_paste_target(state: &WorkbenchState) -> Option<PendingPasteTarget> {
    if has_blocking_overlay(state) {
        return None;
    }
    let diff = diff_toolbar_active(state);
    let window_raw = state.window_id.raw();
    match state.shell.active_input {
        ActiveInput::Terminal
            if state
                .shell
                .is_panel_effectively_visible(PanelId::Terminal, diff) =>
        {
            let session_raw = state
                .controller
                .try_borrow()
                .ok()
                .and_then(|c| c.terminal_slot().active_session_raw())?;
            Some(PendingPasteTarget::Terminal {
                window_raw,
                session_raw,
            })
        }
        ActiveInput::Editor if editor_owns_input(state) => {
            let (view_id, revision, offset, selection_anchor) =
                state.controller.try_borrow().ok().and_then(|c| {
                    let (view_id, revision) = c.active_document_identity()?;
                    let view = c.active_view_state();
                    Some((view_id, revision, view.offset, view.selection_anchor))
                })?;
            Some(PendingPasteTarget::Editor {
                window_raw,
                view_raw: view_id.raw(),
                revision,
                offset,
                selection_anchor,
            })
        }
        ActiveInput::EditorFind
            if state.shell.w6.find_open && state.shell.is_editor_effectively_visible(diff) =>
        {
            Some(PendingPasteTarget::EditorFind { window_raw })
        }
        ActiveInput::GitLogFilter
            if state.shell.is_panel_effectively_visible(PanelId::Git, diff)
                && !state.shell.git_console
                && state.shell.git_filter_bar_open =>
        {
            Some(PendingPasteTarget::GitLogFilter { window_raw })
        }
        ActiveInput::Commit
            if state
                .shell
                .is_panel_effectively_visible(PanelId::Commit, diff) =>
        {
            Some(PendingPasteTarget::Commit { window_raw })
        }
        ActiveInput::Search
            if state
                .shell
                .is_panel_effectively_visible(PanelId::Search, diff) =>
        {
            Some(PendingPasteTarget::Search { window_raw })
        }
        _ => None,
    }
}

/// Routes pasted clipboard text only when window, focus, visibility, and overlay state match.
pub(in crate::workbench_app::input) fn handle_clipboard_text(
    state: &mut WorkbenchState,
    event_window_raw: u64,
    text: &str,
) -> bool {
    let matches_window = state
        .shell
        .w6
        .pending_paste
        .front()
        .is_some_and(|target| target_window_raw(*target) == event_window_raw);
    if !matches_window {
        return false;
    }
    let Some(target) = state.shell.w6.pending_paste.pop_front() else {
        return false;
    };
    let applied = if !text.is_empty() && !has_blocking_overlay(state) {
        dispatch_paste_target(state, target, text)
    } else {
        false
    };
    // Serialize queued rapid pastes so each captures the freshly updated revision and caret.
    if state.shell.w6.queued_pastes > 0 {
        state.shell.w6.queued_pastes -= 1;
        if let Some(next_target) = capture_paste_target(state)
            && state.window_id.is_defined()
        {
            state.shell.w6.pending_paste.push_back(next_target);
            state
                .pending_commands
                .push(PlatformCommand::RequestClipboardText {
                    window: state.window_id,
                });
        } else {
            state.shell.w6.queued_pastes = 0;
        }
    }
    applied
}

fn target_window_raw(target: PendingPasteTarget) -> u64 {
    match target {
        PendingPasteTarget::Editor { window_raw, .. }
        | PendingPasteTarget::Terminal { window_raw, .. }
        | PendingPasteTarget::EditorFind { window_raw }
        | PendingPasteTarget::GitLogFilter { window_raw }
        | PendingPasteTarget::Commit { window_raw }
        | PendingPasteTarget::Search { window_raw } => window_raw,
    }
}

fn dispatch_paste_target(
    state: &mut WorkbenchState,
    target: PendingPasteTarget,
    text: &str,
) -> bool {
    let diff = diff_toolbar_active(state);
    match target {
        PendingPasteTarget::Terminal { session_raw, .. }
            if state.shell.active_input == ActiveInput::Terminal
                && state
                    .shell
                    .is_panel_effectively_visible(PanelId::Terminal, diff) =>
        {
            let Ok(controller) = state.controller.try_borrow() else {
                return false;
            };
            if controller.terminal_slot().active_session_raw() != Some(session_raw) {
                return false;
            }
            controller.paste_terminal_async(text.to_string());
            true
        }
        PendingPasteTarget::Editor {
            view_raw,
            revision,
            offset,
            selection_anchor,
            ..
        } if editor_owns_input(state) => {
            paste_into_editor(state, view_raw, revision, offset, selection_anchor, text)
        }
        PendingPasteTarget::EditorFind { .. }
            if state.shell.active_input == ActiveInput::EditorFind
                && state.shell.w6.find_open
                && state.shell.is_editor_effectively_visible(diff) =>
        {
            if !append_bounded_query(&mut state.shell.w6.find_query, text) {
                return false;
            }
            run_find(state, SearchDirection::Forward)
        }
        PendingPasteTarget::GitLogFilter { .. }
            if state.shell.active_input == ActiveInput::GitLogFilter
                && state.shell.is_panel_effectively_visible(PanelId::Git, diff)
                && !state.shell.git_console
                && state.shell.git_filter_bar_open =>
        {
            if !append_bounded_query(&mut state.shell.w6.git_log_query, text) {
                return false;
            }
            let query = state.shell.w6.git_log_query.clone();
            with_notice(state, |c| c.git_log_mut().set_text_filter(&query))
        }
        PendingPasteTarget::Commit { .. }
            if state.shell.active_input == ActiveInput::Commit
                && state
                    .shell
                    .is_panel_effectively_visible(PanelId::Commit, diff) =>
        {
            let normalized = normalize_multiline_text(text);
            if normalized.is_empty() {
                return false;
            }
            state.shell.commit_message.push_str(&normalized);
            true
        }
        PendingPasteTarget::Search { .. }
            if state.shell.active_input == ActiveInput::Search
                && state
                    .shell
                    .is_panel_effectively_visible(PanelId::Search, diff) =>
        {
            if !append_bounded_query(&mut state.shell.search_query, text) {
                return false;
            }
            super::super::restart_search(state);
            true
        }
        _ => false,
    }
}

/// Appends filtered single-line text strictly within `MAX_QUERY_BYTES` on UTF-8 boundaries.
fn append_bounded_query(target: &mut String, text: &str) -> bool {
    let mut appended = false;
    for ch in text.chars().filter(|ch| !ch.is_control()) {
        if target.len().saturating_add(ch.len_utf8()) > MAX_QUERY_BYTES {
            break;
        }
        target.push(ch);
        appended = true;
    }
    appended
}

/// Revalidates editor view, revision, caret, and selection before inserting clipboard text.
fn paste_into_editor(
    state: &mut WorkbenchState,
    view_raw: u64,
    revision: u64,
    expected_offset: u64,
    expected_anchor: Option<u64>,
    text: &str,
) -> bool {
    let valid = state.controller.try_borrow().ok().is_some_and(|c| {
        let view = c.active_view_state();
        c.active_document_identity() == Some((kode_core::services::ViewId::new(view_raw), revision))
            && view.offset == expected_offset
            && view.selection_anchor == expected_anchor
    });
    if !valid {
        return false;
    }
    let normalized = normalize_multiline_text(text);
    if normalized.is_empty() {
        return false;
    }
    with_notice(state, |c| c.replace_selection_or_insert(&normalized))
}

/// Completes a deferred Cut only after confirmed clipboard success and exact target revalidation.
pub(in crate::workbench_app::input) fn handle_clipboard_write_result(
    state: &mut WorkbenchState,
    window_raw: u64,
    succeeded: bool,
) -> bool {
    let Some(target) = state.shell.w6.pending_cut.take() else {
        return false;
    };
    if target.window_raw != window_raw {
        return false;
    }
    if !succeeded {
        state.shell.notice = Some("剪贴板写入失败，已保留原选中文本".to_string());
        return true;
    }
    let valid = editor_owns_input(state)
        && state.controller.try_borrow().ok().is_some_and(|c| {
            c.active_document_identity()
                == Some((
                    kode_core::services::ViewId::new(target.view_raw),
                    target.revision,
                ))
                && c.active_view_state().selection_range() == Some((target.start, target.end))
        });
    if !valid {
        return false;
    }
    with_notice(state, |c| c.delete_forward_at_cursor().map(|_| ()))
}
