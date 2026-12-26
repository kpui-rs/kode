// @author kongweiguang
#![deny(unsafe_code)]

//! Live stdio `rust-analyzer` launch (with workspace `rootUri`/`cwd`) and typed feature queries.

mod extra;

pub(crate) use extra::{CodeActionEntry, WorkspaceSymbolEntry, format_on_save_enabled};

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use kode_core::workbench::authorize_capability;
use kode_lsp::{
    CancellationToken, CompletionEditItem, CompletionItem, LocationLink, LspDocumentSnapshot,
    LspTransport, NavLocation, SignatureHelpResult, StdioTransport, TextEdit, Utf8Position,
    path_to_canonical_uri,
};

use super::intel_worker::resolve_lsp_workspace_root;
use super::{LspIntegration, LspServerStatus};
use crate::workbench_app::i18n::tr_args;
use kode_core::i18n::ArgValue;

const LIVE_QUERY_TIMEOUT: Duration = Duration::from_millis(6_000);

/// Decoded rename plan kept strictly in memory until the user confirms the preview dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PendingRenamePlan {
    pub(crate) files: Vec<(String, Vec<TextEdit>)>,
}

impl PendingRenamePlan {
    /// Returns `(display_path, edit_count)` pairs for the Rename preview modal.
    #[must_use]
    pub(crate) fn summary_rows(&self) -> Vec<(String, usize)> {
        self.files
            .iter()
            .map(|(path, edits)| (path.clone(), edits.len()))
            .collect()
    }
}

impl LspIntegration {
    /// Launches a real external LSP server rooted at `workspace_root` with canonical `rootUri`.
    pub(crate) fn start_external_server_in_dir(
        &mut self,
        program: &str,
        args: &[String],
        workspace_root: Option<&Path>,
    ) -> Result<(), String> {
        if !self.enabled {
            self.status = LspServerStatus::Disabled;
            return Err("LSP is disabled in settings".to_string());
        }
        if authorize_capability("lsp.server", self.trust).is_err() {
            self.status = LspServerStatus::BlockedUntrusted;
            return Err(
                "workspace trust is required before launching an external LSP server".to_string(),
            );
        }
        let trimmed = program.trim();
        if trimmed.is_empty() {
            return Err("LSP server executable cannot be empty".to_string());
        }
        self.stop_external_server();
        let effective_root = resolve_lsp_workspace_root(workspace_root, self.active_doc_path());
        let root_ref = effective_root.as_deref().or(workspace_root);
        let transport = match StdioTransport::spawn_in_dir(trimmed, args, root_ref) {
            Ok(transport) => Arc::new(transport),
            Err(error) => {
                let detail = format!("{error:?}");
                let message = tr_args(
                    "settings-lsp-launch-failed",
                    &[("detail", ArgValue::Str(&detail))],
                );
                self.status = LspServerStatus::Failed(message.clone());
                return Err(message);
            }
        };
        let root_uri = root_ref.map(path_to_canonical_uri);
        let dyn_transport: Arc<dyn LspTransport> = transport.clone();
        if let Err(error) = self.attach_and_initialize(trimmed, dyn_transport, root_uri.as_deref()) {
            transport.shutdown_bounded(Duration::from_millis(200));
            return Err(error);
        }
        self._peer = None;
        self.stdio = Some(transport);
        Ok(())
    }

    /// Returns true while a real initialized external stdio server is attached.
    #[must_use]
    pub(crate) fn is_external_running(&self) -> bool {
        self.stdio.is_some() && self.initialized
    }

    /// Builds a fresh snapshot for the active tracked document and sibling tracked files.
    pub(super) fn active_doc_snapshot(&self) -> Option<LspDocumentSnapshot> {
        let stamp = self.active_stamp?;
        let active = self.tracked.get(&stamp.document_id)?;
        if !active.opened_on_server || active.stamp != stamp {
            return None;
        }
        let extras = self
            .tracked
            .values()
            .filter(|d| d.stamp.document_id != stamp.document_id && !d.source.is_empty())
            .map(|d| (d.uri.clone(), Arc::<str>::from(d.source.as_str())));
        Some(LspDocumentSnapshot::from_parts(
            stamp,
            active.uri.clone(),
            active.source.as_str(),
            extras,
        ))
    }

    /// Queries live `textDocument/completion` and adapts items for the ranked popup.
    pub(crate) fn query_completion_live(
        &self,
        line_1based: u64,
        col_1based: u64,
    ) -> Result<Vec<CompletionEditItem>, String> {
        if !self.is_external_running() {
            return Err("no external LSP server running".to_owned());
        }
        let doc = self
            .active_doc_snapshot()
            .ok_or_else(|| "active document is not open on LSP server".to_owned())?;
        let pos = utf8_pos_from_1based(doc.text(), line_1based, col_1based);
        let mut req = self
            .client
            .completion(&doc, pos, CancellationToken::default())
            .map_err(|e| format_lsp_error(&e))?;
        let res = req
            .recv_timeout(LIVE_QUERY_TIMEOUT)
            .map_err(|e| format_lsp_error(&e))?;
        let items = res
            .into_value_for(doc.stamp())
            .map_err(|e| format_lsp_error(&e))?;
        Ok(items.into_iter().take(64).map(adapt_completion_item).collect())
    }

    /// Queries live `textDocument/hover` and flattens Markdown/code blocks for the hover card.
    pub(crate) fn query_hover_live(
        &self,
        line_1based: u64,
        col_1based: u64,
    ) -> Result<Option<String>, String> {
        if !self.is_external_running() {
            return Err("no external LSP server running".to_owned());
        }
        let doc = self
            .active_doc_snapshot()
            .ok_or_else(|| "active document is not open on LSP server".to_owned())?;
        let pos = utf8_pos_from_1based(doc.text(), line_1based, col_1based);
        let mut req = self
            .client
            .hover(&doc, pos, CancellationToken::default())
            .map_err(|e| format_lsp_error(&e))?;
        let res = req
            .recv_timeout(LIVE_QUERY_TIMEOUT)
            .map_err(|e| format_lsp_error(&e))?;
        let hover = res
            .into_value_for(doc.stamp())
            .map_err(|e| format_lsp_error(&e))?;
        let joined = hover
            .contents()
            .iter()
            .map(|b| b.value().trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        Ok((!joined.is_empty()).then_some(joined))
    }

    /// Queries live `textDocument/definition` returning 1-based workspace navigation locations.
    pub(crate) fn query_definition_live(
        &self,
        line_1based: u64,
        col_1based: u64,
    ) -> Result<Vec<NavLocation>, String> {
        if !self.is_external_running() {
            return Err("no external LSP server running".to_owned());
        }
        let doc = self
            .active_doc_snapshot()
            .ok_or_else(|| "active document is not open on LSP server".to_owned())?;
        let pos = utf8_pos_from_1based(doc.text(), line_1based, col_1based);
        let mut req = self
            .client
            .definition(&doc, pos, CancellationToken::default())
            .map_err(|e| format_lsp_error(&e))?;
        let res = req
            .recv_timeout(LIVE_QUERY_TIMEOUT)
            .map_err(|e| format_lsp_error(&e))?;
        let links = res
            .into_value_for(doc.stamp())
            .map_err(|e| format_lsp_error(&e))?;
        Ok(links.iter().map(location_link_to_nav).collect())
    }

    /// Queries live `textDocument/references` returning 1-based reference locations.
    pub(crate) fn query_references_live(
        &self,
        line_1based: u64,
        col_1based: u64,
    ) -> Result<Vec<NavLocation>, String> {
        if !self.is_external_running() {
            return Err("no external LSP server running".to_owned());
        }
        let doc = self
            .active_doc_snapshot()
            .ok_or_else(|| "active document is not open on LSP server".to_owned())?;
        let pos = utf8_pos_from_1based(doc.text(), line_1based, col_1based);
        let mut req = self
            .client
            .references(&doc, pos, true, CancellationToken::default())
            .map_err(|e| format_lsp_error(&e))?;
        let res = req
            .recv_timeout(LIVE_QUERY_TIMEOUT)
            .map_err(|e| format_lsp_error(&e))?;
        let links = res
            .into_value_for(doc.stamp())
            .map_err(|e| format_lsp_error(&e))?;
        Ok(links.iter().map(location_link_to_nav).collect())
    }

    /// Queries live `textDocument/rename` without mutating any file on disk.
    pub(crate) fn query_rename_preview_live(
        &self,
        line_1based: u64,
        col_1based: u64,
        new_name: &str,
    ) -> Result<PendingRenamePlan, String> {
        if !self.is_external_running() {
            return Err("no external LSP server running".to_owned());
        }
        let doc = self
            .active_doc_snapshot()
            .ok_or_else(|| "active document is not open on LSP server".to_owned())?;
        let pos = utf8_pos_from_1based(doc.text(), line_1based, col_1based);
        let mut req = self
            .client
            .rename(&doc, pos, new_name, CancellationToken::default())
            .map_err(|e| format_lsp_error(&e))?;
        let res = req
            .recv_timeout(LIVE_QUERY_TIMEOUT)
            .map_err(|e| format_lsp_error(&e))?;
        let edit = res
            .into_value_for(doc.stamp())
            .map_err(|e| format_lsp_error(&e))?;
        let files = edit
            .documents()
            .iter()
            .map(|d| (uri_to_display_path(d.uri()), d.edits().to_vec()))
            .collect();
        Ok(PendingRenamePlan { files })
    }

    /// Queries live `textDocument/formatting` returning `(expected_rev, edits)`.
    pub(crate) fn query_formatting_live(
        &self,
        tab_size: u32,
        insert_spaces: bool,
    ) -> Result<(u64, Vec<TextEdit>), String> {
        if !self.is_external_running() {
            return Err("no external LSP server running".to_owned());
        }
        let doc = self
            .active_doc_snapshot()
            .ok_or_else(|| "active document is not open on LSP server".to_owned())?;
        let mut req = self
            .client
            .formatting(&doc, tab_size, insert_spaces, CancellationToken::default())
            .map_err(|e| format_lsp_error(&e))?;
        let res = req
            .recv_timeout(LIVE_QUERY_TIMEOUT)
            .map_err(|e| format_lsp_error(&e))?;
        let edits = res
            .into_value_for(doc.stamp())
            .map_err(|e| format_lsp_error(&e))?;
        Ok((doc.stamp().revision, edits))
    }

    /// Queries live `textDocument/signatureHelp`.
    pub(crate) fn query_signature_help_live(
        &self,
        line_1based: u64,
        col_1based: u64,
    ) -> Result<SignatureHelpResult, String> {
        if !self.is_external_running() {
            return Err("no external LSP server running".to_owned());
        }
        let doc = self
            .active_doc_snapshot()
            .ok_or_else(|| "active document is not open on LSP server".to_owned())?;
        let pos = utf8_pos_from_1based(doc.text(), line_1based, col_1based);
        let mut req = self
            .client
            .signature_help(&doc, pos, CancellationToken::default())
            .map_err(|e| format_lsp_error(&e))?;
        let res = req
            .recv_timeout(LIVE_QUERY_TIMEOUT)
            .map_err(|e| format_lsp_error(&e))?;
        res.into_value_for(doc.stamp())
            .map_err(|e| format_lsp_error(&e))
    }

    /// Ensures the active document is synchronized on a freshly launched server.
    pub(crate) fn has_opened_active_doc(&self) -> bool {
        self.active_stamp
            .and_then(|s| self.tracked.get(&s.document_id))
            .is_some_and(|d| d.opened_on_server)
    }

    fn active_doc_path(&self) -> Option<&Path> {
        self.active_stamp
            .and_then(|s| self.tracked.get(&s.document_id))
            .map(|d| Path::new(d.path.as_str()))
    }
}

/// Converts `LspError` values into concise user-facing text (never raw Rust `Debug`).
pub(super) fn format_lsp_error(error: &kode_lsp::LspError) -> String {
    match error {
        kode_lsp::LspError::ServerResponse { message, .. } => {
            let trimmed = message.trim();
            if trimmed.is_empty() {
                tr_args("dialog-lsp-err-generic", &[("detail", ArgValue::Str("request rejected"))])
            } else {
                trimmed.to_owned()
            }
        }
        kode_lsp::LspError::Timeout => crate::workbench_app::i18n::tr("dialog-lsp-err-timeout"),
        kode_lsp::LspError::Disconnected => {
            crate::workbench_app::i18n::tr("dialog-lsp-err-disconnected")
        }
        kode_lsp::LspError::Cancelled => crate::workbench_app::i18n::tr("dialog-lsp-err-cancelled"),
        kode_lsp::LspError::StaleResponseDropped => {
            crate::workbench_app::i18n::tr("dialog-lsp-err-stale")
        }
        other => {
            let detail = format!("{other:?}");
            tr_args("dialog-lsp-err-generic", &[("detail", ArgValue::Str(&detail))])
        }
    }
}

/// Converts a 1-based `(line, char_col)` cursor into a 0-based UTF-8 byte `Utf8Position`.
pub(super) fn utf8_pos_from_1based(text: &str, line_1based: u64, col_1based: u64) -> Utf8Position {
    let target_line = line_1based.saturating_sub(1) as usize;
    let line_str = text.split('\n').nth(target_line).unwrap_or("");
    let line_str = line_str.strip_suffix('\r').unwrap_or(line_str);
    let target_char = col_1based.saturating_sub(1) as usize;
    let byte_col = line_str
        .char_indices()
        .nth(target_char)
        .map_or(line_str.len(), |(idx, _)| idx);
    Utf8Position::new(target_line, byte_col)
}

fn adapt_completion_item(item: CompletionItem) -> CompletionEditItem {
    let primary_edit = item.text_edit().and_then(|te| {
        te.range()
            .cloned()
            .map(|range| TextEdit::new(range, te.new_text()))
    });
    let insert_replace = item.text_edit().and_then(|te| {
        let ins = te.insert_range()?.clone();
        let rep = te.replace_range()?.clone();
        Some((ins, rep, te.new_text().to_owned()))
    });
    CompletionEditItem {
        label: item.label().to_owned(),
        kind: item.kind(),
        detail: item.detail().map(str::to_owned),
        primary_edit,
        insert_replace,
        additional_edits: Vec::new(),
        insert_text: item.insert_text().map(str::to_owned),
    }
}

fn location_link_to_nav(link: &LocationLink) -> NavLocation {
    let start = link.target_selection_range().start();
    NavLocation {
        path: uri_to_display_path(link.target_uri()),
        line: start.line() as u64 + 1,
        col: start.character() as u64 + 1,
    }
}

/// Converts a `file:///` URI back into a slash-normalized local filesystem path.
pub(super) fn uri_to_display_path(uri: &str) -> String {
    let rest = uri.strip_prefix("file:///").or_else(|| uri.strip_prefix("file://"));
    let Some(raw) = rest else {
        return uri.to_owned();
    };
    let decoded = percent_decode_path(raw);
    if cfg!(windows) {
        decoded.replace('\\', "/")
    } else if decoded.starts_with('/') {
        decoded
    } else {
        format!("/{decoded}")
    }
}

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
