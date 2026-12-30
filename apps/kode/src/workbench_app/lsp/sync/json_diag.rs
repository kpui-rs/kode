// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-dependency built-in live diagnostics analyzer for `.json` and `.jsonc` buffers.
//!
//! Runs strictly in memory on open/edited JSON and JSONC buffers (never touching disk and
//! incurring zero overhead on other languages), publishing into the same [`DiagnosticsStore`]
//! used by external LSP servers so Status Bar counts, `Problems`, editor squiggles, gutter dots,
//! `F2`/`Shift+F2` jumps, and hover diagnostic cards all work out of the box.

#[path = "json_diag_parser.rs"]
mod parser;
#[path = "json_quick_fix.rs"]
pub(crate) mod quick_fix;

use kode_lsp::{
    DiagnosticInput, DiagnosticsParams, DocumentId as LspDocId, LspPosition, LspRange,
    PositionCodec, StampedDiagnostics,
};

use super::super::{LspIntegration, LspServerStatus};
use self::parser::JsonDiagParser;

/// Buffer ceiling matching `sync_document_text` so large files never block keystrokes.
const MAX_JSON_DIAG_BYTES: usize = 256 * 1024;
/// Diagnostic source identifier shared across Problems, hover cards, and notices.
pub(crate) const JSON_DIAG_SOURCE: &str = "json";
/// Diagnostic code for syntax errors.
pub(crate) const JSON_CODE_SYNTAX_ERROR: &str = "syntax-error";
/// Diagnostic code for duplicate object keys.
pub(crate) const JSON_CODE_DUPLICATE_KEY: &str = "duplicate-key";

/// Strictness mode inferred from a document's file extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JsonFlavor {
    /// Strict RFC 8259 `.json` (no comments, no trailing commas).
    Strict,
    /// `.jsonc` (allows `//` and `/* */` comments and trailing commas).
    Jsonc,
}

/// Returns the JSON flavor for `.json` / `.jsonc` paths (case-insensitive), or `None` otherwise.
#[must_use]
pub(crate) fn json_flavor_for_path(path: &str) -> Option<JsonFlavor> {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(std::ffi::OsStr::to_str)?;
    if ext.eq_ignore_ascii_case("json") {
        Some(JsonFlavor::Strict)
    } else if ext.eq_ignore_ascii_case("jsonc") {
        Some(JsonFlavor::Jsonc)
    } else {
        None
    }
}

/// Returns true when an external JSON/JSONC language server owns diagnostics for this session.
fn is_external_json_lsp_running(lsp: &LspIntegration) -> bool {
    if !lsp.is_external_running() {
        return false;
    }
    let lang_is_json = lsp
        .language
        .as_deref()
        .is_some_and(|l| matches!(l.to_ascii_lowercase().as_str(), "json" | "jsonc"));
    let server_is_json = matches!(
        &lsp.status,
        LspServerStatus::Running(name) if name.to_ascii_lowercase().contains("json")
    );
    lang_is_json || server_is_json
}

/// One raw byte-span diagnostic produced by the in-process parser.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RawJsonDiag {
    start_byte: usize,
    end_byte: usize,
    severity: u32,
    code: &'static str,
    message: String,
}

/// Analyzes `source` and returns typed LSP [`DiagnosticInput`] items encoded with `codec`.
#[must_use]
pub(crate) fn analyze_json_diagnostics(
    source: &str,
    flavor: JsonFlavor,
    codec: PositionCodec,
) -> Vec<DiagnosticInput> {
    if source.len() > MAX_JSON_DIAG_BYTES {
        return Vec::new();
    }
    let mut parser = JsonDiagParser::new(source, flavor);
    parser.parse_document();
    let index = LineIndex::build(source);
    parser
        .diags
        .into_iter()
        .map(|d| DiagnosticInput {
            range: index.byte_span_to_range(source, d.start_byte, d.end_byte, codec),
            severity: Some(d.severity),
            code: Some(d.code.to_owned()),
            source: Some(JSON_DIAG_SOURCE.to_owned()),
            message: d.message,
        })
        .collect()
}

/// Maps UTF-8 byte offsets cleanly onto 0-based line + negotiated LSP column positions.
struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    fn build(source: &str) -> Self {
        let mut starts = vec![0];
        for (idx, b) in source.bytes().enumerate() {
            if b == b'\n' {
                starts.push(idx + 1);
            }
        }
        Self { starts }
    }

    fn line_bounds_without_eol(&self, source: &str, line: usize) -> (usize, usize) {
        let start = self.starts.get(line).copied().unwrap_or(source.len());
        let raw_end = self
            .starts
            .get(line + 1)
            .map_or(source.len(), |next| next.saturating_sub(1));
        let end = source
            .get(start..raw_end)
            .and_then(|s| s.strip_suffix('\r').map(|_| raw_end.saturating_sub(1)))
            .unwrap_or(raw_end)
            .max(start);
        (start, end)
    }

    fn byte_to_line_col(&self, source: &str, byte: usize) -> (usize, usize) {
        let clamped = floor_char_boundary(source, byte);
        let line = match self.starts.binary_search(&clamped) {
            Ok(idx) => idx,
            Err(idx) => idx.saturating_sub(1),
        };
        let (line_start, line_end) = self.line_bounds_without_eol(source, line);
        let safe = clamped.clamp(line_start, line_end);
        (line, safe.saturating_sub(line_start))
    }

    fn byte_span_to_range(
        &self,
        source: &str,
        start_byte: usize,
        end_byte: usize,
        codec: PositionCodec,
    ) -> LspRange {
        let (s_line, mut s_col) = self.byte_to_line_col(source, start_byte);
        let (line_start, line_end) = self.line_bounds_without_eol(source, s_line);
        let line_len = line_end.saturating_sub(line_start);
        let (mut e_line, mut e_col) = self.byte_to_line_col(source, end_byte);
        if e_line != s_line || e_col <= s_col {
            e_line = s_line;
            if s_col < line_len {
                let ch_len = source
                    .get(line_start + s_col..line_end)
                    .and_then(|s| s.chars().next())
                    .map_or(1, char::len_utf8);
                let next_byte = ceil_char_boundary(source, line_start.saturating_add(s_col + ch_len));
                e_col = next_byte.saturating_sub(line_start).min(line_len);
            } else {
                // Anchor EOF/EOL diagnostics onto the last visible character when available.
                if line_len > 0 {
                    let prev_char = source
                        .get(line_start..line_end)
                        .and_then(|s| s.chars().next_back())
                        .map_or(1, char::len_utf8);
                    s_col = line_len.saturating_sub(prev_char);
                }
                e_col = line_len;
            }
        }
        let s_enc = codec.to_encoded_column(source, s_line, s_col).unwrap_or(s_col);
        let e_enc = codec.to_encoded_column(source, e_line, e_col).unwrap_or(e_col);
        LspRange {
            start: LspPosition {
                line: s_line as u64,
                character: s_enc as u64,
            },
            end: LspPosition {
                line: e_line as u64,
                character: e_enc as u64,
            },
        }
    }
}

fn floor_char_boundary(s: &str, mut byte: usize) -> usize {
    byte = byte.min(s.len());
    while byte > 0 && !s.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

fn ceil_char_boundary(s: &str, mut byte: usize) -> usize {
    byte = byte.min(s.len());
    while byte < s.len() && !s.is_char_boundary(byte) {
        byte += 1;
    }
    byte
}

impl LspIntegration {
    /// Recomputes and publishes built-in JSON/JSONC diagnostics for `document_id`.
    ///
    /// Skips non-JSON files, buffers above `256 KiB`, and sessions where an external JSON
    /// language server is actively running.
    pub(super) fn refresh_builtin_json_diagnostics(
        &mut self,
        document_id: LspDocId,
        buffer_len: u64,
    ) {
        if is_external_json_lsp_running(self) || buffer_len > MAX_JSON_DIAG_BYTES as u64 {
            return;
        }
        let Some(doc) = self.tracked.get(&document_id) else {
            return;
        };
        let Some(flavor) = json_flavor_for_path(&doc.path) else {
            return;
        };
        let source_matches = buffer_len == 0 || doc.source.len() as u64 == buffer_len;
        if !source_matches {
            return;
        }
        let source = if buffer_len == 0 {
            ""
        } else {
            doc.source.as_str()
        };
        let codec = PositionCodec::new(doc.stamp.position_encoding);
        let inputs = if source.is_empty() {
            Vec::new()
        } else {
            analyze_json_diagnostics(source, flavor, codec)
        };
        let notif = StampedDiagnostics {
            stamp: doc.stamp,
            params: DiagnosticsParams::from_typed(doc.uri.clone(), Some(doc.version), inputs),
        };
        if self
            .diagnostics
            .publish(&notif, doc.stamp, &doc.uri, doc.version, source)
            .unwrap_or(false)
        {
            self.diagnostics_gen = self.diagnostics_gen.saturating_add(1);
            self.notify_wake();
        }
    }
}

#[cfg(test)]
#[path = "json_diag_tests.rs"]
mod tests;
