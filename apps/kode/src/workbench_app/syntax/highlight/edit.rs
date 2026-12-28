// @author kongweiguang
#![deny(unsafe_code)]

//! Local edit projection applied to cached highlight lines before worker chunks arrive.

use crate::workbench_app::editor::EditDelta;
use crate::workbench_app::model::{SyntaxKind, SyntaxSpanView};

use super::HighlightCache;
use super::cache::CachedChunk;
use super::types::{HighlightChunk, HighlightLine, SyntaxEngineKind};

pub(super) fn transform_document_chunks(
    cache: &mut HighlightCache,
    document_id: kode_core::services::DocumentId,
    delta: &EditDelta,
    new_revision: u64,
) {
    let Some(old_chunks) = cache
        .docs
        .get_mut(&document_id)
        .map(|state| std::mem::take(&mut state.chunks))
    else {
        return;
    };
    let old_bytes: usize = old_chunks.iter().map(|cached| cached.bytes).sum();
    let mut next = Vec::new();
    let mut new_bytes = 0_usize;
    for cached in old_chunks {
        for segment in transform_chunk(&cached.chunk, delta, new_revision) {
            let bytes = super::cache::estimate_chunk_bytes(&segment);
            new_bytes = new_bytes.saturating_add(bytes);
            next.push(CachedChunk {
                chunk: segment,
                last_used: cached.last_used,
                bytes,
            });
        }
    }
    if let Some(state) = cache.docs.get_mut(&document_id) {
        state.chunks = next;
    }
    cache.total_bytes = cache
        .total_bytes
        .saturating_sub(old_bytes)
        .saturating_add(new_bytes);
}

fn transform_chunk(
    chunk: &HighlightChunk,
    delta: &EditDelta,
    new_revision: u64,
) -> Vec<HighlightChunk> {
    if chunk.engine != SyntaxEngineKind::TreeSitter {
        return Vec::new();
    }
    let old_start = delta.old_start_line;
    let old_end = delta.old_end_line.max(old_start.saturating_add(1));
    let inserted = delta.inserted_lines.max(1);
    let removed = old_end.saturating_sub(old_start);
    let line_shift = i128::from(inserted) - i128::from(removed);
    let byte_shift = (delta.new_end_byte as i128) - (delta.old_end_byte as i128);
    let single_line = inserted == 1 && removed == 1;
    let mut entries: Vec<(u64, HighlightLine)> = Vec::new();
    for (offset, line) in chunk.lines.iter().enumerate() {
        let old_line = chunk.line_start.saturating_add(offset as u64);
        if old_line < old_start {
            if old_line < chunk.line_end {
                entries.push((old_line, line.clone()));
            }
            continue;
        }
        if old_line >= old_end {
            let new_line = i128::from(old_line) + line_shift;
            if new_line < 0 {
                continue;
            }
            let mut shifted = line.clone();
            shifted.line_start_byte = shift_u64(shifted.line_start_byte, byte_shift);
            entries.push((new_line as u64, shifted));
            continue;
        }
        if single_line
            && old_line == old_start
            && let Some(patched) = patch_line_for_delta(line, delta)
        {
            entries.push((old_start, patched));
        }
    }
    entries.sort_by_key(|(line, _)| *line);
    entries.dedup_by_key(|(line, _)| *line);
    let mut segments: Vec<HighlightChunk> = Vec::new();
    let mut current: Vec<(u64, HighlightLine)> = Vec::new();
    for (line, entry) in entries {
        if let Some((last_line, _)) = current.last()
            && line != last_line.saturating_add(1)
        {
            push_segment(&mut segments, chunk, new_revision, &mut current);
        }
        current.push((line, entry));
    }
    push_segment(&mut segments, chunk, new_revision, &mut current);
    segments
}

fn push_segment(
    out: &mut Vec<HighlightChunk>,
    source: &HighlightChunk,
    revision: u64,
    entries: &mut Vec<(u64, HighlightLine)>,
) {
    if entries.is_empty() {
        return;
    }
    let start = entries[0].0;
    let end = entries[entries.len() - 1].0.saturating_add(1);
    let lines = entries.drain(..).map(|(_, line)| line).collect();
    out.push(HighlightChunk {
        document_id: source.document_id,
        revision,
        line_start: start,
        line_end: end,
        engine: SyntaxEngineKind::TreeSitter,
        lines,
    });
}

fn patch_line_for_delta(line: &HighlightLine, delta: &EditDelta) -> Option<HighlightLine> {
    if delta.old_start_byte < line.line_start_byte {
        return None;
    }
    let old_start = usize::try_from(delta.old_start_byte - line.line_start_byte).ok()?;
    let old_end = usize::try_from(delta.old_end_byte.saturating_sub(line.line_start_byte)).ok()?;
    let inserted = usize::try_from(delta.new_end_byte.saturating_sub(delta.old_start_byte)).ok()?;
    let spans = patch_spans(&line.spans, old_start, old_end, inserted)?;
    Some(HighlightLine {
        line_start_byte: line.line_start_byte,
        spans,
    })
}

fn patch_spans(
    spans: &[SyntaxSpanView],
    start: usize,
    end: usize,
    inserted: usize,
) -> Option<Vec<SyntaxSpanView>> {
    if end < start {
        return None;
    }
    let old_len = spans.last().map_or(0, |span| span.end_byte as usize);
    if end > old_len || start > old_len {
        return None;
    }
    let new_end = start.checked_add(inserted)?;
    let shift = (inserted as i128) - ((end.saturating_sub(start)) as i128);
    let left_kind = adjacent_kind(spans, start, true);
    let right_kind = adjacent_kind(spans, end, false);
    let inserted_kind = left_kind.or(right_kind).unwrap_or(SyntaxKind::Body);
    let mut out = Vec::new();
    for span in spans {
        let span_start = span.start_byte as usize;
        let span_end = span.end_byte as usize;
        if span_end <= start {
            out.push(*span);
        } else if span_start >= end {
            let shifted_start = ((span_start as i128) + shift).max(0) as u32;
            let shifted_end = ((span_end as i128) + shift).max(0) as u32;
            if shifted_start < shifted_end {
                out.push(SyntaxSpanView {
                    start_byte: shifted_start,
                    end_byte: shifted_end,
                    kind: span.kind,
                });
            }
        } else {
            if span_start < start {
                out.push(SyntaxSpanView {
                    start_byte: span.start_byte,
                    end_byte: start as u32,
                    kind: span.kind,
                });
            }
            if span_end > end {
                let shifted_start = new_end as u32;
                let shifted_end = ((span_end as i128) + shift) as u32;
                if shifted_start < shifted_end {
                    out.push(SyntaxSpanView {
                        start_byte: shifted_start,
                        end_byte: shifted_end,
                        kind: span.kind,
                    });
                }
            }
        }
    }
    if inserted > 0 {
        out.push(SyntaxSpanView {
            start_byte: start as u32,
            end_byte: new_end as u32,
            kind: inserted_kind,
        });
    }
    out.sort_by_key(|span| (span.start_byte, span.end_byte));
    let mut merged: Vec<SyntaxSpanView> = Vec::with_capacity(out.len());
    for span in out {
        if span.start_byte >= span.end_byte {
            continue;
        }
        if let Some(last) = merged.last_mut()
            && last.kind == span.kind
            && last.end_byte == span.start_byte
        {
            last.end_byte = span.end_byte;
        } else {
            merged.push(span);
        }
    }
    Some(merged)
}

fn adjacent_kind(spans: &[SyntaxSpanView], offset: usize, prefer_left: bool) -> Option<SyntaxKind> {
    let left = spans
        .iter()
        .rev()
        .find(|span| span.end_byte as usize <= offset);
    let right = spans.iter().find(|span| span.start_byte as usize >= offset);
    if prefer_left {
        left.map(|span| span.kind)
            .or_else(|| right.map(|span| span.kind))
    } else {
        right
            .map(|span| span.kind)
            .or_else(|| left.map(|span| span.kind))
    }
}

fn shift_u64(value: u64, delta: i128) -> u64 {
    let shifted = i128::from(value) + delta;
    if shifted < 0 {
        0
    } else {
        u64::try_from(shifted).unwrap_or(u64::MAX)
    }
}
