// @author kongweiguang
#![deny(unsafe_code)]

//! Language-aware line comment prefix lookup and uniform block toggling.

use crate::Language;

/// Returns the `(prefix, suffix)` comment delimiter pair for line-comment toggling.
///
/// Returns `None` when no language is selected or when the format has no single-line
/// toggle convention (such as Markdown).
#[must_use]
pub const fn comment_prefix_for(
    language: Option<Language>,
) -> Option<(&'static str, &'static str)> {
    let Some(language) = language else {
        return None;
    };
    match language {
        Language::Rust
        | Language::C
        | Language::Cpp
        | Language::CSharp
        | Language::Hlsl
        | Language::Glsl
        | Language::Wgsl
        | Language::Java
        | Language::Kotlin
        | Language::JavaScript
        | Language::TypeScript
        | Language::Jsx
        | Language::Tsx
        | Language::Go
        | Language::Php
        | Language::Swift
        | Language::Zig
        | Language::Json => Some(("// ", "")),
        Language::Python
        | Language::Ruby
        | Language::Toml
        | Language::Yaml
        | Language::GitIgnore
        | Language::Shell
        | Language::PowerShell
        | Language::Dockerfile
        | Language::Makefile
        | Language::CMake => Some(("# ", "")),
        Language::Sql | Language::Lua => Some(("-- ", "")),
        Language::Ini => Some(("; ", "")),
        Language::Html | Language::Xml | Language::Markdown => Some(("<!-- ", " -->")),
        Language::Css => Some(("/* ", " */")),
    }
}

/// Returns the `(prefix, suffix)` line-comment delimiters for a file path.
///
/// Falls back to case-insensitive extension matching for languages not yet represented in
/// [`Language`] (such as Haskell `.hs`/`.lhs`) so comment toggling stays language-aware.
#[must_use]
pub fn comment_prefix_for_path(path: &str) -> Option<(&'static str, &'static str)> {
    if let Some(pair) = comment_prefix_for(Language::from_path(path)) {
        return Some(pair);
    }
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let ext = name.rsplit_once('.').map(|(_, ext)| ext)?;
    if ext.eq_ignore_ascii_case("hs") || ext.eq_ignore_ascii_case("lhs") {
        Some(("-- ", ""))
    } else {
        None
    }
}

/// Per-line prefix byte edit used to preserve caret and selection offsets across line commands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinePrefixDelta {
    /// Byte offset inside the line where the prefix was inserted or removed.
    pub pos: usize,
    /// Signed byte length change (`> 0` for insert, `< 0` for removal).
    pub delta_bytes: isize,
    /// Whether commenting appended a non-empty suffix at the end of the line.
    pub appended_suffix: bool,
}

/// Uniformly comments or uncomments `lines` using `(prefix, suffix)`.
///
/// Non-empty lines are uncommented only when every non-empty line is already commented.
/// When commenting, `prefix` is inserted at the shared minimum indentation across all
/// non-empty lines so blocks stay visually aligned and round-trip cleanly.
#[must_use]
pub fn toggle_line_comments(lines: &[&str], prefix: &str, suffix: &str) -> Vec<String> {
    toggle_line_comments_with_deltas(lines, prefix, suffix).0
}

/// Same as [`toggle_line_comments`], also returning per-line prefix edit deltas for cursor mapping.
#[must_use]
pub fn toggle_line_comments_with_deltas(
    lines: &[&str],
    prefix: &str,
    suffix: &str,
) -> (Vec<String>, Vec<LinePrefixDelta>) {
    if lines.is_empty() || (prefix.is_empty() && suffix.is_empty()) {
        return (
            lines.iter().map(|line| (*line).to_owned()).collect(),
            vec![LinePrefixDelta::default(); lines.len()],
        );
    }
    let mut has_non_empty = false;
    let mut all_commented = true;
    let mut min_indent = usize::MAX;
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        has_non_empty = true;
        if !line_is_commented(line, prefix, suffix) {
            all_commented = false;
        }
        let indent = line.len() - line.trim_start().len();
        min_indent = min_indent.min(indent);
    }
    if !has_non_empty {
        return (
            lines.iter().map(|line| (*line).to_owned()).collect(),
            vec![LinePrefixDelta::default(); lines.len()],
        );
    }
    let mut out_lines = Vec::with_capacity(lines.len());
    let mut deltas = Vec::with_capacity(lines.len());
    for line in lines {
        if line.trim().is_empty() {
            out_lines.push((*line).to_owned());
            deltas.push(LinePrefixDelta::default());
        } else if all_commented {
            let (next, delta) = uncomment_line_with_delta(line, prefix, suffix);
            out_lines.push(next);
            deltas.push(delta);
        } else {
            let insert_at = super::clamp_char_boundary(line, min_indent);
            let mut out = String::with_capacity(line.len() + prefix.len() + suffix.len());
            out.push_str(&line[..insert_at]);
            out.push_str(prefix);
            out.push_str(&line[insert_at..]);
            out.push_str(suffix);
            out_lines.push(out);
            deltas.push(LinePrefixDelta {
                pos: insert_at,
                delta_bytes: prefix.len() as isize,
                appended_suffix: !suffix.is_empty(),
            });
        }
    }
    (out_lines, deltas)
}

/// Maps block-relative `(anchor, head)` byte offsets across a line-by-line prefix/suffix transform.
///
/// Offsets beyond `old_block.len()` (such as a selection ending at column 0 of the following line)
/// preserve their trailing distance past `new_block.len()`.
#[must_use]
pub fn map_block_offsets(
    old_block: &str,
    new_block: &str,
    rel_anchor: usize,
    rel_head: usize,
    deltas: &[LinePrefixDelta],
) -> (usize, usize) {
    let is_collapsed = rel_anchor == rel_head;
    let sel_start = rel_anchor.min(rel_head);
    let pin_start_col0 = !is_collapsed && sel_start == 0;
    let map_one = |rel: usize, is_sel_start: bool, is_sel_end: bool| -> usize {
        if rel > old_block.len() {
            return new_block.len().saturating_add(rel - old_block.len());
        }
        let mut old_pos = 0_usize;
        let mut new_pos = 0_usize;
        let mut old_iter = old_block.split('\n');
        let mut new_iter = new_block.split('\n');
        let mut idx = 0_usize;
        loop {
            let (Some(old_raw), Some(new_raw)) = (old_iter.next(), new_iter.next()) else {
                return new_block.len();
            };
            let old_body = old_raw.strip_suffix('\r').unwrap_or(old_raw);
            let new_body = new_raw.strip_suffix('\r').unwrap_or(new_raw);
            let old_line_end = old_pos + old_raw.len();
            if rel <= old_line_end {
                let col = rel.saturating_sub(old_pos).min(old_body.len());
                let delta = deltas.get(idx).copied().unwrap_or_default();
                let pin_col0 = is_sel_start && pin_start_col0 && col == 0;
                let mapped_col = if is_sel_end
                    && !is_collapsed
                    && delta.appended_suffix
                    && col == old_body.len()
                {
                    new_body.len()
                } else {
                    map_line_col(col, new_body, delta, pin_col0)
                };
                return new_pos + mapped_col;
            }
            old_pos = old_line_end + 1;
            new_pos = new_pos + new_raw.len() + 1;
            idx += 1;
        }
    };
    let anchor_is_start = rel_anchor <= rel_head;
    let head_is_start = rel_head < rel_anchor;
    let new_anchor = map_one(rel_anchor, anchor_is_start, !anchor_is_start);
    let new_head = map_one(rel_head, head_is_start, !head_is_start);
    (new_anchor, new_head)
}

fn map_line_col(col: usize, new_body: &str, delta: LinePrefixDelta, pin_col0: bool) -> usize {
    let raw = if delta.delta_bytes > 0 {
        let added = delta.delta_bytes as usize;
        if col < delta.pos || (col == delta.pos && pin_col0) {
            col
        } else {
            col.saturating_add(added)
        }
    } else if delta.delta_bytes < 0 {
        let removed = delta.delta_bytes.unsigned_abs();
        if col <= delta.pos {
            col
        } else if col <= delta.pos.saturating_add(removed) {
            delta.pos
        } else {
            col.saturating_sub(removed)
        }
    } else {
        col
    };
    super::clamp_char_boundary(new_body, raw)
}

/// Reports whether a non-empty line already carries the comment prefix (and suffix, if any).
fn line_is_commented(line: &str, prefix: &str, suffix: &str) -> bool {
    let body = line.trim_start();
    let trimmed_prefix = prefix.trim_end();
    let has_prefix = body.starts_with(prefix)
        || (!trimmed_prefix.is_empty() && body.starts_with(trimmed_prefix));
    if !has_prefix {
        return false;
    }
    if suffix.is_empty() {
        return true;
    }
    let tail = body.trim_end();
    let trimmed_suffix = suffix.trim_start();
    tail.ends_with(suffix) || (!trimmed_suffix.is_empty() && tail.ends_with(trimmed_suffix))
}

/// Removes one comment prefix/suffix pair from a line previously validated by `line_is_commented`.
fn uncomment_line_with_delta(line: &str, prefix: &str, suffix: &str) -> (String, LinePrefixDelta) {
    let leading_len = line.len() - line.trim_start().len();
    let leading = &line[..leading_len];
    let body = &line[leading_len..];
    let trimmed_prefix = prefix.trim_end();
    let after_prefix = body
        .strip_prefix(prefix)
        .or_else(|| {
            (!trimmed_prefix.is_empty())
                .then(|| body.strip_prefix(trimmed_prefix))
                .flatten()
        })
        .unwrap_or(body);
    let removed_prefix = body.len().saturating_sub(after_prefix.len());
    let inner = if suffix.is_empty() {
        after_prefix
    } else {
        let trimmed_end_len = after_prefix.trim_end().len();
        let without_trailing = &after_prefix[..trimmed_end_len];
        let trimmed_suffix = suffix.trim_start();
        without_trailing
            .strip_suffix(suffix)
            .or_else(|| {
                (!trimmed_suffix.is_empty())
                    .then(|| without_trailing.strip_suffix(trimmed_suffix))
                    .flatten()
            })
            .unwrap_or(without_trailing)
    };
    let mut out = String::with_capacity(leading.len() + inner.len());
    out.push_str(leading);
    out.push_str(inner);
    let delta = LinePrefixDelta {
        pos: leading_len,
        delta_bytes: -(removed_prefix as isize),
        appended_suffix: false,
    };
    (out, delta)
}
