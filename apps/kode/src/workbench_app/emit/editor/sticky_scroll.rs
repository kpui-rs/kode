// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded Sticky Scroll header computation and emission pinned at the editor top.
//!
//! Non-Markdown sticky scopes are derived from the same per-view `kode_editor::FoldingMap`
//! ranges used for folding, so pinned headers can never diverge from the fold structure.
//! Markdown keeps heading-based sticky headers (its fold ranges are indentation fallbacks).

use std::cell::RefCell;

use kode_buffer::TextBuffer;
use kode_editor::{FoldingMap, Language};
use kpui::prelude::{NodeKey, SlotWriter};

use super::guides;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::input::splitters::layout_override_fixed_w;
use crate::workbench_app::model::StickyHeaderView;

/// Maximum pinned sticky rows mirroring Winc's `STICKY_MAX = 5`.
pub(crate) const STICKY_MAX_ROWS: usize = 5;
/// Maximum upward scan distance (lines) bounding Markdown heading cost on huge files.
const SCAN_UP_LINES: usize = 2_000;
/// Maximum header text bytes kept per sticky row.
const MAX_HEADER_BYTES: usize = 160;

/// Returns at most 40% of visible rows and never more than `STICKY_MAX_ROWS`.
#[inline]
pub(crate) fn sticky_limit(visible_rows: usize) -> usize {
    (visible_rows * 2 / 5).min(STICKY_MAX_ROWS)
}

/// Computes enclosing structural (fold) or Markdown heading headers for `top_line_1based`.
///
/// Returns headers ordered outermost (`depth = 0`) to innermost. Returns empty when at the
/// top of the file, when the viewport is too short (`< 6` rows), or for single-line scopes.
pub(crate) fn compute_sticky_headers(
    buffer: &TextBuffer,
    path: &str,
    folding: &FoldingMap,
    top_line_1based: u64,
    visible_rows: usize,
) -> Vec<StickyHeaderView> {
    let max_rows = sticky_limit(visible_rows);
    if max_rows == 0 || top_line_1based <= 1 {
        return Vec::new();
    }
    let total_lines = buffer.line_count();
    if total_lines < 2 {
        return Vec::new();
    }
    let top_zero = top_line_1based.saturating_sub(1).min(total_lines - 1) as usize;
    let is_markdown = Language::from_path(path) == Some(Language::Markdown);
    let mut headers = if is_markdown {
        compute_markdown_headers(buffer, top_zero, max_rows)
    } else {
        compute_fold_headers(buffer, folding, top_zero, max_rows)
    };
    headers = clamp_to_outermost(headers, max_rows);
    for (depth, header) in headers.iter_mut().enumerate() {
        header.depth = depth;
    }
    headers
}

/// Keeps only the outermost `max_rows` scopes so tight viewports drop the deepest
/// (least informative) headers instead of hiding the file's structural roots.
fn clamp_to_outermost(
    mut headers: Vec<StickyHeaderView>,
    max_rows: usize,
) -> Vec<StickyHeaderView> {
    if headers.len() > max_rows {
        headers.truncate(max_rows);
    }
    headers
}

/// Returns enclosing fold regions from the shared `FoldingMap` ancestor index.
fn compute_fold_headers(
    buffer: &TextBuffer,
    folding: &FoldingMap,
    top_zero: usize,
    max_rows: usize,
) -> Vec<StickyHeaderView> {
    let index = folding.sticky_index();
    let headers: Vec<StickyHeaderView> = index
        .scopes_at(top_zero as u64)
        .into_iter()
        .filter_map(|scope| {
            let text = read_line_trimmed_end(buffer, scope.header_line as usize)?;
            Some(StickyHeaderView {
                line: scope.header_line.saturating_add(1),
                text: clip_header(&text),
                depth: 0,
            })
        })
        .collect();
    clamp_to_outermost(headers, max_rows)
}

/// Per-thread single-entry cache avoiding repeated 2,000-line backward Markdown scans on scroll.
struct MarkdownHeaderCache {
    doc_id: u64,
    source_gen: u64,
    revision: u64,
    line_count: u64,
    scanned_from: usize,
    top_zero: usize,
    max_rows: usize,
    open: Vec<(usize, u64, String)>,
    fenced: bool,
    result: Vec<StickyHeaderView>,
}

thread_local! {
    static MD_HEADER_CACHE: RefCell<Option<MarkdownHeaderCache>> = const { RefCell::new(None) };
}

/// Computes enclosing Markdown ATX headings outside fenced code blocks using an incremental cache.
fn compute_markdown_headers(
    buffer: &TextBuffer,
    top_zero: usize,
    max_rows: usize,
) -> Vec<StickyHeaderView> {
    let doc_id = buffer.id().raw();
    let source_gen = buffer.source_generation().raw();
    let revision = buffer.revision().raw();
    let line_count = buffer.line_count();
    let start_scan = top_zero.saturating_sub(SCAN_UP_LINES);

    let (mut open, mut fenced, scan_from, origin) = MD_HEADER_CACHE.with(|cell| {
        let borrow = cell.borrow();
        if let Some(entry) = borrow.as_ref()
            && entry.doc_id == doc_id
            && entry.source_gen == source_gen
            && entry.revision == revision
            && entry.line_count == line_count
        {
            if entry.top_zero == top_zero && entry.max_rows == max_rows {
                return (Vec::new(), false, usize::MAX, Some(entry.result.clone()));
            }
            if top_zero > entry.top_zero && entry.scanned_from >= start_scan {
                return (entry.open.clone(), entry.fenced, entry.top_zero, Some(Vec::new()));
            }
        }
        (Vec::new(), false, start_scan, None)
    });

    if scan_from == usize::MAX
        && let Some(cached) = origin
    {
        return cached;
    }
    let effective_origin = if origin.is_some() {
        MD_HEADER_CACHE.with(|cell| cell.borrow().as_ref().map_or(start_scan, |e| e.scanned_from))
    } else {
        start_scan
    };

    for line_idx in scan_from..top_zero {
        let Some(raw) = read_line_trimmed_end(buffer, line_idx) else {
            continue;
        };
        let trimmed = raw.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if let Some(level) = markdown_heading_level(trimmed) {
            while open.last().is_some_and(|&(prev, _, _)| prev >= level) {
                open.pop();
            }
            open.push((level, (line_idx as u64) + 1, clip_header(trimmed)));
        }
    }
    let result: Vec<StickyHeaderView> = open
        .iter()
        .take(max_rows)
        .enumerate()
        .map(|(depth, (_, line, text))| StickyHeaderView {
            line: *line,
            text: text.clone(),
            depth,
        })
        .collect();
    MD_HEADER_CACHE.with(|cell| {
        *cell.borrow_mut() = Some(MarkdownHeaderCache {
            doc_id,
            source_gen,
            revision,
            line_count,
            scanned_from: effective_origin,
            top_zero,
            max_rows,
            open,
            fenced,
            result: result.clone(),
        });
    });
    result
}

/// Emits pinned sticky scope headers directly above scrolling code lines.
pub(crate) fn emit_sticky_headers(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    headers: &[StickyHeaderView],
) {
    if headers.is_empty() {
        return;
    }
    let cell_w = crate::workbench_app::font_metrics::TextMetrics::for_font_size(f32::from(
        context.shell.settings.font_size.max(8),
    ))
    .cell_width_px();
    let gutter_w = guides::gutter_width_px(context.view.editor_total_lines, cell_w);
    let root = parent.child(9);
    writer.container(root, context.editor_font_tier.sticky_root, |writer| {
        for (idx, header) in headers.iter().enumerate() {
            let row_node = root.child(idx as u64 + 1);
            // Use the transparent row style so `sticky_root`'s elevated surface shows cleanly
            // without mimicking the active caret line highlight.
            writer.begin_container(row_node, context.editor_font_tier.row);
            writer.on_click(context.routes.jump_to_line.bind(header.line));
            writer.begin_container(row_node.child(1), context.editor_font_tier.gutter);
            if let Some(over) = layout_override_fixed_w(gutter_w) {
                writer.set_layout_override(over);
            }
            // Gutter slot order matches regular and split rows: line number -> 16px fold -> 7px Git.
            let num = header.line.to_string();
            writer.text_styled(row_node.child(2), context.editor_font_tier.gutter_dim, &num);
            writer.begin_container(row_node.child(8), context.editor_font_tier.fold_slot);
            if let Some(over) = layout_override_fixed_w(16.0) {
                writer.set_layout_override(over);
            }
            writer.end();
            writer.begin_container(row_node.child(7), context.styles.shell.frame.fit_row);
            if let Some(over) = layout_override_fixed_w(7.0) {
                writer.set_layout_override(over);
            }
            writer.end();
            writer.end();
            writer.container(
                row_node.child(3),
                context.editor_font_tier.code_layer,
                |writer| {
                    writer.text_styled(
                        row_node.child(4),
                        context.editor_font_tier.syntax.body,
                        &header.text,
                    );
                },
            );
            writer.end();
        }
        // Crisp 1px separator beneath pinned scope rows so they never blend into scrolled lines.
        writer.begin_container(root.child(99), context.styles.splitters.horizontal_line);
        writer.end();
    });
}

fn read_line_trimmed_end(buffer: &TextBuffer, line_zero: usize) -> Option<String> {
    let start = buffer.line_to_offset(line_zero as u64).ok()?;
    let end = buffer
        .line_to_offset((line_zero as u64).saturating_add(1))
        .unwrap_or_else(|_| kode_buffer::ByteOffset(buffer.len()));
    if end.0 <= start.0 || end.0.saturating_sub(start.0) > 4096 {
        return Some(String::new());
    }
    let bytes = buffer.read_range(start, end).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    Some(text.trim_end_matches(['\r', '\n']).to_owned())
}

fn markdown_heading_level(trimmed: &str) -> Option<usize> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    (1..=6)
        .contains(&hashes)
        .then_some(hashes)
        .filter(|&n| trimmed.as_bytes().get(n).is_some_and(|&b| b == b' '))
}

fn clip_header(raw: &str) -> String {
    if raw.len() <= MAX_HEADER_BYTES {
        return raw.to_owned();
    }
    let mut end = MAX_HEADER_BYTES;
    while end > 0 && !raw.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = raw[..end].to_owned();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_buffer(text: &str) -> TextBuffer {
        TextBuffer::new(text).unwrap_or_else(|e| panic!("buffer build failed: {e:?}"))
    }

    #[test]
    fn sticky_limit_matches_winc_40pct_and_max_5_cap() {
        assert_eq!(sticky_limit(0), 0);
        assert_eq!(sticky_limit(2), 0);
        assert_eq!(sticky_limit(5), 2);
        assert_eq!(sticky_limit(10), 4);
        assert_eq!(sticky_limit(40), 5);
    }

    #[test]
    fn rust_nested_scopes_align_with_folding_map_outermost_to_innermost() {
        let src = "\
impl Engine {
    pub fn run(&self) {
        if self.ready {
            let a = 1;
            let b = 2;
        }
    }
}
";
        let buf = make_buffer(src);
        let folding = FoldingMap::from_lines(src.split('\n'));
        assert!(compute_sticky_headers(&buf, "src/lib.rs", &folding, 1, 20).is_empty());
        let headers = compute_sticky_headers(&buf, "src/lib.rs", &folding, 5, 20);
        assert_eq!(headers.len(), 3);
        assert_eq!(headers[0].line, 1);
        assert!(headers[0].text.contains("impl Engine"));
        assert_eq!(headers[1].line, 2);
        assert!(headers[1].text.contains("pub fn run"));
        assert_eq!(headers[2].line, 3);
        assert!(headers[2].text.contains("if self.ready"));
        assert_eq!(headers[2].depth, 2);
    }

    #[test]
    fn clamp_keeps_outermost_headers_when_over_limit() {
        let headers = (1..=6_u64)
            .map(|line| StickyHeaderView {
                line,
                text: format!("scope {line}"),
                depth: 0,
            })
            .collect();
        let clamped = clamp_to_outermost(headers, 3);
        assert_eq!(
            clamped.iter().map(|header| header.line).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
    }

    #[test]
    fn markdown_headers_respect_nesting_and_ignore_fenced_code_comments() {
        let src = "\
# Top
Intro line
```bash
# not a heading
```
## Sub
### Leaf
body text
";
        let buf = make_buffer(src);
        let folding = FoldingMap::new(1);
        let headers = compute_sticky_headers(&buf, "README.md", &folding, 8, 20);
        let lines: Vec<u64> = headers.iter().map(|h| h.line).collect();
        assert_eq!(lines, vec![1, 6, 7]);
        assert!(headers[0].text.starts_with("# Top"));
        assert!(headers[1].text.starts_with("## Sub"));
        assert!(headers[2].text.starts_with("#"));
    }
}
