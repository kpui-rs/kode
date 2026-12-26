// @author kongweiguang
#![deny(unsafe_code)]

//! Inline Find & Replace state machine and revision-validated Replace / Replace All handlers.

use kode_buffer::SearchDirection;
use kode_core::i18n::ArgValue;

use super::super::{MOD_CONTROL, MOD_SHIFT, VK_BACK, VK_ESCAPE, VK_RETURN, VK_TAB};
use super::VK_F3;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

/// Self-contained inline Find & Replace session state (`Ctrl+F` and `Ctrl+H`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FindReplaceState {
    pub(crate) open: bool,
    pub(crate) replace_open: bool,
    pub(crate) focus_replace: bool,
    pub(crate) session_id: u64,
    pub(crate) query: String,
    pub(crate) replacement: String,
    pub(crate) case_sensitive: bool,
    pub(crate) whole_word: bool,
    pub(crate) regex: bool,
    pub(crate) in_selection: bool,
    pub(crate) selection_scope: Option<(u64, u64)>,
    pub(crate) match_status: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) match_revision: Option<u64>,
    pub(crate) match_view_raw: Option<u64>,
    pub(crate) match_lines: Vec<u64>,
}

impl FindReplaceState {
    /// Opens the find-only bar and rotates `session_id` to fence stale async pastes.
    #[allow(
        dead_code,
        reason = "Called by Integration Owner once FindReplaceState is hosted in ShellState"
    )]
    pub(crate) fn open_find(&mut self) {
        self.open = true;
        self.replace_open = false;
        self.focus_replace = false;
        self.error = None;
        self.match_revision = None;
        self.match_view_raw = None;
        self.session_id = self.session_id.wrapping_add(1);
    }

    /// Opens the expanded find-and-replace bar (`Ctrl+H`) and rotates `session_id`.
    #[allow(
        dead_code,
        reason = "Called by Integration Owner once FindReplaceState is hosted in ShellState"
    )]
    pub(crate) fn open_replace(&mut self) {
        self.open = true;
        self.replace_open = true;
        self.focus_replace = false;
        self.error = None;
        self.match_revision = None;
        self.match_view_raw = None;
        self.session_id = self.session_id.wrapping_add(1);
    }

    /// Closes the bar and invalidates pending clipboard requests targeting this session.
    pub(crate) fn close(&mut self) {
        if self.open {
            self.session_id = self.session_id.wrapping_add(1);
        }
        self.open = false;
        self.replace_open = false;
        self.focus_replace = false;
        self.in_selection = false;
        self.selection_scope = None;
        self.match_status = None;
        self.error = None;
        self.match_revision = None;
        self.match_view_raw = None;
        self.match_lines.clear();
    }

    /// Returns packed option flag bits (`1` = case-sensitive, `2` = whole-word, `4` = regex).
    pub(crate) const fn option_bits(&self) -> u8 {
        let mut bits = 0_u8;
        if self.case_sensitive {
            bits |= 1;
        }
        if self.whole_word {
            bits |= 2;
        }
        if self.regex {
            bits |= 4;
        }
        bits
    }

    /// Toggles case sensitivity and clears stale error status.
    #[allow(
        dead_code,
        reason = "Bound to Find & Replace chip click by Integration Owner"
    )]
    pub(crate) fn toggle_case_sensitive(&mut self) {
        self.case_sensitive = !self.case_sensitive;
        self.error = None;
        self.match_revision = None;
        self.match_view_raw = None;
        self.match_lines.clear();
    }

    /// Toggles whole-word matching and clears stale error status.
    #[allow(
        dead_code,
        reason = "Bound to Find & Replace chip click by Integration Owner"
    )]
    pub(crate) fn toggle_whole_word(&mut self) {
        self.whole_word = !self.whole_word;
        self.error = None;
        self.match_revision = None;
        self.match_view_raw = None;
        self.match_lines.clear();
    }

    /// Prefills single-line selections as `query`, or scopes multi-line selections as Find-in-Selection.
    pub(crate) fn prefill_from_selection(&mut self, selected: &str, scope: (u64, u64)) {
        if selected.is_empty() {
            return;
        }
        if !selected.contains('\n') && !selected.contains('\r') && selected.chars().count() <= 200 {
            self.query = selected.to_owned();
            self.in_selection = false;
            self.selection_scope = None;
        } else {
            self.in_selection = true;
            self.selection_scope = Some((scope.0.min(scope.1), scope.0.max(scope.1)));
        }
        self.error = None;
        self.match_revision = None;
        self.match_view_raw = None;
        self.match_lines.clear();
    }

    /// Toggles Find-in-Selection scoping to `current_sel`.
    pub(crate) fn toggle_in_selection(&mut self, current_sel: Option<(u64, u64)>) {
        if self.in_selection {
            self.in_selection = false;
            self.selection_scope = None;
        } else if let Some((s, e)) = current_sel
            && s != e
        {
            self.in_selection = true;
            self.selection_scope = Some((s.min(e), s.max(e)));
        }
        self.error = None;
        self.match_revision = None;
        self.match_view_raw = None;
        self.match_lines.clear();
    }

    /// Toggles regex matching and clears stale error status.
    #[allow(
        dead_code,
        reason = "Bound to Find & Replace chip click by Integration Owner"
    )]
    pub(crate) fn toggle_regex(&mut self) {
        self.regex = !self.regex;
        self.error = None;
        self.match_revision = None;
        self.match_view_raw = None;
        self.match_lines.clear();
    }

    /// Switches keyboard focus between query and replacement inputs when Replace is open.
    pub(crate) fn toggle_focus_field(&mut self) {
        if self.replace_open {
            self.focus_replace = !self.focus_replace;
        }
    }

    /// Returns a mutable reference to whichever input field owns typing.
    pub(crate) fn active_field_mut(&mut self) -> &mut String {
        if self.replace_open && self.focus_replace {
            &mut self.replacement
        } else {
            &mut self.query
        }
    }

    /// Mirrors core open/query/status fields into `Wave6ShellState` for legacy emitters.
    pub(crate) fn sync_to_w6(&self, state: &mut WorkbenchState) {
        state.shell.w6.find_open = self.open;
        state.shell.w6.find_query.clone_from(&self.query);
        state.shell.w6.find_case_sensitive = self.case_sensitive;
        state
            .shell
            .w6
            .find_match_status
            .clone_from(&self.match_status);
    }
}

/// Routes keyboard events for the inline Find & Replace bar.
#[allow(
    dead_code,
    reason = "Invoked by Integration Owner when FindReplaceState is hosted in ShellState"
)]
pub(crate) fn handle_find_replace_key(
    state: &mut WorkbenchState,
    find: &mut FindReplaceState,
    virtual_key: u32,
    exact_mods: u16,
) -> bool {
    match virtual_key {
        VK_ESCAPE => {
            find.close();
            find.sync_to_w6(state);
            state.shell.active_input = ActiveInput::Editor;
            true
        }
        VK_TAB if find.replace_open => {
            find.toggle_focus_field();
            true
        }
        VK_BACK => {
            let popped = find.active_field_mut().pop().is_some();
            if popped && !find.focus_replace {
                let _ = run_find_with_state(state, find, SearchDirection::Forward);
            }
            find.sync_to_w6(state);
            popped
        }
        VK_RETURN if exact_mods == (MOD_CONTROL | MOD_SHIFT) && find.replace_open => {
            replace_all_with_state(state, find)
        }
        VK_RETURN if exact_mods == MOD_CONTROL && find.replace_open => {
            replace_current_with_state(state, find)
        }
        VK_RETURN | VK_F3 => {
            let dir = if exact_mods == MOD_SHIFT {
                SearchDirection::Backward
            } else {
                SearchDirection::Forward
            };
            run_find_with_state(state, find, dir)
        }
        _ => false,
    }
}

/// Appends filtered text to the focused Find or Replace input field and refreshes matches.
#[allow(
    dead_code,
    reason = "Invoked by Integration Owner when FindReplaceState owns text input"
)]
pub(crate) fn handle_find_replace_text(
    state: &mut WorkbenchState,
    find: &mut FindReplaceState,
    text: &str,
) -> bool {
    let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
    if filtered.is_empty() {
        return false;
    }
    find.active_field_mut().push_str(&filtered);
    find.error = None;
    let handled = if find.focus_replace {
        true
    } else {
        run_find_with_state(state, find, SearchDirection::Forward)
    };
    find.sync_to_w6(state);
    handled
}

/// Executes one option-aware find query and records the `(view, rev)` for safe replacement.
pub(crate) fn run_find_with_state(
    state: &mut WorkbenchState,
    find: &mut FindReplaceState,
    direction: SearchDirection,
) -> bool {
    if find.query.is_empty() {
        find.match_status = None;
        find.error = None;
        find.match_revision = None;
        find.match_view_raw = None;
        find.match_lines.clear();
        find.sync_to_w6(state);
        return true;
    }
    let query = find.query.clone();
    let option_bits = find.option_bits();
    let result = {
        let Ok(mut controller) = state.controller.try_borrow_mut() else {
            return false;
        };
        let identity = controller
            .active_document_identity()
            .map(|(view_id, rev)| (view_id.raw(), rev));
        let view_state = controller.active_view_state();
        let scope = find.in_selection.then_some(find.selection_scope).flatten();
        let match_lines = controller
            .find_match_lines_with_flags(&query, option_bits, scope, 64)
            .unwrap_or_default();
        let from = match (direction, scope) {
            (SearchDirection::Forward, Some((lo, hi))) => view_state
                .selection_range()
                .map_or(lo, |(_, end)| end.clamp(lo, hi)),
            (SearchDirection::Backward, Some((lo, hi))) => view_state
                .selection_range()
                .map_or(hi, |(start, _)| start.clamp(lo, hi)),
            (SearchDirection::Forward, None) => view_state
                .selection_range()
                .map_or(view_state.offset, |(_, end)| end),
            (SearchDirection::Backward, None) => view_state
                .selection_range()
                .map_or(view_state.offset, |(start, _)| start),
        };
        match controller.find_in_active_with_flags(&query, option_bits, from, direction) {
            Ok(Some((start, end, idx, total))) => {
                if let Some((lo, hi)) = scope
                    && (start < lo || end > hi)
                {
                    Ok((None, identity, match_lines))
                } else {
                    controller.select_byte_range(start, end);
                    state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
                    Ok((Some((idx, total)), identity, match_lines))
                }
            }
            Ok(None) => Ok((None, identity, match_lines)),
            Err(err) => Err(err),
        }
    };
    match result {
        Ok((Some((idx, total)), identity, match_lines)) => {
            find.match_status = Some(format!("{}/{total}", idx + 1));
            find.error = None;
            find.match_view_raw = identity.map(|(v, _)| v);
            find.match_revision = identity.map(|(_, r)| r);
            find.match_lines = match_lines;
        }
        Ok((None, identity, match_lines)) => {
            find.match_status = Some("0/0".to_string());
            find.error = None;
            find.match_view_raw = identity.map(|(v, _)| v);
            find.match_revision = identity.map(|(_, r)| r);
            find.match_lines = match_lines;
        }
        Err(err) => {
            find.match_status = None;
            find.error = Some(err);
            find.match_revision = None;
            find.match_view_raw = None;
            find.match_lines.clear();
        }
    }
    find.sync_to_w6(state);
    true
}

/// Replaces the currently selected match only if the document matches the searched `(view, rev)`.
pub(crate) fn replace_current_with_state(
    state: &mut WorkbenchState,
    find: &mut FindReplaceState,
) -> bool {
    let Some(expected_rev) = find.match_revision else {
        return run_find_with_state(state, find, SearchDirection::Forward);
    };
    let expected_view = find.match_view_raw;
    let query = find.query.clone();
    let replacement = find.replacement.clone();
    let option_bits = find.option_bits();
    let outcome = {
        let Ok(mut controller) = state.controller.try_borrow_mut() else {
            return false;
        };
        let Some((view_id, current_rev)) = controller.active_document_identity() else {
            return false;
        };
        if expected_view != Some(view_id.raw()) || current_rev != expected_rev {
            Err(tr("search-doc-changed"))
        } else {
            controller.replace_current_match_with_flags(
                &query,
                &replacement,
                option_bits,
                expected_rev,
            )
        }
    };
    match outcome {
        Ok(true) | Ok(false) => {
            find.error = None;
            run_find_with_state(state, find, SearchDirection::Forward)
        }
        Err(err) => {
            find.error = Some(err);
            find.sync_to_w6(state);
            true
        }
    }
}

/// Replaces all matches atomically in a SINGLE `UndoTree` step only at the searched `(view, rev)`.
pub(crate) fn replace_all_with_state(
    state: &mut WorkbenchState,
    find: &mut FindReplaceState,
) -> bool {
    let Some(expected_rev) = find.match_revision else {
        find.error = Some(tr("search-run-find-first"));
        find.sync_to_w6(state);
        return true;
    };
    let expected_view = find.match_view_raw;
    let query = find.query.clone();
    let replacement = find.replacement.clone();
    let option_bits = find.option_bits();
    let outcome = {
        let Ok(mut controller) = state.controller.try_borrow_mut() else {
            return false;
        };
        let Some((view_id, current_rev)) = controller.active_document_identity() else {
            return false;
        };
        if expected_view != Some(view_id.raw()) || current_rev != expected_rev {
            Err(tr("search-doc-changed"))
        } else {
            controller
                .replace_all_atomic_with_flags(&query, &replacement, option_bits, expected_rev)
                .map(|count| (count, controller.active_document_identity()))
        }
    };
    match outcome {
        Ok((count, next_identity)) => {
            find.error = None;
            find.match_view_raw = next_identity.map(|(v, _)| v.raw());
            find.match_revision = next_identity.map(|(_, r)| r);
            find.match_status = Some(tr_args(
                "search-replaced-count",
                &[("count", ArgValue::Int(count as i64))],
            ));
            state.shell.notice = Some(tr_args(
                "search-replaced-count-undo",
                &[("count", ArgValue::Int(count as i64))],
            ));
        }
        Err(err) => {
            find.error = Some(err);
        }
    }
    find.sync_to_w6(state);
    true
}

#[cfg(test)]
#[path = "find_replace_tests.rs"]
mod tests;
