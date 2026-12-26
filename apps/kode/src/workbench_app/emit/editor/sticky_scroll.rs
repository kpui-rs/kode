// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded Sticky Scroll header computation and emission pinned at the editor top.
//!
//! Inspired by Winc (`ref/winc/crates/winc-app/src/app/editor/sticky.rs:14-56`,
//! `ref/winc/crates/winc-editor/src/editing/scopes.rs:18-137`) and Zed
//! (`crates/editor/src/element/header.rs:42-119`). Scans at most `SCAN_UP` lines upward
//! from the top visible line so scrolling large files stays fast and predictable.

use kode_buffer::TextBuffer;
use kode_editor::Language;
use kpui::prelude::{NodeKey, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::model::StickyHeaderView;

/// Maximum pinned sticky rows mirroring Winc's `STICKY_MAX = 5`.
pub(crate) const STICKY_MAX_ROWS: usize = 5;
/// Maximum upward scan distance (lines) bounding cost on huge files.
const SCAN_UP_LINES: usize = 2_000;
/// Maximum header text bytes kept per sticky row.
const MAX_HEADER_BYTES: usize = 160;

/// Returns at most 40% of visible rows and never more than `STICKY_MAX_ROWS`.
#[inline]
pub(crate) fn sticky_limit(visible_rows: usize) -> usize {
    (visible_rows * 2 / 5).min(STICKY_MAX_ROWS)
}

/// Computes enclosing structural or Markdown heading sticky headers for `top_line_1based`.
///
/// Returns headers ordered outermost (`depth = 0`) to innermost. Returns empty when at the
/// top of the file, when the viewport is too short (`< 6` rows), or for single-line scopes.
pub(crate) fn compute_sticky_headers(
    buffer: &TextBuffer,
    path: &str,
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
        compute_indent_headers(buffer, top_zero, max_rows)
    };
    if headers.len() > max_rows {
        let drop_count = headers.len() - max_rows;
        headers.drain(..drop_count);
    }
    for (depth, header) in headers.iter_mut().enumerate() {
        header.depth = depth;
    }
    headers
}

/// Computes enclosing Markdown ATX headings outside fenced code blocks.
fn compute_markdown_headers(
    buffer: &TextBuffer,
    top_zero: usize,
    max_rows: usize,
) -> Vec<StickyHeaderView> {
    let start_scan = top_zero.saturating_sub(SCAN_UP_LINES);
    let mut open: Vec<(usize, u64, String)> = Vec::new();
    let mut fenced = false;
    for line_idx in start_scan..top_zero {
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
    if open.len() > max_rows {
        let drop_count = open.len() - max_rows;
        open.drain(..drop_count);
    }
    open.into_iter()
        .enumerate()
        .map(|(depth, (_, line, text))| StickyHeaderView { line, text, depth })
        .collect()
}

/// Computes enclosing indentation/declaration scopes scanning upward from `top_zero`.
fn compute_indent_headers(
    buffer: &TextBuffer,
    top_zero: usize,
    max_rows: usize,
) -> Vec<StickyHeaderView> {
    let Some(anchor_line) = read_line_trimmed_end(buffer, top_zero) else {
        return Vec::new();
    };
    let anchor_trimmed = anchor_line.trim_start();
    // Skip empty/closing-only anchors by scanning downward? Use the nearest non-blank line at or above.
    let mut threshold = if anchor_trimmed.is_empty() || is_closing_only(anchor_trimmed) {
        find_reference_indent(buffer, top_zero).unwrap_or(0)
    } else {
        leading_indent_cols(&anchor_line)
    };
    if threshold == 0 {
        return Vec::new();
    }
    let min_scan = top_zero.saturating_sub(SCAN_UP_LINES);
    let mut collected_rev: Vec<StickyHeaderView> = Vec::new();
    for line_idx in (min_scan..top_zero).rev() {
        let Some(raw) = read_line_trimmed_end(buffer, line_idx) else {
            continue;
        };
        let trimmed = raw.trim_start();
        if trimmed.is_empty() || is_comment_line(trimmed) || is_closing_only(trimmed) {
            continue;
        }
        let indent = leading_indent_cols(&raw);
        if indent < threshold {
            if is_scope_header_candidate(trimmed) {
                let line_num = (line_idx as u64) + 1;
                if collected_rev.last().is_none_or(|prev| prev.line != line_num) {
                    collected_rev.push(StickyHeaderView {
                        line: line_num,
                        text: clip_header(&raw),
                        depth: 0,
                    });
                }
            }
            threshold = indent;
            if indent == 0 || collected_rev.len() >= max_rows {
                break;
            }
        }
    }
    collected_rev.reverse();
    collected_rev
}

/// Finds the nearest preceding non-blank, non-comment line indent when `top_zero` is blank.
fn find_reference_indent(buffer: &TextBuffer, top_zero: usize) -> Option<usize> {
    let min_scan = top_zero.saturating_sub(32);
    for line_idx in (min_scan..top_zero).rev() {
        let raw = read_line_trimmed_end(buffer, line_idx)?;
        let trimmed = raw.trim_start();
        if !trimmed.is_empty() && !is_comment_line(trimmed) {
            return Some(leading_indent_cols(&raw));
        }
    }
    None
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
    let root = parent.child(9);
    writer.container(root, context.styles.shell.editor.lines_col, |writer| {
        for (idx, header) in headers.iter().enumerate() {
            let row_node = root.child(idx as u64 + 1);
            writer.begin_container(row_node, context.styles.shell.editor.row_active);
            writer.on_click(context.routes.jump_to_line.bind(header.line));
            writer.container(
                row_node.child(1),
                context.styles.shell.editor.gutter,
                |writer| {
                    let num = header.line.to_string();
                    writer.text_styled(
                        row_node.child(2),
                        context.editor_font_tier.gutter_dim,
                        &num,
                    );
                    writer.begin_container(row_node.child(8), context.styles.shell.editor.fold_slot);
                    writer.end();
                },
            );
            writer.container(
                row_node.child(3),
                context.styles.shell.editor.code_layer,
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

fn leading_indent_cols(line: &str) -> usize {
    let mut cols = 0usize;
    for ch in line.chars() {
        match ch {
            ' ' => cols += 1,
            '\t' => cols += 4,
            _ => break,
        }
    }
    cols
}

fn is_comment_line(trimmed: &str) -> bool {
    trimmed.starts_with("//")
        || trimmed.starts_with('#') && !trimmed.starts_with("#[") && !trimmed.starts_with("#![")
        || trimmed.starts_with("/*")
        || trimmed.starts_with('*')
        || trimmed.starts_with("--")
}

fn is_closing_only(trimmed: &str) -> bool {
    matches!(trimmed, "}" | "};" | ")" | ");" | "]" | "];" | "end")
}

fn is_scope_header_candidate(trimmed: &str) -> bool {
    if trimmed.ends_with('{') || trimmed.ends_with(':') {
        return true;
    }
    const PREFIXES: &[&str] = &[
        "pub ", "pub(", "fn ", "async fn ", "struct ", "enum ", "impl", "trait ", "mod ",
        "class ", "def ", "async def ", "function ", "export ", "interface ", "type ",
    ];
    PREFIXES.iter().any(|p| trimmed.starts_with(p))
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
    fn rust_nested_scopes_return_outermost_to_innermost_and_skip_top_of_file() {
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
        assert!(compute_sticky_headers(&buf, "src/lib.rs", 1, 20).is_empty());
        let headers = compute_sticky_headers(&buf, "src/lib.rs", 5, 20);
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
        let headers = compute_sticky_headers(&buf, "README.md", 8, 20);
        let lines: Vec<u64> = headers.iter().map(|h| h.line).collect();
        assert_eq!(lines, vec![1, 6, 7]);
        assert!(headers[0].text.starts_with("# Top"));
        assert!(headers[1].text.starts_with("## Sub"));
        assert!(headers[2].text.starts_with("### Leaf"));
    }
}
