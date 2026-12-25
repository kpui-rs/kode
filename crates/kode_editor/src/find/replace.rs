// @author kongweiguang
#![deny(unsafe_code)]

//! Reverse-order atomic Replace and Replace All planner packaged as a single `UndoGroup`.

use super::matcher::{CompiledMatcher, FindError, MatchSpan};
use super::worker::{FindBarState, FindStatus};

/// Single byte-range replacement emitted inside an atomic `ReplacePlan`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplaceEdit {
    pub start_byte: usize,
    pub end_byte: usize,
    pub replacement: String,
}

/// Complete reverse-order edit batch safe to apply in one `UndoGroup`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplacePlan {
    /// Strictly descending by `start_byte` so sequential application never shifts earlier offsets.
    pub edits: Vec<ReplaceEdit>,
    pub replaced_count: usize,
    pub undo_group_label: String,
}

/// Plans replacing the single currently active match.
pub fn plan_replace_one(
    source: &str,
    matcher: &CompiledMatcher,
    state: &FindBarState,
) -> Result<Option<ReplacePlan>, FindError> {
    let Some(span) = state.active_match() else {
        return Ok(None);
    };
    let edit = build_edit(source, matcher, span, &state.replacement, state.options.preserve_case)?;
    Ok(Some(ReplacePlan {
        edits: vec![edit],
        replaced_count: 1,
        undo_group_label: "Replace".to_string(),
    }))
}

/// Plans replacing every retained match in reverse byte order as a single atomic `UndoGroup`.
///
/// Rejects execution while an async background scan is still running (`FindStatus::Scanning`)
/// to prevent inconsistent partial replacements on large files.
pub fn plan_replace_all(
    source: &str,
    matcher: &CompiledMatcher,
    state: &FindBarState,
) -> Result<ReplacePlan, FindError> {
    if state.status == FindStatus::Scanning {
        return Err(FindError::ScanInProgress);
    }
    let mut edits = Vec::with_capacity(state.matches().len());
    for &span in state.matches().iter().rev() {
        edits.push(build_edit(
            source,
            matcher,
            span,
            &state.replacement,
            state.options.preserve_case,
        )?);
    }
    let count = edits.len();
    Ok(ReplacePlan {
        edits,
        replaced_count: count,
        undo_group_label: format!("Replace All ({count})"),
    })
}

/// Applies a reverse-ordered `ReplacePlan` to `source`, returning the updated text.
#[must_use]
pub fn apply_replace_plan(source: &str, plan: &ReplacePlan) -> String {
    let mut out = source.to_string();
    for edit in &plan.edits {
        if edit.start_byte <= edit.end_byte
            && edit.end_byte <= out.len()
            && out.is_char_boundary(edit.start_byte)
            && out.is_char_boundary(edit.end_byte)
        {
            out.replace_range(edit.start_byte..edit.end_byte, &edit.replacement);
        }
    }
    out
}

fn build_edit(
    source: &str,
    matcher: &CompiledMatcher,
    span: MatchSpan,
    template: &str,
    preserve_case: bool,
) -> Result<ReplaceEdit, FindError> {
    let replacement = matcher.expand_for_match(source, span, 0, template, preserve_case)?;
    Ok(ReplaceEdit {
        start_byte: span.start_byte as usize,
        end_byte: span.end_byte as usize,
        replacement,
    })
}
