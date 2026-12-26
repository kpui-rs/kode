// @author kongweiguang
#![deny(unsafe_code)]

//! Live `textDocument/codeAction`, `workspace/symbol`, and `editor.formatOnSave` helpers.

use kode_lsp::{CancellationToken, TextEdit, Utf8Range};

use super::{LIVE_QUERY_TIMEOUT, LspIntegration, PendingRenamePlan, format_lsp_error, uri_to_display_path, utf8_pos_from_1based};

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

impl LspIntegration {
    /// Queries live `textDocument/codeAction` at `(line_1based, col_1based)`.
    pub(crate) fn query_code_actions_live(
        &self,
        line_1based: u64,
        col_1based: u64,
    ) -> Result<Vec<CodeActionEntry>, String> {
        if !self.is_external_running() {
            return Err("no external LSP server running".to_owned());
        }
        let doc = self
            .active_doc_snapshot()
            .ok_or_else(|| "active document is not open on LSP server".to_owned())?;
        let pos = utf8_pos_from_1based(doc.text(), line_1based, col_1based);
        let range = Utf8Range::new(pos, pos).map_err(|e| format_lsp_error(&e))?;
        let mut req = self
            .client
            .code_actions(&doc, range, CancellationToken::default())
            .map_err(|e| format_lsp_error(&e))?;
        let res = req
            .recv_timeout(LIVE_QUERY_TIMEOUT)
            .map_err(|e| format_lsp_error(&e))?;
        let actions = res
            .into_value_for(doc.stamp())
            .map_err(|e| format_lsp_error(&e))?;
        Ok(actions
            .into_iter()
            .take(16)
            .map(|action| {
                let plan = action.edit().map(|edit| {
                    let files = edit
                        .documents()
                        .iter()
                        .map(|d| (uri_to_display_path(d.uri()), d.edits().to_vec()))
                        .collect();
                    PendingRenamePlan { files }
                });
                CodeActionEntry {
                    title: action.title().to_owned(),
                    kind: action.kind().map(str::to_owned),
                    plan,
                }
            })
            .collect())
    }

    /// Queries live `workspace/symbol` across the indexed Rust workspace.
    pub(crate) fn query_workspace_symbols_live(
        &self,
        query: &str,
    ) -> Result<Vec<WorkspaceSymbolEntry>, String> {
        if !self.is_external_running() {
            return Err("no external LSP server running".to_owned());
        }
        let doc = self
            .active_doc_snapshot()
            .ok_or_else(|| "active document is not open on LSP server".to_owned())?;
        let mut req = self
            .client
            .workspace_symbols(&doc, query, CancellationToken::default())
            .map_err(|e| format_lsp_error(&e))?;
        let res = req
            .recv_timeout(LIVE_QUERY_TIMEOUT)
            .map_err(|e| format_lsp_error(&e))?;
        let symbols = res
            .into_value_for(doc.stamp())
            .map_err(|e| format_lsp_error(&e))?;
        Ok(symbols
            .into_iter()
            .take(40)
            .map(|sym| WorkspaceSymbolEntry {
                name: sym.name,
                kind_label: kode_lsp::symbol_kind_label(u64::from(sym.kind)),
                path: uri_to_display_path(&sym.uri),
                line: sym.line,
                col: sym.col,
            })
            .collect())
    }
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
