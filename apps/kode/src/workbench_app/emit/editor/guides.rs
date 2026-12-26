// @author kongweiguang
#![deny(unsafe_code)]

//! Pure indent-guide depth and column-ruler geometry helpers for editor rows.
//!
//! Keeps vertical guide computation decoupled from rendering so rulers and indent guides
//! align identically across ASCII, tabs, and `2×`-wide CJK monospace grids.

/// Default vertical ruler column (classic 80-column guide when `editor.rulers` is unset).
#[allow(dead_code, reason = "Consumed by editor row guides and live overlay tests")]
pub(crate) const DEFAULT_RULER_COLUMN: usize = 80;

/// Computes 0-based indent-guide column positions for one editor line.
///
/// Tabs advance to the next multiple of `tab_size`; empty lines return no guides so the
/// caller can inherit surrounding block depth only when desired.
#[allow(dead_code, reason = "Consumed by editor guide overlay emission and tests")]
#[must_use]
pub(crate) fn compute_indent_guide_columns(line: &str, tab_size: usize) -> Vec<usize> {
    let step = tab_size.max(1);
    let mut cols = 0_usize;
    let mut has_content = false;
    for ch in line.chars() {
        match ch {
            ' ' => cols = cols.saturating_add(1),
            '\t' => cols = (cols / step + 1).saturating_mul(step),
            _ => {
                has_content = true;
                break;
            }
        }
    }
    if !has_content || cols < step {
        return Vec::new();
    }
    let levels = cols / step;
    (1..levels).map(|level| level * step).collect()
}

/// Returns whether a line's display width crosses or reaches the configured vertical ruler column.
#[allow(dead_code, reason = "Consumed by editor ruler indicator and tests")]
#[must_use]
pub(crate) fn exceeds_ruler_column(display_cols: usize, ruler_col: usize) -> bool {
    ruler_col > 0 && display_cols >= ruler_col
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indent_guide_columns_track_spaces_and_tabs() {
        assert_eq!(compute_indent_guide_columns("fn a() {}", 4), Vec::<usize>::new());
        assert_eq!(compute_indent_guide_columns("    let x = 1;", 4), Vec::<usize>::new());
        assert_eq!(compute_indent_guide_columns("        let y = 2;", 4), vec![4]);
        assert_eq!(compute_indent_guide_columns("\t\t\tinner()", 4), vec![4, 8]);
        assert_eq!(compute_indent_guide_columns("      six_spaces", 2), vec![2, 4]);
        assert_eq!(compute_indent_guide_columns("        ", 4), Vec::<usize>::new());
    }

    #[test]
    fn ruler_column_boundary_matches_expected_width() {
        assert!(!exceeds_ruler_column(79, DEFAULT_RULER_COLUMN));
        assert!(exceeds_ruler_column(80, DEFAULT_RULER_COLUMN));
        assert!(!exceeds_ruler_column(120, 0));
    }
}
