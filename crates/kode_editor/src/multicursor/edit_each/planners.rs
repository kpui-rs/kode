// @author kongweiguang
#![deny(unsafe_code)]

//! Per-cursor and per-line edit planners used by [`super::SelectionSet::edit_each`].

use kode_buffer::LineEnding;

use super::{CursorId, CursorRange, MultiCursorEditOptions, PlannedUnit};
use crate::editing_helpers::{
    AutoPairDecision, LinePrefixDelta, inside_empty_pair, newline_between_brackets,
    plan_pair_insert, toggle_line_comments_with_deltas,
};

pub(super) fn plan_insert_unit(
    text: &str,
    sel: CursorRange,
    raw: &str,
    options: &MultiCursorEditOptions,
    is_primary: bool,
) -> PlannedUnit {
    let start = clamp_char_boundary(text, sel.start());
    let end = clamp_char_boundary(text, sel.end()).max(start);
    let mut chars = raw.chars();
    if options.auto_pairs
        && let (Some(ch), None) = (chars.next(), chars.next())
    {
        let prev = text[..start].chars().next_back();
        let next = text[end..].chars().next();
        match plan_pair_insert(options.language, ch, start < end, prev, next) {
            AutoPairDecision::SkipClosing => {
                let skip_len = ch.len_utf8();
                return PlannedUnit {
                    start: end,
                    end,
                    replacement: String::new(),
                    result_cursor: (skip_len, skip_len),
                    primary_id: sel.id,
                    is_primary,
                };
            }
            AutoPairDecision::InsertPair { open, close } => {
                let inner = &text[start..end];
                let mut replacement =
                    String::with_capacity(open.len_utf8() + inner.len() + close.len_utf8());
                replacement.push(open);
                replacement.push_str(inner);
                replacement.push(close);
                let inner_start = open.len_utf8();
                let inner_end = inner_start + inner.len();
                return PlannedUnit {
                    start,
                    end,
                    replacement,
                    result_cursor: (inner_start, inner_end),
                    primary_id: sel.id,
                    is_primary,
                };
            }
            AutoPairDecision::InsertLiteral => {}
        }
    }
    let normalized = kode_buffer::normalize_line_endings(raw, options.line_ending);
    let len = normalized.len();
    PlannedUnit {
        start,
        end,
        replacement: normalized,
        result_cursor: (len, len),
        primary_id: sel.id,
        is_primary,
    }
}

pub(super) fn plan_backspace_unit(
    text: &str,
    sel: CursorRange,
    options: &MultiCursorEditOptions,
    is_primary: bool,
) -> PlannedUnit {
    let start = clamp_char_boundary(text, sel.start());
    let end = clamp_char_boundary(text, sel.end()).max(start);
    if start < end {
        return PlannedUnit {
            start,
            end,
            replacement: String::new(),
            result_cursor: (0, 0),
            primary_id: sel.id,
            is_primary,
        };
    }
    if options.auto_pairs && inside_empty_pair(options.language, text, start) {
        let open = text[..start].chars().next_back().map_or(0, char::len_utf8);
        let close = text[start..].chars().next().map_or(0, char::len_utf8);
        return PlannedUnit {
            start: start - open,
            end: start + close,
            replacement: String::new(),
            result_cursor: (0, 0),
            primary_id: sel.id,
            is_primary,
        };
    }
    let del_start =
        if start >= 2 && text.as_bytes()[start - 2] == b'\r' && text.as_bytes()[start - 1] == b'\n'
        {
            start - 2
        } else {
            let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
            let prefix = &text[line_start..start];
            if !options.use_tabs && !prefix.is_empty() && prefix.bytes().all(|b| b == b' ') {
                let unit = options.tab_width.max(1);
                let target_col = (prefix.len() - 1) / unit * unit;
                line_start + target_col
            } else {
                text[..start]
                    .chars()
                    .next_back()
                    .map_or(start, |c| start - c.len_utf8())
            }
        };
    PlannedUnit {
        start: del_start,
        end: start,
        replacement: String::new(),
        result_cursor: (0, 0),
        primary_id: sel.id,
        is_primary,
    }
}

pub(super) fn plan_delete_unit(text: &str, sel: CursorRange, is_primary: bool) -> PlannedUnit {
    let start = clamp_char_boundary(text, sel.start());
    let end = clamp_char_boundary(text, sel.end()).max(start);
    if start < end {
        return PlannedUnit {
            start,
            end,
            replacement: String::new(),
            result_cursor: (0, 0),
            primary_id: sel.id,
            is_primary,
        };
    }
    let del_end = if text.as_bytes().get(start) == Some(&b'\r')
        && text.as_bytes().get(start + 1) == Some(&b'\n')
    {
        start + 2
    } else {
        text[start..]
            .chars()
            .next()
            .map_or(start, |c| start + c.len_utf8())
    };
    PlannedUnit {
        start,
        end: del_end,
        replacement: String::new(),
        result_cursor: (0, 0),
        primary_id: sel.id,
        is_primary,
    }
}

pub(super) fn plan_enter_unit(
    text: &str,
    sel: CursorRange,
    options: &MultiCursorEditOptions,
    is_primary: bool,
) -> PlannedUnit {
    let start = clamp_char_boundary(text, sel.start());
    let end = clamp_char_boundary(text, sel.end()).max(start);
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line_start..start];
    let after_end = text[end..].find('\n').map_or(text.len(), |rel| end + rel);
    let after = text[end..after_end].trim_end_matches('\r');
    if options.auto_indent
        && let Some((inserted, caret_rel)) = newline_between_brackets(
            before,
            after,
            options.tab_width,
            options.use_tabs,
            options.line_ending,
        )
    {
        return PlannedUnit {
            start,
            end,
            replacement: inserted,
            result_cursor: (caret_rel, caret_rel),
            primary_id: sel.id,
            is_primary,
        };
    }
    let mut inserted = options.line_ending.as_str().to_owned();
    if options.auto_indent {
        let indent = if options.use_tabs {
            let lead_len = before.len() - before.trim_start().len();
            let mut ind = before[..lead_len].to_owned();
            if before.trim_end().ends_with(['{', '(', '[', ':']) {
                ind.push('\t');
            }
            ind
        } else {
            crate::editing_helpers::auto_indent_after_newline(before, options.tab_width.max(1))
        };
        inserted.push_str(&indent);
    }
    let len = inserted.len();
    PlannedUnit {
        start,
        end,
        replacement: inserted,
        result_cursor: (len, len),
        primary_id: sel.id,
        is_primary,
    }
}

pub(super) fn plan_single_tab_unit(
    text: &str,
    sel: CursorRange,
    options: &MultiCursorEditOptions,
    is_primary: bool,
) -> PlannedUnit {
    let start = clamp_char_boundary(text, sel.start());
    let inserted = if options.use_tabs {
        "\t".to_owned()
    } else {
        let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
        let col = text[line_start..start].chars().count();
        let unit = options.tab_width.max(1);
        " ".repeat(unit - col % unit)
    };
    let len = inserted.len();
    PlannedUnit {
        start,
        end: start,
        replacement: inserted,
        result_cursor: (len, len),
        primary_id: sel.id,
        is_primary,
    }
}

pub(super) fn split_paste_lines(
    raw: &str,
    target: LineEnding,
    cursor_count: usize,
) -> Option<Vec<String>> {
    if cursor_count <= 1 {
        return None;
    }
    let normalized = kode_buffer::normalize_line_endings(raw, LineEnding::Lf);
    let trimmed = normalized.strip_suffix('\n').unwrap_or(&normalized);
    let lines: Vec<String> = trimmed
        .split('\n')
        .map(|line| kode_buffer::normalize_line_endings(line, target))
        .collect();
    (lines.len() == cursor_count).then_some(lines)
}

pub(super) fn plan_duplicate_units(
    text: &str,
    selections: &[CursorRange],
    primary_idx: usize,
    options: &MultiCursorEditOptions,
) -> Vec<PlannedUnit> {
    let all_partial_inline = !selections.is_empty()
        && selections.iter().all(|&sel| is_partial_single_line(text, sel));
    if all_partial_inline {
        return selections
            .iter()
            .enumerate()
            .map(|(idx, &sel)| {
                let s = clamp_char_boundary(text, sel.start());
                let e = clamp_char_boundary(text, sel.end()).max(s);
                let span = &text[s..e];
                let mut rep = String::with_capacity(span.len().saturating_mul(2));
                rep.push_str(span);
                rep.push_str(span);
                PlannedUnit {
                    start: s,
                    end: e,
                    replacement: rep,
                    result_cursor: (span.len(), span.len().saturating_mul(2)),
                    primary_id: sel.id,
                    is_primary: idx == primary_idx,
                }
            })
            .collect();
    }
    let eol = options.line_ending.as_str();
    merge_line_groups(text, selections, primary_idx)
        .into_iter()
        .map(|(first, last, group_id, is_primary, anchor, head)| {
            let (block_start, block_end) = lines_byte_span(text, first, last);
            let block = &text[block_start..block_end];
            let mut rep = String::with_capacity(block.len().saturating_mul(2) + eol.len());
            rep.push_str(block);
            rep.push_str(eol);
            rep.push_str(block);
            let copy_start = block.len() + eol.len();
            let result_cursor = if anchor == head {
                let rel = head.saturating_sub(block_start).min(block.len());
                (copy_start + rel, copy_start + rel)
            } else {
                (copy_start, copy_start + block.len())
            };
            PlannedUnit {
                start: block_start,
                end: block_end,
                replacement: rep,
                result_cursor,
                primary_id: group_id,
                is_primary,
            }
        })
        .collect()
}

fn is_partial_single_line(text: &str, sel: CursorRange) -> bool {
    if sel.is_empty() {
        return false;
    }
    let s = clamp_char_boundary(text, sel.start());
    let e = clamp_char_boundary(text, sel.end()).max(s);
    if s >= e {
        return false;
    }
    let first = line_index_of(text, s);
    let last = line_index_of(text, e);
    if first != last {
        return false;
    }
    let (ls, le) = lines_byte_span(text, first, first);
    s > ls || e < le
}

pub(super) fn merge_line_groups(
    text: &str,
    selections: &[CursorRange],
    primary_idx: usize,
) -> Vec<(usize, usize, CursorId, bool, usize, usize)> {
    let mut groups: Vec<(usize, usize, CursorId, bool, usize, usize)> = Vec::new();
    for (idx, sel) in selections.iter().enumerate() {
        let first = line_index_of(text, sel.start());
        let mut last = line_index_of(text, sel.end());
        if last > first && text[..clamp_char_boundary(text, sel.end())].ends_with('\n') {
            last -= 1;
        }
        let is_primary = idx == primary_idx;
        if let Some(prev) = groups.last_mut()
            && first <= prev.1
        {
            prev.1 = prev.1.max(last);
            if is_primary {
                prev.2 = sel.id;
                prev.3 = true;
                prev.4 = sel.anchor;
                prev.5 = sel.head;
            }
            continue;
        }
        groups.push((first, last, sel.id, is_primary, sel.anchor, sel.head));
    }
    groups
}

pub(super) fn lines_byte_span(text: &str, first_line: usize, last_line: usize) -> (usize, usize) {
    let mut start = 0_usize;
    let mut end = text.len();
    let mut line = 0_usize;
    for (idx, b) in text.bytes().enumerate() {
        if line == first_line && idx > 0 && text.as_bytes()[idx - 1] == b'\n' {
            start = idx;
        }
        if b == b'\n' {
            if line == last_line {
                end = if idx > 0 && text.as_bytes()[idx - 1] == b'\r' {
                    idx - 1
                } else {
                    idx
                };
                break;
            }
            line += 1;
            if line == first_line {
                start = idx + 1;
            }
        }
    }
    (start.min(text.len()), end.min(text.len()))
}

pub(super) fn indent_block(
    block: &str,
    options: &MultiCursorEditOptions,
) -> (String, Vec<LinePrefixDelta>) {
    let unit = if options.use_tabs {
        "\t".to_owned()
    } else {
        " ".repeat(options.tab_width.max(1))
    };
    let mut out = String::with_capacity(block.len() + unit.len() * 2);
    let mut deltas = Vec::new();
    for (idx, part) in block.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let (body, cr) = part.strip_suffix('\r').map_or((part, ""), |b| (b, "\r"));
        if !body.trim().is_empty() {
            out.push_str(&unit);
            deltas.push(LinePrefixDelta {
                pos: 0,
                delta_bytes: unit.len() as isize,
                appended_suffix: false,
            });
        } else {
            deltas.push(LinePrefixDelta::default());
        }
        out.push_str(body);
        out.push_str(cr);
    }
    (out, deltas)
}

pub(super) fn outdent_block(
    block: &str,
    options: &MultiCursorEditOptions,
) -> (String, Vec<LinePrefixDelta>) {
    let width = options.tab_width.max(1);
    let mut out = String::with_capacity(block.len());
    let mut deltas = Vec::new();
    for (idx, part) in block.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let (body, cr) = part.strip_suffix('\r').map_or((part, ""), |b| (b, "\r"));
        let (stripped, removed) = if let Some(rest) = body.strip_prefix('\t') {
            (rest, 1_usize)
        } else {
            let spaces = body.bytes().take(width).take_while(|&b| b == b' ').count();
            (&body[spaces..], spaces)
        };
        deltas.push(LinePrefixDelta {
            pos: 0,
            delta_bytes: -(removed as isize),
            appended_suffix: false,
        });
        out.push_str(stripped);
        out.push_str(cr);
    }
    (out, deltas)
}

pub(super) fn toggle_comment_block(
    block: &str,
    prefix: &str,
    suffix: &str,
) -> (String, Vec<LinePrefixDelta>) {
    let cr_flags: Vec<bool> = block.split('\n').map(|l| l.ends_with('\r')).collect();
    let stripped: Vec<&str> = block
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let (toggled, deltas) = toggle_line_comments_with_deltas(&stripped, prefix, suffix);
    let mut out = String::with_capacity(block.len() + 16);
    for (idx, (line, has_cr)) in toggled.into_iter().zip(cr_flags).enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(&line);
        if has_cr {
            out.push('\r');
        }
    }
    (out, deltas)
}

fn line_index_of(text: &str, offset: usize) -> usize {
    text[..clamp_char_boundary(text, offset)]
        .bytes()
        .filter(|&b| b == b'\n')
        .count()
}

pub(super) fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut pos = offset.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}
