// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-action collection helpers for built-in `.json` / `.jsonc` quick fixes.
//!
//! Feeds both the clickable gutter lightbulb indicator (exact per-line availability check without
//! risking false positives on unfixable syntax errors) and the anchored Quick Fix popover menu.

use super::{
    DiagnosticHoverInfo, JsonFlavor, JsonQuickFix, json_flavor_for_path, plan_for_diagnostic,
};
use crate::workbench_app::messages::WorkbenchState;

impl JsonQuickFix {
    /// Returns the user-facing action title displayed inside the Quick Fix popover menu.
    #[must_use]
    pub(crate) const fn title(&self) -> &'static str {
        match self {
            Self::Edit { title, .. } | Self::SelectKey { title, .. } => title,
        }
    }
}

/// Resolves all unique fixable built-in JSON quick fixes on `line_1based` (errors before warnings).
#[must_use]
pub(crate) fn resolve_json_quick_fixes_on_line(
    source: &str,
    flavor: JsonFlavor,
    diagnostics: &[DiagnosticHoverInfo],
    line_1based: u64,
) -> Vec<JsonQuickFix> {
    let mut matches: Vec<&DiagnosticHoverInfo> = diagnostics
        .iter()
        .filter(|d| d.line == line_1based)
        .collect();
    matches.sort_by_key(|d| (std::cmp::Reverse(d.severity), d.start_col));
    let mut fixes = Vec::with_capacity(matches.len());
    for diag in matches {
        if let Some(fix) = plan_for_diagnostic(source, flavor, diag)
            && !fixes.contains(&fix)
        {
            fixes.push(fix);
        }
    }
    fixes
}

/// Returns all built-in JSON quick fixes available on the active caret line, or empty when an
/// external LSP owns the session or the buffer is not JSON/JSONC.
#[must_use]
pub(crate) fn collect_at_cursor(state: &WorkbenchState) -> Vec<JsonQuickFix> {
    let Ok(controller) = state.controller.try_borrow() else {
        return Vec::new();
    };
    if controller.lsp_is_running() {
        return Vec::new();
    }
    let Some((path, line, _col)) = controller.active_nav_location() else {
        return Vec::new();
    };
    let Some(flavor) = json_flavor_for_path(&path) else {
        return Vec::new();
    };
    let Some((source, _rev)) = controller.active_document_snapshot() else {
        return Vec::new();
    };
    let diags = controller.active_doc_diagnostics();
    resolve_json_quick_fixes_on_line(&source, flavor, &diags, line)
}
