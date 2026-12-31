// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded active-scope vertical indent guide computation with blank-line propagation.

/// Maximum number of lines scanned above and below the caret when locating the active scope.
///
/// Bounding the scan window guarantees constant-time work per frame even on 20k+ line files
/// while comfortably covering typical functions, loops, and `impl` blocks.
pub const MAX_ACTIVE_SCOPE_SCAN_LINES: usize = 512;

/// Innermost enclosing indentation scope around the primary caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveScopeGuide {
    /// Zero-based visual column where the active vertical guide hairline is drawn.
    pub column: usize,
    /// Inclusive starting line index of the active scope within the input slice.
    pub start_line: usize,
    /// Inclusive ending line index of the active scope within the input slice.
    pub end_line: usize,
}

/// One vertical indent guide column on a row with active-scope emphasis state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndentGuideMark {
    /// Zero-based visual column aligned to a multiple of `tab_spaces`.
    pub column: usize,
    /// Whether this guide belongs to the caret's innermost enclosing scope range.
    pub active: bool,
}

/// Computes leading whitespace width in columns, returning `None` for blank lines.
fn non_blank_indent_cols(line: &str, tab_spaces: usize) -> Option<usize> {
    let step = tab_spaces.max(1);
    let mut cols = 0_usize;
    for ch in line.chars() {
        match ch {
            ' ' => cols = cols.saturating_add(1),
            '\t' => cols = cols.saturating_add(step - (cols % step)),
            _ => return Some(cols),
        }
    }
    None
}

/// Fills blank-line indent depths with the minimum of the nearest surrounding non-blank depths.
///
/// Preserves continuous guide hairlines across empty lines inside a block without bridging
/// across shallower top-level separators.
fn resolve_effective_depths(lines: &[&str], tab_spaces: usize) -> Vec<usize> {
    let mut raw: Vec<Option<usize>> = lines
        .iter()
        .map(|line| non_blank_indent_cols(line, tab_spaces).map(|cols| cols / tab_spaces))
        .collect();
    let mut left_levels = vec![0_usize; lines.len()];
    let mut last_seen = 0_usize;
    for (idx, level) in raw.iter().enumerate() {
        if let Some(depth) = *level {
            last_seen = depth;
        }
        left_levels[idx] = last_seen;
    }
    last_seen = 0_usize;
    for idx in (0..lines.len()).rev() {
        if let Some(depth) = raw[idx] {
            last_seen = depth;
        } else {
            raw[idx] = Some(left_levels[idx].min(last_seen));
        }
    }
    raw.into_iter().map(|depth| depth.unwrap_or(0)).collect()
}

/// Derives the innermost enclosing active scope from pre-resolved effective depths.
fn active_scope_from_depths(
    depths: &[usize],
    cursor_line_idx: usize,
    tab_spaces: usize,
) -> Option<ActiveScopeGuide> {
    let cursor_depth = depths.get(cursor_line_idx).copied()?;
    let active_level = cursor_depth.checked_sub(1)?;
    let mut start_line = cursor_line_idx;
    while start_line > 0 && depths[start_line - 1] >= cursor_depth {
        start_line -= 1;
    }
    let mut end_line = cursor_line_idx;
    while end_line + 1 < depths.len() && depths[end_line + 1] >= cursor_depth {
        end_line += 1;
    }
    Some(ActiveScopeGuide {
        column: active_level.saturating_mul(tab_spaces),
        start_line,
        end_line,
    })
}

/// Computes the innermost active scope indent guide around `cursor_line_idx`.
///
/// Only inspects at most `MAX_ACTIVE_SCOPE_SCAN_LINES` lines above and below the caret so
/// runtime stays bounded on arbitrarily large documents. Returns `None` when the caret sits
/// at indentation level `0`, when `lines` is empty, or when `tab_spaces == 0`.
#[must_use]
pub fn compute_active_scope_guide(
    lines: &[&str],
    cursor_line_idx: usize,
    tab_spaces: usize,
) -> Option<ActiveScopeGuide> {
    if lines.is_empty() || tab_spaces == 0 || cursor_line_idx >= lines.len() {
        return None;
    }
    let win_start = cursor_line_idx.saturating_sub(MAX_ACTIVE_SCOPE_SCAN_LINES);
    let win_end = cursor_line_idx
        .saturating_add(MAX_ACTIVE_SCOPE_SCAN_LINES)
        .saturating_add(1)
        .min(lines.len());
    let depths = resolve_effective_depths(&lines[win_start..win_end], tab_spaces);
    let local_cursor = cursor_line_idx - win_start;
    let scope = active_scope_from_depths(&depths, local_cursor, tab_spaces)?;
    Some(ActiveScopeGuide {
        column: scope.column,
        start_line: win_start + scope.start_line,
        end_line: win_start + scope.end_line,
    })
}

/// Computes per-row indent guide marks with active emphasis limited to the enclosing scope range.
///
/// Sibling blocks at the same indentation column stay inactive when separated by a shallower
/// line such as a closing brace.
#[must_use]
pub fn compute_indent_guides_with_active_scope(
    lines: &[&str],
    cursor_line_idx: usize,
    tab_spaces: usize,
) -> Vec<Vec<IndentGuideMark>> {
    if lines.is_empty() || tab_spaces == 0 {
        return Vec::new();
    }
    let depths = resolve_effective_depths(lines, tab_spaces);
    let active_scope = active_scope_from_depths(&depths, cursor_line_idx, tab_spaces);
    depths
        .into_iter()
        .enumerate()
        .map(|(row_idx, count)| {
            let in_range = active_scope
                .is_some_and(|scope| row_idx >= scope.start_line && row_idx <= scope.end_line);
            let active_col = active_scope.map(|scope| scope.column);
            (0..count)
                .map(|level| {
                    let column = level.saturating_mul(tab_spaces);
                    IndentGuideMark {
                        column,
                        active: in_range && active_col == Some(column),
                    }
                })
                .collect()
        })
        .collect()
}
