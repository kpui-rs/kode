// @author kongweiguang
#![deny(unsafe_code)]

//! Wiring facade over `kode_editor::ime_clipboard` (`WP-ED-1c`):
//! - Tracks uncommitted `ImeCompositionState` strictly outside Undo history
//! - Plans smart whole-line `Ctrl+C` / `Ctrl+X` when the selection is empty
//! - Plans smart whole-line `Ctrl+V` inserting above the active line without splitting it

use std::cell::RefCell;
use std::ops::Range;

use kode_buffer::ByteOffset;
use kode_editor::ime_clipboard::{
    ClipboardEntry, ImeCompositionState, plan_copy_or_cut, plan_paste,
};

use crate::workbench_app::messages::WorkbenchState;

thread_local! {
    /// Remembers whether the most recent editor copy/cut originated as an entire-line payload
    /// so pasting it back onto an empty caret inserts cleanly above the active line.
    static LAST_LINE_CLIPBOARD: RefCell<Option<ClipboardEntry>> = const { RefCell::new(None) };
    /// Tracks structured uncommitted UTF-16 IME composition state outside Undo history.
    static ACTIVE_IME_STATE: RefCell<ImeCompositionState> = const { RefCell::new(ImeCompositionState::new()) };
}

/// Updates the tracked `ImeCompositionState` without mutating the document buffer or Undo stack.
pub(crate) fn sync_ime_composition(anchor_byte: usize, text: &str, cursor_utf16: Range<usize>) {
    ACTIVE_IME_STATE.with(|slot| {
        if let Ok(mut ime) = slot.try_borrow_mut() {
            if text.is_empty() {
                ime.cancel();
            } else {
                ime.update_preedit(anchor_byte, text, cursor_utf16);
            }
        }
    });
}

/// Returns whether the live `ImeCompositionState` currently holds uncommitted preedit text.
#[cfg(test)]
#[must_use]
pub(crate) fn is_ime_state_active() -> bool {
    ACTIVE_IME_STATE.with(|slot| slot.try_borrow().is_ok_and(|ime| ime.is_active()))
}

/// Executes smart copy (`Ctrl+C`) or cut (`Ctrl+X`): if no text is selected, captures the
/// entire active line (including newline) and records `is_entire_line` metadata for smart paste.
///
/// Returns `Some((clipboard_text, cut_range))` when handled.
pub(crate) fn smart_copy_or_cut(
    state: &WorkbenchState,
    is_cut: bool,
) -> Option<(String, Option<(u64, u64)>)> {
    let controller = state.controller.try_borrow().ok()?;
    let vs = controller.active_view_state();
    let doc_text = controller.active_buffer_text().ok()?;
    let sel_range = match vs.selection_range() {
        Some((s, e)) => (s as usize)..(e as usize),
        None => {
            let off = (vs.offset as usize).min(doc_text.len());
            off..off
        }
    };
    let plan = plan_copy_or_cut(&doc_text, &[sel_range], None);
    let entry = plan.entries.first()?.clone();
    let cut_range = if is_cut {
        plan.cut_ranges.first().map(|r| (r.start as u64, r.end as u64))
    } else {
        None
    };
    LAST_LINE_CLIPBOARD.with(|slot| {
        if let Ok(mut cached) = slot.try_borrow_mut() {
            *cached = entry.is_entire_line.then_some(entry);
        }
    });
    Some((plan.combined_text, cut_range))
}

/// Clears cached whole-line metadata when external clipboard text diverges from the cached copy.
#[must_use]
pub(crate) fn plan_smart_editor_paste(
    doc_text: &str,
    cursor_byte: usize,
    selection: Option<(usize, usize)>,
    incoming_text: &str,
) -> Option<(u64, u64, String, u64)> {
    let sel_range = match selection {
        Some((s, e)) if s < e => s..e,
        _ => cursor_byte..cursor_byte,
    };
    let cached_line = LAST_LINE_CLIPBOARD.with(|slot| {
        slot.try_borrow()
            .ok()
            .and_then(|c| c.clone())
            .filter(|entry| entry.is_entire_line && entry.text == incoming_text)
    });
    let entry = cached_line?;
    let edits = plan_paste(doc_text, &[sel_range], &[entry]);
    let edit = edits.into_iter().next()?;
    Some((
        edit.start_byte as u64,
        edit.end_byte as u64,
        edit.text,
        edit.caret_byte as u64,
    ))
}

/// Applies a planned whole-line paste atomically through the active controller's Undo history.
pub(crate) fn try_apply_smart_paste(state: &mut WorkbenchState, incoming_text: &str) -> bool {
    let (doc_text, cursor_byte, selection) = {
        let Ok(controller) = state.controller.try_borrow() else {
            return false;
        };
        let Ok(text) = controller.active_buffer_text() else {
            return false;
        };
        let vs = controller.active_view_state();
        let sel = vs.selection_range().map(|(s, e)| (s as usize, e as usize));
        (text, vs.offset as usize, sel)
    };
    let Some((start, end, payload, caret)) =
        plan_smart_editor_paste(&doc_text, cursor_byte, selection, incoming_text)
    else {
        return false;
    };
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    controller
        .edit_active_with_caret(ByteOffset(start), ByteOffset(end), &payload, caret)
        .is_ok()
}

/// Test helper clearing thread-local clipboard cache between isolated unit tests.
#[cfg(test)]
pub(crate) fn clear_cached_line_clipboard() {
    LAST_LINE_CLIPBOARD.with(|slot| {
        if let Ok(mut cached) = slot.try_borrow_mut() {
            *cached = None;
        }
    });
}
