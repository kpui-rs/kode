// @author kongweiguang
#![deny(unsafe_code)]

//! Controller-level LSP capability queries and zero-LSP local definition resolution.

pub(crate) mod local_def;

use super::KodeWorkbench;

impl KodeWorkbench {
    /// Returns true when an external LSP server is running and supports `textDocument/definition`.
    #[must_use]
    pub(crate) fn lsp_supports_definition(&self) -> bool {
        self.lsp.supports_definition()
    }
}
