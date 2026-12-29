// @author kongweiguang
#![deny(unsafe_code)]

//! Race-free Format-on-Save pipeline (`Format -> minimal diff -> Save`), selection range
//! formatting, and `Ctrl+Alt+L` entrypoint.

#[path = "ext_formatter.rs"]
mod ext_formatter;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::WorkbenchState;
use super::super::reduce::with_controller;
#[cfg(test)]
pub(crate) use self::ext_formatter::resolve_external_formatter;
pub(crate) use self::ext_formatter::run_external_formatter_bounded;

/// Hard ceiling for Format-on-Save so a slow or hung formatter never blocks saving.
pub(crate) const FORMAT_ON_SAVE_TIMEOUT: Duration = Duration::from_millis(1_500);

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
                match apply_minimal_diff_to_active(state, start, end, replacement) {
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
) -> Result<(), String> {
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let (source, rev) = controller
        .active_document_snapshot()
        .ok_or_else(|| "no active document".to_owned())?;
    let range = kode_lsp::Utf8Range::new(
        byte_to_utf8_pos(&source, start),
        byte_to_utf8_pos(&source, end),
    )
    .map_err(|err| format!("invalid format range: {err:?}"))?;
    controller.apply_provisional_format_edits(rev, &[kode_lsp::TextEdit::new(range, replacement)])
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
    let path_opt = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_display_path());
    if let Some(path) = path_opt
        && let Some((prog, args)) =
            crate::workbench_app::services::format_service::resolve_formatter_command(
                &state.shell.settings.jsonc_source,
                &path,
            )
    {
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

/// Handles `Ctrl+Alt+L` / `Shift+Alt+F` formatting with selection range awareness and CLI fallback.
pub(crate) fn format_selection_or_document(state: &mut WorkbenchState) -> bool {
    let range = active_selection_format_range(state);
    let lsp_running = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.lsp_is_running());
    if lsp_running {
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
    let info = state.controller.try_borrow().ok().and_then(|c| {
        let (source, _rev) = c.active_document_snapshot()?;
        let path = c.active_display_path()?;
        let root = c.workspace_root_path().to_path_buf();
        Some((source, path, root))
    });
    let Some((source, path, root)) = info else {
        return false;
    };
    let Some((prog, args)) =
        crate::workbench_app::services::format_service::resolve_formatter_command(
            &state.shell.settings.jsonc_source,
            &path,
        )
    else {
        state.shell.notice = Some("No formatter configured for this language".to_owned());
        return true;
    };
    let cancel = Arc::new(AtomicBool::new(false));
    match run_external_formatter_bounded(
        &prog,
        &args,
        Some(&root),
        &source,
        FORMAT_ON_SAVE_TIMEOUT,
        cancel,
    ) {
        Ok(formatted) => {
            if let Some((start, end, replacement)) = compute_minimal_diff(&source, &formatted) {
                match apply_minimal_diff_to_active(state, start, end, replacement) {
                    Ok(()) => state.shell.notice = Some(format!("Formatted with {prog}")),
                    Err(err) => state.shell.notice = Some(err),
                }
            } else {
                state.shell.notice = Some(format!("Already formatted ({prog})"));
            }
        }
        Err(err) => state.shell.notice = Some(err),
    }
    true
}

#[cfg(test)]
#[path = "format_save_tests.rs"]
mod tests;
