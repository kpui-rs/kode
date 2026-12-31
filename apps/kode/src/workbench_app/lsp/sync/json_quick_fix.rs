// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-dependency built-in Quick Fix provider for live `.json` / `.jsonc` diagnostics.
//!
//! Resolves atomic, single-step undoable edits for trailing commas (`syntax-error`) and
//! safely removable single-line duplicate object properties (`duplicate-key`). When a
//! duplicate property spans multiple lines or shares a line with sibling members, the fix
//! selects the duplicate key range cleanly instead of risking invalid JSON mutations.

#[path = "json_quick_fix_menu.rs"]
mod menu;

pub(crate) use self::menu::collect_at_cursor;

use kode_buffer::ByteOffset;
use kode_lsp::HoverBlock;

use super::super::hover_query::DiagnosticHoverInfo;
use super::{
    JSON_CODE_DUPLICATE_KEY, JSON_CODE_SYNTAX_ERROR, JSON_DIAG_SOURCE, JsonFlavor,
    json_flavor_for_path,
};
use crate::workbench_app::emit::bottom::problems::collapse_diagnostic_message;
use crate::workbench_app::input::diff_lsp_events::async_navigation;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::feedback::current_epoch_ms;
use crate::workbench_app::services::notifications::ToastSeverity;

/// Diagnostic message substring emitted by `json_diag_parser` for trailing commas.
const TRAILING_COMMA_MSG: &str = "Trailing comma is not allowed in JSON";
/// User-facing action title for removing a strict JSON trailing comma.
pub(crate) const TITLE_REMOVE_TRAILING_COMMA: &str = "Remove trailing comma";
/// User-facing action title for deleting a single-line duplicate object property.
pub(crate) const TITLE_REMOVE_DUPLICATE_PROPERTY: &str = "Remove duplicate property";
/// User-facing action title when a duplicate property cannot be deleted as one line safely.
pub(crate) const TITLE_SELECT_DUPLICATE_KEY: &str = "Select duplicate key";

/// Compact diagnostic identity extracted from an open hover card before a jump clears it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HoverJsonHint {
    badge: String,
    message: String,
}

/// Resolved built-in JSON quick fix plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum JsonQuickFix {
    /// Applies one atomic byte-range replacement and restores the caret to `caret_offset`.
    Edit {
        title: &'static str,
        start_byte: usize,
        end_byte: usize,
        replacement: &'static str,
        caret_offset: usize,
    },
    /// Selects the duplicate key bytes when deleting the whole property is not provably safe.
    SelectKey {
        title: &'static str,
        start_byte: usize,
        end_byte: usize,
    },
}

/// Extracts a built-in JSON diagnostic hint from the currently open hover card, if present.
///
/// Captured before `open_location` runs so clicking `Quick Fix (Alt+Enter)` on a hover card
/// anchored away from the caret still resolves the exact hovered JSON diagnostic.
#[must_use]
pub(crate) fn active_hover_json_hint(state: &WorkbenchState) -> Option<HoverJsonHint> {
    let hover = state.lsp_bridge.active_hover()?;
    hover.card.blocks.iter().find_map(|block| match block {
        HoverBlock::DiagnosticBanner {
            code: Some(badge),
            message,
            ..
        } if badge.starts_with("json ") => Some(HoverJsonHint {
            badge: badge.clone(),
            message: message.clone(),
        }),
        _ => None,
    })
}

/// Resolves the best built-in JSON quick fix for `(caret_line_1based, caret_col_bytes)`.
///
/// Selection precedence:
/// 1. Exact span match at the caret (errors before warnings).
/// 2. Any fixable JSON diagnostic on `caret_line_1based` (errors before warnings).
/// 3. Optional `hover_hint` match when the hover card belonged to another line.
#[must_use]
pub(crate) fn resolve_json_quick_fix(
    source: &str,
    flavor: JsonFlavor,
    diagnostics: &[DiagnosticHoverInfo],
    caret_line_1based: u64,
    caret_col_bytes: u64,
    hover_hint: Option<&HoverJsonHint>,
) -> Option<JsonQuickFix> {
    let exact = diagnostics
        .iter()
        .filter(|d| {
            d.line == caret_line_1based
                && caret_col_bytes >= d.start_col
                && caret_col_bytes <= d.end_col
        })
        .min_by_key(|d| (std::cmp::Reverse(d.severity), d.start_col))
        .and_then(|d| plan_for_diagnostic(source, flavor, d));
    if exact.is_some() {
        return exact;
    }

    let on_line = diagnostics
        .iter()
        .filter(|d| d.line == caret_line_1based)
        .min_by_key(|d| (std::cmp::Reverse(d.severity), d.start_col))
        .and_then(|d| plan_for_diagnostic(source, flavor, d));
    if on_line.is_some() {
        return on_line;
    }

    let hint = hover_hint?;
    diagnostics
        .iter()
        .filter(|d| {
            d.source_code_badge().as_deref() == Some(hint.badge.as_str())
                && collapse_diagnostic_message(&d.message) == hint.message
        })
        .min_by_key(|d| (std::cmp::Reverse(d.severity), d.line, d.start_col))
        .and_then(|d| plan_for_diagnostic(source, flavor, d))
}

/// Applies a built-in JSON quick fix at the active caret or hovered JSON diagnostic.
///
/// Returns `false` when an external LSP is active, the active buffer is not JSON/JSONC, or no
/// built-in JSON quick fix applies so callers can fall back to external LSP code actions.
pub(crate) fn try_apply_at_cursor_or_hover(
    state: &mut WorkbenchState,
    hover_hint: Option<&HoverJsonHint>,
) -> bool {
    let fallback_hint = if hover_hint.is_none() {
        active_hover_json_hint(state)
    } else {
        None
    };
    let effective_hint = hover_hint.or(fallback_hint.as_ref());

    let plan = {
        let Ok(controller) = state.controller.try_borrow() else {
            return false;
        };
        if controller.lsp_is_running() {
            return false;
        }
        let Some((path, line, _col)) = controller.active_nav_location() else {
            return false;
        };
        let Some(flavor) = json_flavor_for_path(&path) else {
            return false;
        };
        let Some((source, _rev)) = controller.active_document_snapshot() else {
            return false;
        };
        let caret_byte = controller.active_view_state().offset;
        let line_start = line_start_byte(&source, line);
        let caret_col = caret_byte.saturating_sub(line_start as u64);
        let diags = controller.active_doc_diagnostics();
        resolve_json_quick_fix(&source, flavor, &diags, line, caret_col, effective_hint)
    };
    let Some(fix) = plan else {
        return false;
    };
    apply_quick_fix(state, fix)
}

pub(crate) fn apply_quick_fix(state: &mut WorkbenchState, fix: JsonQuickFix) -> bool {
    match fix {
        JsonQuickFix::Edit {
            title,
            start_byte,
            end_byte,
            replacement,
            caret_offset,
        } => {
            let result = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "editor controller busy".to_owned())
                .and_then(|mut controller| {
                    controller.apply_tracked_edit_non_coalescing(
                        ByteOffset(start_byte as u64),
                        ByteOffset(end_byte as u64),
                        replacement,
                        Some(caret_offset as u64),
                    )
                });
            match result {
                Ok(()) => {
                    async_navigation::clear_hover(state);
                    state.lsp_bridge.close_popups();
                    push_quick_fix_toast(
                        state,
                        ToastSeverity::Success,
                        format!("Applied Quick Fix: {title}"),
                    );
                }
                Err(err) => {
                    push_quick_fix_toast(state, ToastSeverity::Error, err);
                }
            }
            true
        }
        JsonQuickFix::SelectKey {
            title,
            start_byte,
            end_byte,
        } => {
            if let Ok(mut controller) = state.controller.try_borrow_mut() {
                controller.select_byte_range(start_byte as u64, end_byte as u64);
            }
            async_navigation::clear_hover(state);
            state.lsp_bridge.close_popups();
            push_quick_fix_toast(
                state,
                ToastSeverity::Info,
                format!("Quick Fix: {title}"),
            );
            true
        }
    }
}

fn push_quick_fix_toast(state: &mut WorkbenchState, severity: ToastSeverity, message: String) {
    state.shell.notifications.push_bridged_notice(
        severity,
        &message,
        "Quick Fix",
        current_epoch_ms(),
    );
    state.shell.notice = Some(message);
}

pub(crate) fn plan_for_diagnostic(
    source: &str,
    flavor: JsonFlavor,
    diag: &DiagnosticHoverInfo,
) -> Option<JsonQuickFix> {
    if diag.source.as_deref() != Some(JSON_DIAG_SOURCE) {
        return None;
    }
    let line_start = line_start_byte(source, diag.line);
    let start_byte = line_start.saturating_add(diag.start_col as usize);
    match diag.code.as_deref()? {
        JSON_CODE_SYNTAX_ERROR if diag.message.contains(TRAILING_COMMA_MSG) => {
            if source.as_bytes().get(start_byte) != Some(&b',') {
                return None;
            }
            Some(JsonQuickFix::Edit {
                title: TITLE_REMOVE_TRAILING_COMMA,
                start_byte,
                end_byte: start_byte + 1,
                replacement: "",
                caret_offset: start_byte,
            })
        }
        JSON_CODE_DUPLICATE_KEY => {
            let end_col = if diag.end_col == u64::MAX {
                return None;
            } else {
                diag.end_col as usize
            };
            let key_end = line_start.saturating_add(end_col).min(source.len());
            if start_byte >= key_end || source.as_bytes().get(start_byte) != Some(&b'"') {
                return None;
            }
            if let Some((del_start, del_end)) =
                compute_duplicate_property_delete_span(source, flavor, start_byte, key_end)
            {
                Some(JsonQuickFix::Edit {
                    title: TITLE_REMOVE_DUPLICATE_PROPERTY,
                    start_byte: del_start,
                    end_byte: del_end,
                    replacement: "",
                    caret_offset: del_start,
                })
            } else {
                Some(JsonQuickFix::SelectKey {
                    title: TITLE_SELECT_DUPLICATE_KEY,
                    start_byte,
                    end_byte: key_end,
                })
            }
        }
        _ => None,
    }
}

/// Computes an exact delete span for a standalone single-line duplicate object property.
///
/// Handles three safe shapes:
/// 1. Property ends with `,` followed by another member -> delete the full property line.
/// 2. Property ends with `,` directly before `}` in strict JSON -> delete from the previous
///    member's `,` through this line's content end so no trailing comma is introduced.
/// 3. Last property without `,` -> delete from the previous member's `,` through this line's
///    content end (preserving the preceding newline).
fn compute_duplicate_property_delete_span(
    source: &str,
    flavor: JsonFlavor,
    key_start: usize,
    key_end: usize,
) -> Option<(usize, usize)> {
    let bytes = source.as_bytes();
    let line_start = bytes[..key_start]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |idx| idx + 1);
    if !bytes[line_start..key_start]
        .iter()
        .all(|&b| b == b' ' || b == b'\t')
    {
        return None;
    }
    let line_end_raw = bytes[key_start..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(bytes.len(), |rel| key_start + rel);
    let has_lf = line_end_raw < bytes.len() && bytes[line_end_raw] == b'\n';
    let line_end_with_eol = if has_lf { line_end_raw + 1 } else { line_end_raw };
    let line_content_end = if line_end_raw > line_start && bytes[line_end_raw - 1] == b'\r' {
        line_end_raw - 1
    } else {
        line_end_raw
    };

    let mut pos = skip_hws(bytes, key_end, line_content_end);
    if bytes.get(pos) != Some(&b':') {
        return None;
    }
    pos = skip_hws(bytes, pos + 1, line_content_end);
    pos = skip_single_line_json_value(bytes, pos, line_content_end)?;
    pos = skip_hws(bytes, pos, line_content_end);

    let has_comma = bytes.get(pos) == Some(&b',');
    if has_comma {
        pos = skip_hws(bytes, pos + 1, line_content_end);
    }
    if pos != line_content_end {
        return None;
    }

    if has_comma {
        let next_non_ws = skip_ws(bytes, line_end_with_eol);
        let leaves_trailing_comma =
            flavor == JsonFlavor::Strict && bytes.get(next_non_ws) == Some(&b'}');
        if leaves_trailing_comma {
            let prev_comma = find_preceding_comma_only_ws(bytes, line_start)?;
            return Some((prev_comma, line_content_end));
        }
        return Some((line_start, line_end_with_eol));
    }

    let prev_comma = find_preceding_comma_only_ws(bytes, line_start)?;
    Some((prev_comma, line_content_end))
}

fn find_preceding_comma_only_ws(bytes: &[u8], mut pos: usize) -> Option<usize> {
    while pos > 0 {
        let b = bytes[pos - 1];
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            pos -= 1;
        } else if b == b',' {
            return Some(pos - 1);
        } else {
            return None;
        }
    }
    None
}

fn skip_hws(bytes: &[u8], mut pos: usize, limit: usize) -> usize {
    while pos < limit && matches!(bytes[pos], b' ' | b'\t') {
        pos += 1;
    }
    pos
}

fn skip_ws(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t' | b'\r' | b'\n') {
        pos += 1;
    }
    pos
}

/// Scans one complete JSON value strictly within `bytes[pos..limit]`, returning its end offset.
fn skip_single_line_json_value(bytes: &[u8], pos: usize, limit: usize) -> Option<usize> {
    let mut cur = skip_hws(bytes, pos, limit);
    let b = *bytes.get(cur)?;
    match b {
        b'"' => skip_json_string(bytes, cur, limit),
        b'{' | b'[' => {
            let mut stack = vec![b];
            cur += 1;
            while cur < limit {
                match bytes[cur] {
                    b'"' => cur = skip_json_string(bytes, cur, limit)?,
                    ch @ (b'{' | b'[') => {
                        stack.push(ch);
                        cur += 1;
                    }
                    b'}' => {
                        if stack.pop() != Some(b'{') {
                            return None;
                        }
                        cur += 1;
                        if stack.is_empty() {
                            return Some(cur);
                        }
                    }
                    b']' => {
                        if stack.pop() != Some(b'[') {
                            return None;
                        }
                        cur += 1;
                        if stack.is_empty() {
                            return Some(cur);
                        }
                    }
                    _ => cur += 1,
                }
            }
            None
        }
        b't' => bytes
            .get(cur..cur.saturating_add(4))
            .filter(|s| *s == b"true" && cur + 4 <= limit)
            .map(|_| cur + 4),
        b'f' => bytes
            .get(cur..cur.saturating_add(5))
            .filter(|s| *s == b"false" && cur + 5 <= limit)
            .map(|_| cur + 5),
        b'n' => bytes
            .get(cur..cur.saturating_add(4))
            .filter(|s| *s == b"null" && cur + 4 <= limit)
            .map(|_| cur + 4),
        b'-' | b'0'..=b'9' => {
            while cur < limit
                && matches!(
                    bytes[cur],
                    b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
                )
            {
                cur += 1;
            }
            Some(cur)
        }
        _ => None,
    }
}

fn skip_json_string(bytes: &[u8], start: usize, limit: usize) -> Option<usize> {
    let mut cur = start + 1;
    while cur < limit {
        match bytes[cur] {
            b'\\' => cur = cur.checked_add(2)?,
            b'"' => return Some(cur + 1),
            _ => cur += 1,
        }
    }
    None
}

fn line_start_byte(source: &str, line_1based: u64) -> usize {
    let target = line_1based.saturating_sub(1);
    if target == 0 {
        return 0;
    }
    let mut line = 0_u64;
    for (idx, b) in source.bytes().enumerate() {
        if b == b'\n' {
            line += 1;
            if line == target {
                return idx + 1;
            }
        }
    }
    source.len()
}
