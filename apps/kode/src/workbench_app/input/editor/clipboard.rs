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
use crate::workbench_app::shell_state::{
    ActiveCenterSurface, ActiveInput, CenterSurfaceInputs, PanelId,
};

/// Maximum single-line query length accepted into Find, Search, and Git Log Filter inputs.
const MAX_QUERY_BYTES: usize = 1024;
/// Maximum commit-message length accepted via clipboard paste.
const MAX_COMMIT_BYTES: usize = 16 * 1024;
/// Maximum queued sequential paste targets retained before surfacing backpressure notice.
pub(super) const MAX_PENDING_PASTES: usize = 64;

/// Returns whether the center Editor surface owns input (excluding Preview and Diff).
pub(super) fn editor_surface_is_active(state: &WorkbenchState) -> bool {
    if has_blocking_overlay(state) {
        return false;
    }
    let (diff_active, has_preview_snapshot) =
        state.controller.try_borrow().map_or((true, true), |c| {
            (c.is_diff_toolbar_active(), c.has_preview_snapshot())
        });
    state.shell.active_center_surface(CenterSurfaceInputs {
        diff_active,
        has_preview_snapshot,
    }) == ActiveCenterSurface::Editor
        && state.shell.is_editor_effectively_visible(diff_active)
}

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
        ActiveInput::EditorFind if state.shell.w6.find_open && editor_surface_is_active(state) => {
            let view_raw = state
                .controller
                .try_borrow()
                .ok()
                .and_then(|c| c.active_view_id())
                .map(kode_core::services::ViewId::raw)?;
            Some(PendingPasteTarget::EditorFind {
                window_raw,
                view_raw,
                find_session_id: state.shell.w6.find_session_id,
            })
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
        ActiveInput::SearchInclude => Some(PendingPasteTarget::SearchAux { window_raw, field: 0 }),
        ActiveInput::SearchExclude => Some(PendingPasteTarget::SearchAux { window_raw, field: 1 }),
        ActiveInput::SearchReplace => Some(PendingPasteTarget::SearchAux { window_raw, field: 2 }),
        _ => None,
    }
}

/// Routes pasted clipboard text only when event window, focus, and visibility match.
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
    if applied
        && let PendingPasteTarget::Editor {
            window_raw,
            view_raw,
            revision,
            offset,
            selection_anchor,
        } = target
    {
        advance_next_editor_paste(
            state,
            window_raw,
            view_raw,
            revision,
            offset,
            selection_anchor,
        );
    }
    if let Some(next) = state.shell.w6.pending_paste.front().copied()
        && state.window_id.is_defined()
        && state.window_id.raw() == target_window_raw(next)
    {
        state
            .pending_commands
            .push(PlatformCommand::RequestClipboardText {
                window: state.window_id,
            });
    }
    applied
}

/// Advances the next queued paste only if it targeted the exact same editor snapshot.
fn advance_next_editor_paste(
    state: &mut WorkbenchState,
    prev_win: u64,
    prev_view: u64,
    prev_rev: u64,
    prev_offset: u64,
    prev_anchor: Option<u64>,
) {
    let Some(fresh) = state.controller.try_borrow().ok().and_then(|c| {
        let (view_id, rev) = c.active_document_identity()?;
        let view = c.active_view_state();
        Some((view_id.raw(), rev, view.offset, view.selection_anchor))
    }) else {
        return;
    };
    for entry in &mut state.shell.w6.pending_paste {
        if let PendingPasteTarget::Editor {
            window_raw,
            view_raw,
            revision,
            offset,
            selection_anchor,
        } = entry
            && *window_raw == prev_win
            && *view_raw == prev_view
            && *revision == prev_rev
            && *offset == prev_offset
            && *selection_anchor == prev_anchor
            && fresh.0 == prev_view
        {
            *revision = fresh.1;
            *offset = fresh.2;
            *selection_anchor = fresh.3;
        } else {
            break;
        }
    }
}

fn target_window_raw(target: PendingPasteTarget) -> u64 {
    match target {
        PendingPasteTarget::Editor { window_raw, .. }
        | PendingPasteTarget::Terminal { window_raw, .. }
        | PendingPasteTarget::EditorFind { window_raw, .. }
        | PendingPasteTarget::GitLogFilter { window_raw }
        | PendingPasteTarget::Commit { window_raw }
        | PendingPasteTarget::Search { window_raw }
        | PendingPasteTarget::SearchAux { window_raw, .. } => window_raw,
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
            let Ok(mut controller) = state.controller.try_borrow_mut() else {
                return false;
            };
            if controller.terminal_slot().is_find_open() {
                controller.terminal_slot_mut().append_find_query(text);
                return true;
            }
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
        PendingPasteTarget::EditorFind {
            view_raw,
            find_session_id,
            ..
        } => paste_into_find(state, view_raw, find_session_id, text),
        PendingPasteTarget::GitLogFilter { .. }
            if state.shell.active_input == ActiveInput::GitLogFilter
                && state.shell.is_panel_effectively_visible(PanelId::Git, diff)
                && !state.shell.git_console
                && !state.shell.branch_flow.w23.reflog_active
                && state.shell.git_filter_bar_open =>
        {
            if !append_bounded(
                &mut state.shell.w6.git_log_query,
                text,
                MAX_QUERY_BYTES,
                false,
            ) {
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
            paste_into_commit(state, text)
        }
        PendingPasteTarget::Search { .. }
            if state.shell.active_input == ActiveInput::Search
                && state
                    .shell
                    .is_panel_effectively_visible(PanelId::Search, diff) =>
        {
            if !append_bounded(&mut state.shell.search_query, text, MAX_QUERY_BYTES, false) {
                return false;
            }
            super::super::restart_search(state);
            true
        }
        PendingPasteTarget::SearchAux { field, .. } => paste_into_search_aux(state, field, text),
        _ => false,
    }
}

/// Pastes clipboard text into a modal Include/Exclude/Replace `SingleLineInput` field.
fn paste_into_search_aux(state: &mut WorkbenchState, field: u8, text: &str) -> bool {
    let input = match field {
        0 => &mut state.shell.w6.search_view.modal.include_input,
        1 => &mut state.shell.w6.search_view.modal.exclude_input,
        _ => &mut state.shell.w6.search_view.modal.replace_input,
    };
    let changed = input.paste(text);
    state.shell.w6.search_view.sync_inputs_to_specs();
    if changed && field != 2 {
        super::super::restart_search(state);
    }
    changed
}

/// Validates originating Find session and view before appending clipboard text to the query.
fn paste_into_find(
    state: &mut WorkbenchState,
    view_raw: u64,
    find_session_id: u64,
    text: &str,
) -> bool {
    if state.shell.active_input != ActiveInput::EditorFind
        || !state.shell.w6.find_open
        || state.shell.w6.find_session_id != find_session_id
        || !editor_surface_is_active(state)
    {
        return false;
    }
    let same_view = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_view_id())
        .is_some_and(|id| id.raw() == view_raw);
    if !same_view || !append_bounded(&mut state.shell.w6.find_query, text, MAX_QUERY_BYTES, false) {
        return false;
    }
    run_find(state, SearchDirection::Forward)
}

/// Rejects oversized commit-message pastes atomically rather than silently truncating history.
fn paste_into_commit(state: &mut WorkbenchState, text: &str) -> bool {
    let normalized = normalize_multiline_text(text);
    if normalized.is_empty() {
        return false;
    }
    if state
        .shell
        .commit_composer
        .text()
        .len()
        .saturating_add(normalized.len())
        > MAX_COMMIT_BYTES
    {
        state.shell.notice = Some(crate::workbench_app::i18n::tr(
            "editor-clipboard-commit-too-large",
        ));
        return true;
    }
    let _ = state.shell.commit_composer.push_text(&normalized, 0);
    state.shell.commit_message = state.shell.commit_composer.text().to_owned();
    state
        .amend_draft
        .mark_draft_edited(&state.shell.commit_message);
    true
}

/// Appends filtered text strictly within `limit` bytes on valid UTF-8 boundaries.
fn append_bounded(target: &mut String, text: &str, limit: usize, multiline: bool) -> bool {
    let source = if multiline {
        normalize_multiline_text(text)
    } else {
        text.chars().filter(|ch| !ch.is_control()).collect()
    };
    let mut appended = false;
    for ch in source.chars() {
        if target.len().saturating_add(ch.len_utf8()) > limit {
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
    if super::edit_entry::has_multi_cursors(state) {
        return super::edit_entry::dispatch_multicursor_command(
            state,
            kode_editor::multicursor::MultiCursorCommand::Paste(normalized),
            super::edit_entry::McDispatchFlags::LITERAL_ATOMIC,
        );
    }
    if super::ime_clipboard_wire::try_apply_smart_paste(state, &normalized) {
        return true;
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
        state.shell.notice = Some(crate::workbench_app::i18n::tr(
            "editor-clipboard-write-failed",
        ));
        return true;
    }
    let is_selection_cut = editor_owns_input(state)
        && state.controller.try_borrow().ok().is_some_and(|c| {
            c.active_document_identity()
                == Some((
                    kode_core::services::ViewId::new(target.view_raw),
                    target.revision,
                ))
                && c.active_view_state().selection_range() == Some((target.start, target.end))
        });
    let is_whole_line_cut = !is_selection_cut
        && editor_owns_input(state)
        && state.controller.try_borrow().ok().is_some_and(|c| {
            let vs = c.active_view_state();
            c.active_document_identity()
                == Some((
                    kode_core::services::ViewId::new(target.view_raw),
                    target.revision,
                ))
                && vs.selection_range().is_none()
                && vs.offset >= target.start
                && vs.offset <= target.end
                && target.start < target.end
        });
    if is_selection_cut {
        return with_notice(state, |c| c.delete_forward_at_cursor().map(|_| ()));
    }
    if is_whole_line_cut {
        return with_notice(state, |c| {
            c.edit_active_with_caret(
                kode_buffer::ByteOffset(target.start),
                kode_buffer::ByteOffset(target.end),
                "",
                target.start,
            )
        });
    }
    false
}
