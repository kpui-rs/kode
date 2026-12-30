// @author kongweiguang
#![deny(unsafe_code)]

//! Toast feedback, formatter override checks, and line-preserving cursor mapping for formatting.

use super::super::WorkbenchState;
use super::super::super::feedback::current_epoch_ms;
use crate::workbench_app::services::notifications::ToastSeverity;

/// Emits a toast with explicit severity and updates `shell.notice` without duplicate bridging.
pub(super) fn push_format_toast(state: &mut WorkbenchState, severity: ToastSeverity, message: String) {
    state.shell.notifications.push_bridged_notice(
        severity,
        &message,
        "Formatter",
        current_epoch_ms(),
    );
    state.shell.notice = Some(message);
}

/// Returns the filename portion of a slash- or backslash-delimited path.
pub(super) fn format_display_basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Returns `true` when the user or an enabled plugin explicitly configured a formatter for `lang`.
pub(super) fn has_explicit_formatter_override(
    jsonc_source: &str,
    lang: &str,
    tools: &kode_lsp::DynamicToolCatalog,
) -> bool {
    let cfg = crate::workbench_app::shell_state::lsp_config::FormatterConfig::hydrate_from_jsonc(
        jsonc_source,
    );
    cfg.overrides.contains_key(lang) || tools.formatter_for_language(lang, None).is_some()
}

/// Maps a caret byte offset across a formatting diff while preserving the cursor line when the
/// caret lies inside a multi-line replacement block (for example pretty-formatting JSON).
pub(super) fn map_cursor_after_format(
    old_source: &str,
    new_source: Option<&str>,
    cursor: usize,
    start: usize,
    end: usize,
    replacement: &str,
) -> usize {
    if cursor <= start {
        return cursor;
    }
    if cursor >= end {
        let delta = replacement.len() as isize - (end - start) as isize;
        return (cursor as isize + delta).max(0) as usize;
    }
    if let Some(target) = new_source {
        let (line, col_bytes) = byte_offset_to_line_col_bytes(old_source, cursor);
        return line_col_bytes_to_offset(target, line, col_bytes);
    }
    start.saturating_add(replacement.len())
}

fn byte_offset_to_line_col_bytes(source: &str, byte: usize) -> (usize, usize) {
    let mut safe = byte.min(source.len());
    while safe > 0 && !source.is_char_boundary(safe) {
        safe -= 1;
    }
    let prefix = &source[..safe];
    let line = prefix.bytes().filter(|&b| b == b'\n').count();
    let col = prefix.rfind('\n').map_or(safe, |i| safe - (i + 1));
    (line, col)
}

fn line_col_bytes_to_offset(source: &str, target_line: usize, target_col: usize) -> usize {
    let mut line_start = 0_usize;
    let mut cur_line = 0_usize;
    while cur_line < target_line {
        let Some(rel) = source.get(line_start..).and_then(|s| s.find('\n')) else {
            break;
        };
        line_start += rel + 1;
        cur_line += 1;
    }
    let line_end = source
        .get(line_start..)
        .and_then(|s| s.find('\n'))
        .map_or(source.len(), |rel| line_start + rel);
    let content_end = source
        .get(line_start..line_end)
        .and_then(|s| s.strip_suffix('\r').map(|_| line_end.saturating_sub(1)))
        .unwrap_or(line_end);
    let mut offset = line_start
        .saturating_add(target_col)
        .min(content_end)
        .min(source.len());
    while offset > line_start && !source.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}
