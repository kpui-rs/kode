// @author kongweiguang
#![deny(unsafe_code)]

//! Freshness-gated active-document diagnostic queries for `F2`/`Shift+F2` and squiggly hover.

use kode_lsp::DiagnosticsStore;

use super::{DiagnosticSeverityKind, LspIntegration};

/// Rich active-document diagnostic record retaining range and `[source code]` metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiagnosticHoverInfo {
    pub(crate) line: u64,
    pub(crate) start_col: u64,
    pub(crate) end_col: u64,
    pub(crate) severity: DiagnosticSeverityKind,
    pub(crate) source: Option<String>,
    pub(crate) code: Option<String>,
    pub(crate) message: String,
}

impl DiagnosticHoverInfo {
    /// Formats optional `source` and `code` metadata into a compact badge string (e.g. `"rustc E0308"`).
    #[must_use]
    pub(crate) fn source_code_badge(&self) -> Option<String> {
        format_source_code_badge(self.source.as_deref(), self.code.as_deref())
    }
}

/// Joins optional diagnostic `source` and `code` without trailing whitespace or empty output.
#[must_use]
pub(crate) fn format_source_code_badge(source: Option<&str>, code: Option<&str>) -> Option<String> {
    let src = source.map(str::trim).filter(|s| !s.is_empty());
    let cd = code.map(str::trim).filter(|s| !s.is_empty());
    match (src, cd) {
        (Some(s), Some(c)) => Some(format!("{s} {c}")),
        (Some(s), None) => Some(s.to_owned()),
        (None, Some(c)) => Some(c.to_owned()),
        (None, None) => None,
    }
}

/// Projects all freshness-gated diagnostics for the active document sorted by `(line, start_col)`.
pub(super) fn active_doc_diagnostics(
    store: &DiagnosticsStore,
    active_stamp: Option<kode_lsp::AnalysisStamp>,
) -> Vec<DiagnosticHoverInfo> {
    let Some(stamp) = active_stamp else {
        return Vec::new();
    };
    let Some((_, diags, _)) = store.snapshot(stamp.document_id, stamp) else {
        return Vec::new();
    };
    let mut out: Vec<DiagnosticHoverInfo> = diags
        .into_iter()
        .map(|d| {
            let start = d.range().start();
            let end = d.range().end();
            let start_col = start.character() as u64;
            let end_col = if end.line() == start.line() {
                (end.character() as u64).max(start_col.saturating_add(1))
            } else {
                u64::MAX
            };
            DiagnosticHoverInfo {
                line: start.line() as u64 + 1,
                start_col,
                end_col,
                severity: DiagnosticSeverityKind::from_lsp(d.severity()),
                source: d.source().map(str::to_owned),
                code: d.code().map(str::to_owned),
                message: d.message().to_owned(),
            }
        })
        .collect();
    out.sort_by_key(|d| (d.line, d.start_col, std::cmp::Reverse(d.severity)));
    out
}

/// Returns diagnostics covering 1-based `line_1based` and UTF-8 `byte_col`, errors first.
pub(super) fn diagnostics_covering_position(
    store: &DiagnosticsStore,
    active_stamp: Option<kode_lsp::AnalysisStamp>,
    line_1based: u64,
    byte_col: u64,
) -> Vec<DiagnosticHoverInfo> {
    let mut matched: Vec<DiagnosticHoverInfo> = active_doc_diagnostics(store, active_stamp)
        .into_iter()
        .filter(|d| {
            d.line == line_1based && byte_col >= d.start_col && byte_col < d.end_col
        })
        .collect();
    matched.sort_by_key(|d| (std::cmp::Reverse(d.severity), d.start_col));
    matched
}

/// Filters stored diagnostics covering `pos` for merging into LSP hover cards.
pub(crate) fn filter_lsp_diagnostics_at_pos<'a>(
    diags: &'a [kode_lsp::Diagnostic],
    pos: kode_lsp::Utf8Position,
) -> Vec<&'a kode_lsp::Diagnostic> {
    let line = pos.line();
    let col = pos.character();
    let mut matched: Vec<&'a kode_lsp::Diagnostic> = diags
        .iter()
        .filter(|d| {
            let s = d.range().start();
            let e = d.range().end();
            let after_start = line > s.line() || (line == s.line() && col >= s.character());
            let before_end = line < e.line()
                || (line == e.line() && col <= e.character().max(s.character().saturating_add(1)));
            after_start && before_end
        })
        .collect();
    matched.sort_by_key(|d| d.severity().unwrap_or(4));
    matched
}

impl LspIntegration {
    /// Returns all active-document diagnostics with exact ranges and source/code metadata.
    #[must_use]
    pub(crate) fn active_doc_diagnostics(&self) -> Vec<DiagnosticHoverInfo> {
        active_doc_diagnostics(&self.diagnostics, self.active_stamp)
    }

    /// Returns active-document diagnostics covering `(line_1based, byte_col)`, errors first.
    #[must_use]
    pub(crate) fn diagnostics_at_position(
        &self,
        line_1based: u64,
        byte_col: u64,
    ) -> Vec<DiagnosticHoverInfo> {
        diagnostics_covering_position(&self.diagnostics, self.active_stamp, line_1based, byte_col)
    }

    /// Returns raw stored LSP diagnostics for the active document snapshot (for hover merging).
    #[must_use]
    pub(crate) fn active_raw_diagnostics(&self) -> Vec<kode_lsp::Diagnostic> {
        let Some(stamp) = self.active_stamp else {
            return Vec::new();
        };
        self.diagnostics
            .snapshot(stamp.document_id, stamp)
            .map_or_else(Vec::new, |(_, diags, _)| diags)
    }
}
