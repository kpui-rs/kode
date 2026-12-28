// @author kongweiguang
#![deny(unsafe_code)]

//! Line indexing, chunked query collection, and line-relative highlight projection.

use kode_editor::{HighlightSpan, Language, MAX_QUERY_RANGE_BYTES, TsDocument, TsGrammarRegistry};

use super::super::highlight::{
    HighlightChunk, HighlightLine, SyntaxEngineKind, SyntaxHighlightJob,
};
use super::super::{normalize_clusters, roles};

pub(super) struct LineIndex {
    pub(super) starts: Vec<usize>,
    content_ends: Vec<usize>,
}

impl LineIndex {
    pub(super) fn new(source: &str) -> Self {
        let mut starts = vec![0_usize];
        for (index, byte) in source.as_bytes().iter().enumerate() {
            if *byte == b'\n' {
                starts.push(index.saturating_add(1));
            }
        }
        let mut content_ends = Vec::with_capacity(starts.len());
        for index in 0..starts.len() {
            let start = starts[index];
            let raw_end = if index + 1 < starts.len() {
                starts[index + 1]
            } else {
                source.len()
            };
            let mut end = raw_end;
            while end > start && matches!(source.as_bytes()[end - 1], b'\r' | b'\n') {
                end = end.saturating_sub(1);
            }
            content_ends.push(end);
        }
        Self {
            starts,
            content_ends,
        }
    }

    pub(super) fn line_count(&self) -> u64 {
        self.starts.len() as u64
    }

    fn line_text<'a>(&self, source: &'a str, line: u64) -> &'a str {
        let Ok(index) = usize::try_from(line) else {
            return "";
        };
        let Some(&start) = self.starts.get(index) else {
            return "";
        };
        let end = self.content_ends.get(index).copied().unwrap_or(start);
        source.get(start..end).unwrap_or("")
    }
}

pub(super) fn query_spans_chunked(
    registry: &mut TsGrammarRegistry,
    lang_id: &str,
    doc: &TsDocument,
    source: &str,
    byte_start: usize,
    byte_end: usize,
) -> Vec<HighlightSpan> {
    let limit = byte_end.min(source.len());
    let mut spans = Vec::new();
    let mut cursor = byte_start.min(limit);
    while cursor < limit {
        let end = cursor.saturating_add(MAX_QUERY_RANGE_BYTES).min(limit);
        if end <= cursor {
            break;
        }
        let mut chunk = registry.query_spans_with_injections(lang_id, doc, source, cursor, end);
        spans.append(&mut chunk);
        cursor = end;
    }
    spans.sort_by_key(|span| (span.start_byte, span.end_byte, span.token_kind, span.flags));
    spans.dedup();
    spans
}

pub(super) fn build_chunk(
    job: &SyntaxHighlightJob,
    source: &str,
    language: Language,
    line_index: &LineIndex,
    start: u64,
    end: u64,
    spans: &[HighlightSpan],
) -> HighlightChunk {
    let count = end.saturating_sub(start) as usize;
    let mut per_line: Vec<Vec<HighlightSpan>> = vec![Vec::new(); count];
    for span in spans {
        let span_start = span.start_byte as usize;
        let span_end = span.end_byte as usize;
        if span_end <= span_start {
            continue;
        }
        let first = line_index
            .starts
            .partition_point(|&line_start| line_start <= span_start)
            .saturating_sub(1)
            .max(start as usize)
            .min(end as usize);
        for idx in first..end as usize {
            let line_start = line_index.starts[idx];
            let content_end = line_index.content_ends[idx];
            if line_start >= span_end {
                break;
            }
            let clipped_start = span_start.max(line_start);
            let clipped_end = span_end.min(content_end);
            if clipped_end > clipped_start {
                per_line[idx - start as usize].push(HighlightSpan::new(
                    (clipped_start - line_start) as u32,
                    (clipped_end - line_start) as u32,
                    span.token_kind,
                    span.flags,
                ));
            }
        }
    }
    let mut lines = Vec::with_capacity(count);
    for (offset, highlights) in per_line.into_iter().enumerate() {
        let line = start.saturating_add(offset as u64);
        let text = line_index.line_text(source, line);
        let mut semantic = roles::role_spans(text, &highlights, Some(language), true);
        let line_spans = match normalize_clusters(text, &mut semantic) {
            Ok(spans) => spans,
            Err(_) => body_span(text),
        };
        lines.push(HighlightLine {
            line_start_byte: line_index.starts.get(line as usize).copied().unwrap_or(0) as u64,
            spans: line_spans,
        });
    }
    HighlightChunk {
        document_id: job.document_id,
        revision: job.revision,
        line_start: start,
        line_end: end,
        engine: SyntaxEngineKind::TreeSitter,
        lines,
    }
}

fn body_span(text: &str) -> Vec<crate::workbench_app::model::SyntaxSpanView> {
    if text.is_empty() {
        return Vec::new();
    }
    u32::try_from(text.len())
        .map(|end| {
            vec![crate::workbench_app::model::SyntaxSpanView {
                start_byte: 0,
                end_byte: end,
                kind: crate::workbench_app::model::SyntaxKind::Body,
            }]
        })
        .unwrap_or_default()
}
