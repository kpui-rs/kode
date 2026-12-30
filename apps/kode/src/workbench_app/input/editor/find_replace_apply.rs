// @author kongweiguang
#![deny(unsafe_code)]

//! Revision-fenced Replace and Replace All application for the inline Find & Replace bar.

use kode_buffer::SearchDirection;
use kode_core::i18n::ArgValue;

use super::find_replace::{FindReplaceState, run_find_with_state};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchState;
/// Replaces the currently selected match only if the document matches the searched `(view, rev)`.
pub(crate) fn replace_current_with_state(
    state: &mut WorkbenchState,
    find: &mut FindReplaceState,
) -> bool {
    if find.match_revision.is_none() && !find.query.is_empty() {
        let _ = run_find_with_state(state, find, SearchDirection::Forward);
    }
    let Some(expected_rev) = find.match_revision else {
        if find.error.is_none() {
            find.error = Some(tr("search-run-find-first"));
            find.sync_to_w6(state);
            return true;
        }
        return true;
    };
    let expected_view = find.match_view_raw;
    let query = find.query.clone();
    let replacement = find.replacement.clone();
    let option_bits = find.option_bits();
    let scope = find.in_selection.then_some(find.selection_scope).flatten();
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
            controller.replace_current_match_in_scope(
                &query,
                &replacement,
                option_bits,
                scope,
                expected_rev,
            )
        }
    };
    match outcome {
        Ok((_, next_scope)) => {
            find.selection_scope = next_scope;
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
    if find.match_revision.is_none() && !find.query.is_empty() {
        let _ = run_find_with_state(state, find, SearchDirection::Forward);
    }
    let Some(expected_rev) = find.match_revision else {
        if find.error.is_none() {
            find.error = Some(tr("search-run-find-first"));
        }
        find.sync_to_w6(state);
        return true;
    };
    let expected_view = find.match_view_raw;
    let query = find.query.clone();
    let replacement = find.replacement.clone();
    let option_bits = find.option_bits();
    let scope = find.in_selection.then_some(find.selection_scope).flatten();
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
                .replace_all_atomic_in_scope(&query, &replacement, option_bits, scope, expected_rev)
                .map(|(count, next_scope)| (count, next_scope, controller.active_document_identity()))
        }
    };
    match outcome {
        Ok((count, next_scope, next_identity)) => {
            find.selection_scope = next_scope;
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
