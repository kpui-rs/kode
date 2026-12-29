// @author kongweiguang
#![deny(unsafe_code)]

//! Live stdio `rust-analyzer` launch (with workspace `rootUri`/`cwd`) and typed feature queries.

pub(crate) mod async_aux;
pub(crate) mod async_navigation;
mod extra;

pub(crate) use extra::{CodeActionEntry, WorkspaceSymbolEntry, format_on_save_enabled};

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use kode_lsp::{
    CompletionEditItem, CompletionItem, LocationLink, LspDocumentSnapshot, LspTransport,
    NavLocation, StdioTransport, TextEdit, path_to_canonical_uri, resolve_lsp_executable,
};

use super::intel_worker::resolve_lsp_workspace_root;
use super::{LspIntegration, LspServerStatus};
use crate::workbench_app::i18n::tr_args;
use kode_core::i18n::ArgValue;

#[cfg(test)]
use kode_lsp::Utf8Position;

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
    #[allow(dead_code, reason = "Test convenience wrapper over the marker API")]
    pub(crate) fn start_external_server_in_dir(
        &mut self,
        program: &str,
        args: &[String],
        workspace_root: Option<&Path>,
    ) -> Result<(), String> {
        self.start_external_server_in_dir_with_markers(program, args, &[], workspace_root)
    }

    /// Launches a real external LSP server using explicit project-root marker file names.
    pub(crate) fn start_external_server_in_dir_with_markers(
        &mut self,
        program: &str,
        args: &[String],
        root_markers: &[String],
        workspace_root: Option<&Path>,
    ) -> Result<(), String> {
        self.start_external_server_in_dir_with_markers_for_doc(
            program,
            args,
            root_markers,
            workspace_root,
            None,
        )
    }

    /// Launches a real external LSP server probing monorepo root markers from `active_doc_path`.
    ///
    /// Passing the real active document path before launch ensures nested subprojects (for example
    /// `packages/web/src/index.ts` or `crates/foo/src/lib.rs`) initialize at their own manifest
    /// root instead of falling back to the outer workspace root.
    pub(crate) fn start_external_server_in_dir_with_markers_for_doc(
        &mut self,
        program: &str,
        args: &[String],
        root_markers: &[String],
        workspace_root: Option<&Path>,
        active_doc_path: Option<&Path>,
    ) -> Result<(), String> {
        if !self.enabled {
            self.status = LspServerStatus::Disabled;
            return Err("LSP is disabled in settings".to_string());
        }
        let trimmed = program.trim();
        if trimmed.is_empty() {
            return Err("LSP server executable cannot be empty".to_string());
        }
        let resolved = resolve_lsp_executable(trimmed)
            .ok_or_else(|| format!("LSP executable is not a valid file: {trimmed}"))?;
        if args.iter().any(|argument| argument.contains('\0')) {
            return Err("LSP arguments cannot contain NUL bytes".to_owned());
        }
        self.stop_external_server();
        let probe_file = active_doc_path.or_else(|| self.active_doc_path());
        let effective_root =
            resolve_lsp_workspace_root(workspace_root, probe_file, root_markers);
        let root_ref = effective_root.as_deref().or(workspace_root);
        let transport = match StdioTransport::spawn_in_dir(&resolved, args, root_ref) {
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
        if let Err(error) = self.attach_and_initialize(trimmed, dyn_transport, root_uri.as_deref())
        {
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
        let stdio_running = self.initialized && self.stdio.is_some();
        #[cfg(test)]
        {
            stdio_running || (self.initialized && self.test_transport_running)
        }
        #[cfg(not(test))]
        {
            stdio_running
        }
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
                tr_args(
                    "dialog-lsp-err-generic",
                    &[("detail", ArgValue::Str("request rejected"))],
                )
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
            tr_args(
                "dialog-lsp-err-generic",
                &[("detail", ArgValue::Str(&detail))],
            )
        }
    }
}

/// Converts a 1-based `(line, char_col)` cursor into a 0-based UTF-8 byte `Utf8Position`.
#[cfg(test)]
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

pub(super) fn adapt_completion_item(item: CompletionItem) -> CompletionEditItem {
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
        documentation: item.documentation().cloned(),
        sort_text: item.sort_text().map(str::to_owned),
        filter_text: item.filter_text().map(str::to_owned),
        preselect: item.preselect(),
        deprecated: item.deprecated(),
        tags: item.tags().to_vec(),
        primary_edit,
        insert_replace,
        additional_edits: item.additional_text_edits().to_vec(),
        insert_text: item.insert_text().map(str::to_owned),
        insert_text_format: item.insert_text_format(),
        command: item.command().cloned(),
        raw_item: item.raw_item().clone(),
        fallback_range: None,
    }
}

pub(super) fn location_link_to_nav(link: &LocationLink) -> NavLocation {
    let start = link.target_selection_range().start();
    NavLocation {
        path: uri_to_display_path(link.target_uri()),
        line: start.line() as u64 + 1,
        col: start.character() as u64 + 1,
    }
}

/// Converts a `file:///` URI back into a slash-normalized local filesystem path.
pub(super) fn uri_to_display_path(uri: &str) -> String {
    let rest = uri
        .strip_prefix("file:///")
        .or_else(|| uri.strip_prefix("file://"));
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
