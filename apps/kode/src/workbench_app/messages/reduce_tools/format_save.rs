// @author kongweiguang
#![deny(unsafe_code)]

//! Race-free Format-on-Save pipeline (`Format -> minimal diff -> Save`), selection range
//! formatting, and `Ctrl+Alt+L` entrypoint.

#[path = "ext_formatter.rs"]
mod ext_formatter;
#[path = "format_save_cursor.rs"]
mod cursor;
#[path = "json_format.rs"]
pub(crate) mod json_format;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::WorkbenchState;
use super::super::reduce::with_controller;
use self::cursor::{
    format_display_basename, has_explicit_formatter_override, map_cursor_after_format,
    push_format_toast,
};
use crate::workbench_app::services::notifications::ToastSeverity;
#[cfg(test)]
pub(crate) use self::ext_formatter::resolve_external_formatter;
pub(crate) use self::ext_formatter::{execute_formatter_process, run_external_formatter_bounded};

/// Hard ceiling for Format-on-Save so a slow or hung formatter never blocks saving.
pub(crate) const FORMAT_ON_SAVE_TIMEOUT: Duration = Duration::from_millis(1_500);

/// Generous bounded ceiling for manual asynchronous `Format Document` runs.
pub(crate) const FORMAT_DOCUMENT_TIMEOUT: Duration = Duration::from_millis(5_000);

/// 0-based inclusive-exclusive line/column range for `textDocument/rangeFormatting`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FormatRange {
    pub(crate) start_line: u64,
    pub(crate) start_col: u64,
    pub(crate) end_line: u64,
    pub(crate) end_col: u64,
}

/// Outcome returned by one chained format-then-save execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FormatSaveOutcome {
    pub(crate) formatted: bool,
    pub(crate) applied_diff: bool,
    pub(crate) saved: bool,
    pub(crate) notice: Option<String>,
}

/// Computes the narrowest UTF-8-aligned byte replacement converting `old` into `new`.
#[must_use]
pub(crate) fn compute_minimal_diff<'a>(old: &str, new: &'a str) -> Option<(usize, usize, &'a str)> {
    if old == new {
        return None;
    }
    let old_b = old.as_bytes();
    let new_b = new.as_bytes();
    let mut prefix = 0_usize;
    let max_prefix = old_b.len().min(new_b.len());
    while prefix < max_prefix && old_b[prefix] == new_b[prefix] {
        prefix += 1;
    }
    while prefix > 0 && (!old.is_char_boundary(prefix) || !new.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let mut suffix = 0_usize;
    let max_suffix = (old_b.len() - prefix).min(new_b.len() - prefix);
    while suffix < max_suffix && old_b[old_b.len() - 1 - suffix] == new_b[new_b.len() - 1 - suffix]
    {
        suffix += 1;
    }
    while suffix > 0
        && (!old.is_char_boundary(old_b.len() - suffix)
            || !new.is_char_boundary(new_b.len() - suffix))
    {
        suffix -= 1;
    }
    Some((prefix, old_b.len() - suffix, &new[prefix..new_b.len() - suffix]))
}

/// Extracts the active editor selection as a `FormatRange` when non-empty.
#[must_use]
pub(crate) fn active_selection_format_range(state: &WorkbenchState) -> Option<FormatRange> {
    let controller = state.controller.try_borrow().ok()?;
    let (sel_start, sel_end) = controller.active_view_state().selection_range()?;
    if sel_end <= sel_start {
        return None;
    }
    let (source, _) = controller.active_document_snapshot()?;
    let (start_line, start_col) = byte_offset_to_line_col(&source, sel_start as usize);
    let (end_line, end_col) = byte_offset_to_line_col(&source, sel_end as usize);
    Some(FormatRange {
        start_line,
        start_col,
        end_line,
        end_col,
    })
}

fn byte_offset_to_line_col(source: &str, byte: usize) -> (u64, u64) {
    let mut safe = byte.min(source.len());
    while safe > 0 && !source.is_char_boundary(safe) {
        safe -= 1;
    }
    let prefix = &source[..safe];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() as u64;
    let col = prefix
        .rfind('\n')
        .map_or(prefix, |i| &prefix[i + 1..])
        .chars()
        .count() as u64;
    (line, col)
}

/// Executes the single-chain `Format (bounded) -> minimal diff -> Save` pipeline.
///
/// Guarantees that the file written to disk reflects formatted output with `is_dirty() == false`,
/// and that timeouts/errors/stale revisions still complete the safe save with a clear notice.
pub(crate) fn run_format_then_save<F>(
    state: &mut WorkbenchState,
    timeout: Duration,
    format_fn: F,
) -> Result<FormatSaveOutcome, String>
where
    F: FnOnce(&str, Option<&Path>, Duration, Arc<AtomicBool>) -> Result<String, String>
        + Send
        + 'static,
{
    let snapshot = state.controller.try_borrow().ok().and_then(|c| {
        let (source, rev) = c.active_document_snapshot()?;
        let root = c.workspace_root_path().to_path_buf();
        Some((source, rev, root))
    });
    let Some((source, base_rev, root)) = snapshot else {
        with_controller(state, |c| c.execute_command("kode.save"))?;
        return Ok(FormatSaveOutcome {
            formatted: false,
            applied_diff: false,
            saved: true,
            notice: None,
        });
    };

    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let source_for_worker = source.clone();
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("kode-format-on-save".to_owned())
        .spawn(move || {
            let res = format_fn(&source_for_worker, Some(&root), timeout, worker_cancel);
            let _ = tx.send(res);
        });

    let mut notice: Option<String> = None;
    let mut formatted = false;
    let mut applied_diff = false;

    match rx.recv_timeout(timeout) {
        Ok(Ok(formatted_text)) => {
            let current_rev = state
                .controller
                .try_borrow()
                .ok()
                .and_then(|c| c.active_document_snapshot().map(|(_, r)| r));
            if current_rev != Some(base_rev) {
                notice = Some("Format on save skipped: document changed; saved safely".to_owned());
            } else if let Some((start, end, replacement)) =
                compute_minimal_diff(&source, &formatted_text)
            {
                match apply_minimal_diff_to_active(
                    state,
                    start,
                    end,
                    replacement,
                    Some(&formatted_text),
                ) {
                    Ok(()) => {
                        formatted = true;
                        applied_diff = true;
                    }
                    Err(err) => {
                        notice = Some(format!("Format on save edit skipped ({err}); saved safely"));
                    }
                }
            } else {
                formatted = true;
            }
        }
        Ok(Err(err)) => {
            notice = Some(format!("Format on save failed ({err}); saved without formatting"));
        }
        Err(_) => {
            cancel.store(true, Ordering::Release);
            notice = Some(format!(
                "Format on save timed out ({} ms); saved without formatting",
                timeout.as_millis()
            ));
        }
    }

    with_controller(state, |c| c.execute_command("kode.save"))?;
    if let Some(msg) = &notice {
        state.shell.notice = Some(msg.clone());
    }
    Ok(FormatSaveOutcome {
        formatted,
        applied_diff,
        saved: true,
        notice,
    })
}

fn apply_minimal_diff_to_active(
    state: &mut WorkbenchState,
    start: usize,
    end: usize,
    replacement: &str,
    formatted_full: Option<&str>,
) -> Result<(), String> {
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let (source, rev) = controller
        .active_document_snapshot()
        .ok_or_else(|| "no active document".to_owned())?;
    let prev_cursor = controller.active_view_state().offset as usize;
    let range = kode_lsp::Utf8Range::new(
        byte_to_utf8_pos(&source, start),
        byte_to_utf8_pos(&source, end),
    )
    .map_err(|err| format!("invalid format range: {err:?}"))?;
    controller.apply_provisional_format_edits(rev, &[kode_lsp::TextEdit::new(range, replacement)])?;
    let next_cursor = map_cursor_after_format(
        &source,
        formatted_full,
        prev_cursor,
        start,
        end,
        replacement,
    );
    controller.set_active_cursor_offset_for_wrap(next_cursor as u64, None, None, 4);
    Ok(())
}

fn byte_to_utf8_pos(source: &str, byte: usize) -> kode_lsp::Utf8Position {
    let mut safe = byte.min(source.len());
    while safe > 0 && !source.is_char_boundary(safe) {
        safe -= 1;
    }
    let prefix = &source[..safe];
    let line = prefix.bytes().filter(|&b| b == b'\n').count();
    let col = prefix.rfind('\n').map_or(safe, |i| safe - (i + 1));
    kode_lsp::Utf8Position::new(line, col)
}

/// Handles `WorkbenchMsg::SaveActive` using the race-free Format-on-Save pipeline when enabled.
pub(super) fn save_active_with_optional_format(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.close_popup();
    let enabled = crate::workbench_app::lsp::real_ops::format_on_save_enabled(
        &state.shell.settings.jsonc_source,
    );
    if !enabled {
        return with_controller(state, |c| c.execute_command("kode.save"));
    }
    let resolved = state.controller.try_borrow().ok().and_then(|c| {
        let path = c.active_display_path()?;
        let tools = &c.plugin_snapshot().tools;
        crate::workbench_app::services::format_service::resolve_formatter_command_with_plugins(
            &state.shell.settings.jsonc_source,
            &path,
            Some(tools),
        )
    });
    if let Some((prog, args)) = resolved {
        let _ = run_format_then_save(
            state,
            FORMAT_ON_SAVE_TIMEOUT,
            move |src, cwd, timeout, cancel| {
                run_external_formatter_bounded(&prog, &args, cwd, src, timeout, cancel)
            },
        )?;
        return Ok(());
    }
    // No external formatter configured for this language; save safely without racing async LSP.
    with_controller(state, |c| c.execute_command("kode.save"))
}

/// Launches the matching external CLI formatter off the UI thread with stale-revision fencing,
/// falling back to the built-in pretty-formatter for strict `.json` when no external tool exists.
pub(crate) fn try_start_external_format_async(state: &mut WorkbenchState) -> bool {
    let info = state.controller.try_borrow().ok().and_then(|c| {
        let (source, rev) = c.active_document_snapshot()?;
        let path = c.active_display_path()?;
        let root = c.workspace_root_path().to_path_buf();
        let doc_id = c.active_document_id_raw();
        let tools = Arc::clone(&c.plugin_snapshot().tools);
        Some((doc_id, source, rev, path, root, tools))
    });
    let Some((doc_id, source, base_rev, path, root, tools)) = info else {
        return false;
    };
    let resolved =
        crate::workbench_app::services::format_service::resolve_formatter_command_with_plugins(
            &state.shell.settings.jsonc_source,
            &path,
            Some(&tools),
        );
    let is_json = json_format::is_strict_json_path(&path);
    let use_builtin_json = is_json
        && match &resolved {
            None => true,
            Some((prog, _)) => {
                !has_explicit_formatter_override(&state.shell.settings.jsonc_source, "json", &tools)
                    && kode_lsp::resolve_lsp_executable(prog).is_none()
            }
        };
    if use_builtin_json {
        return try_format_json_builtin(state, &path, &source);
    }
    let Some((prog, args)) = resolved else {
        push_format_toast(
            state,
            ToastSeverity::Info,
            "No formatter configured for this language".to_owned(),
        );
        return true;
    };
    let request = crate::workbench_app::services::format_service::ExternalFormatRequest {
        doc_id,
        base_rev,
        source,
        program: prog,
        args,
        cwd: Some(root),
        timeout: FORMAT_DOCUMENT_TIMEOUT,
    };
    let start_res = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())
        .and_then(|mut c| c.start_external_format_async(request));
    if let Err(err) = start_res {
        if is_json
            && !has_explicit_formatter_override(&state.shell.settings.jsonc_source, "json", &tools)
            && let Some((live_source, _)) = state
                .controller
                .try_borrow()
                .ok()
                .and_then(|c| c.active_document_snapshot())
        {
            return try_format_json_builtin(state, &path, &live_source);
        }
        push_format_toast(state, ToastSeverity::Error, err);
    }
    true
}

/// Pretty-formats a strict `.json` document in-process as one atomic undoable edit with toast feedback.
fn try_format_json_builtin(state: &mut WorkbenchState, path: &str, source: &str) -> bool {
    let name = format_display_basename(path);
    let tab_size = state.shell.settings.tab_size.max(1) as usize;
    match json_format::pretty_format_json(source, tab_size) {
        Ok(formatted) => match compute_minimal_diff(source, &formatted) {
            None => {
                push_format_toast(
                    state,
                    ToastSeverity::Info,
                    format!("Already formatted {name}"),
                );
            }
            Some((start, end, replacement)) => {
                match apply_minimal_diff_to_active(state, start, end, replacement, Some(&formatted))
                {
                    Ok(()) => push_format_toast(
                        state,
                        ToastSeverity::Success,
                        format!("Formatted {name}"),
                    ),
                    Err(err) => push_format_toast(state, ToastSeverity::Error, err),
                }
            }
        },
        Err(err) => {
            push_format_toast(state, ToastSeverity::Error, err);
        }
    }
    true
}

/// Drains a finished background external format result and applies it only if the revision matches.
pub(crate) fn poll_external_format(state: &mut WorkbenchState) -> bool {
    let result = state
        .controller
        .try_borrow_mut()
        .ok()
        .and_then(|mut c| c.poll_external_format_result());
    let Some(result) = result else {
        return false;
    };
    apply_external_format_result(state, result)
}

/// Applies one completed external format result, falling back to built-in JSON formatting when
/// an un-overridden external tool fails or returns empty stdout for strict `.json`.
fn apply_external_format_result(
    state: &mut WorkbenchState,
    result: crate::workbench_app::services::format_service::ExternalFormatResult,
) -> bool {
    let live = state.controller.try_borrow().ok().and_then(|c| {
        let (source, rev) = c.active_document_snapshot()?;
        let path = c.active_display_path()?;
        let tools = Arc::clone(&c.plugin_snapshot().tools);
        Some((c.active_document_id_raw(), rev, path, source, tools))
    });
    let Some((live_doc, live_rev, path, live_source, tools)) = live else {
        return false;
    };
    if (live_doc, live_rev) != (result.doc_id, result.base_rev) {
        return false;
    }
    let name = format_display_basename(&path);
    let can_fallback_json = json_format::is_strict_json_path(&path)
        && !has_explicit_formatter_override(&state.shell.settings.jsonc_source, "json", &tools);
    match result.outcome {
        Ok(formatted) if !(can_fallback_json && formatted.trim().is_empty()) => {
            match compute_minimal_diff(&result.source, &formatted) {
                Some((start, end, replacement)) => {
                    match apply_minimal_diff_to_active(state, start, end, replacement, Some(&formatted))
                    {
                        Ok(()) => push_format_toast(
                            state,
                            ToastSeverity::Success,
                            format!("Formatted {name}"),
                        ),
                        Err(err) => push_format_toast(state, ToastSeverity::Error, err),
                    }
                }
                None => push_format_toast(
                    state,
                    ToastSeverity::Info,
                    format!("Already formatted {name}"),
                ),
            }
        }
        Ok(_) => {
            return try_format_json_builtin(state, &path, &live_source);
        }
        Err(err) => {
            if can_fallback_json {
                return try_format_json_builtin(state, &path, &live_source);
            }
            push_format_toast(state, ToastSeverity::Error, err);
        }
    }
    true
}

/// Handles `Ctrl+Alt+L` / `Shift+Alt+F` / Settings formatting with non-blocking CLI fallback.
pub(crate) fn format_selection_or_document(state: &mut WorkbenchState) -> bool {
    let range = active_selection_format_range(state);
    let lsp_can_format = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.lsp_supports_document_formatting());
    if lsp_can_format {
        if let Some(r) = range {
            let start = kode_lsp::Utf8Position::new(r.start_line as usize, r.start_col as usize);
            let end = kode_lsp::Utf8Position::new(r.end_line as usize, r.end_col as usize);
            if let Ok(utf8_range) = kode_lsp::Utf8Range::new(start, end) {
                return crate::workbench_app::input::diff_lsp_events::handle_format_range(
                    state,
                    utf8_range,
                );
            }
        }
        return crate::workbench_app::input::diff_lsp_events::handle_format_document(state);
    }
    try_start_external_format_async(state)
}

#[cfg(test)]
#[path = "format_save_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "format_save_e2e_tests.rs"]
mod e2e_tests;
