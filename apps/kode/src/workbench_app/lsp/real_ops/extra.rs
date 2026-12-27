// @author kongweiguang
#![deny(unsafe_code)]

//! Live `textDocument/codeAction`, `workspace/symbol`, and `editor.formatOnSave` helpers.

use kode_lsp::TextEdit;

use super::PendingRenamePlan;

/// Decoded quick-fix / code-action item carrying an optional multi-file edit plan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CodeActionEntry {
    pub(crate) title: String,
    pub(crate) kind: Option<String>,
    pub(crate) plan: Option<PendingRenamePlan>,
}

/// Decoded workspace symbol item ready for display and direct editor jump.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkspaceSymbolEntry {
    pub(crate) name: String,
    pub(crate) kind_label: &'static str,
    pub(crate) path: String,
    pub(crate) line: u64,
    pub(crate) col: u64,
}

/// Returns true when `"editor.formatOnSave": true` is explicitly configured in `jsonc_source`.
#[must_use]
pub(crate) fn format_on_save_enabled(jsonc_source: &str) -> bool {
    kode_core::workbench::JsoncParser
        .parse(jsonc_source)
        .ok()
        .and_then(|obj| obj.get("editor.formatOnSave").cloned())
        .and_then(|val| val.as_bool())
        .unwrap_or(false)
}

/// Converts a slice of `(path, edits)` into a reusable `PendingRenamePlan`.
#[allow(dead_code, reason = "Used by tests and code-action edit conversion")]
#[must_use]
pub(crate) fn plan_from_files(files: Vec<(String, Vec<TextEdit>)>) -> PendingRenamePlan {
    PendingRenamePlan { files }
}
