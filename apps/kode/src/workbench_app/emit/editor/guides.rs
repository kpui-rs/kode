// @author kongweiguang
#![deny(unsafe_code)]

//! Pure indent-guide depth and column-ruler geometry helpers for editor rows.
//!
//! Keeps vertical guide computation decoupled from rendering so rulers and indent guides
//! align identically across ASCII, tabs, and `2×`-wide CJK monospace grids.

/// Default vertical ruler column (classic 80-column guide when `editor.rulers` is unset).
#[allow(
    dead_code,
    reason = "Consumed by editor row guides and live overlay tests"
)]
pub(crate) const DEFAULT_RULER_COLUMN: usize = 80;
/// Base gutter width fallback when `cell_width_px` is invalid or non-positive.
pub(crate) const GUTTER_BASE_WIDTH_PX: f32 = 61.0;
/// Fixed horizontal space reserved for fold chevron (`16px`), Git bar (`7px`), two `6px` gaps,
/// and right inset (`12px`) so line numbers never touch or crowd fold chevrons.
pub(crate) const GUTTER_CHROME_WIDTH_PX: f32 = 16.0 + 7.0 + 24.0;

/// Returns the fixed horizontal width reserved for the line-number digit column.
///
/// Computed once from `total_lines.max(1)` (minimum 3 digits) so every row `1..=total_lines`
/// occupies identical width and neither line numbers nor the blame gutter ever step horizontally
/// across digit boundaries such as `9 -> 10` or `99 -> 100`.
#[must_use]
pub(crate) fn line_number_col_width_px(total_lines: u64, cell_width_px: f32) -> f32 {
    if !cell_width_px.is_finite() || cell_width_px <= 0.0 {
        return GUTTER_BASE_WIDTH_PX - GUTTER_CHROME_WIDTH_PX;
    }
    let digits = decimal_digits(total_lines.max(1)).max(3) as f32;
    (digits * cell_width_px).ceil()
}

/// Returns the line-number gutter width for `total_lines` and the measured cell width.
///
/// Scales dynamically with `cell_width_px` for every digit bucket (minimum 3 digits) so larger
/// code fonts (`16px`–`24px`) never crowd or clip line numbers, while staying constant during
/// ordinary scrolling and caret movement within the same digit bucket.
#[must_use]
pub(crate) fn gutter_width_px(total_lines: u64, cell_width_px: f32) -> f32 {
    if !cell_width_px.is_finite() || cell_width_px <= 0.0 {
        return GUTTER_BASE_WIDTH_PX;
    }
    let digits = decimal_digits(total_lines.max(1)).max(3) as f32;
    (digits * cell_width_px + GUTTER_CHROME_WIDTH_PX).round()
}

fn decimal_digits(mut value: u64) -> usize {
    let mut digits = 1_usize;
    while value >= 10 {
        value /= 10;
        digits += 1;
    }
    digits
}

/// Computes 0-based indent-guide column positions for one editor line.
///
/// Tabs advance to the next multiple of `tab_size`; empty lines return no guides so the
/// caller can inherit surrounding block depth only when desired.
#[allow(
    dead_code,
    reason = "Consumed by editor guide overlay emission and tests"
)]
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
        assert_eq!(
            compute_indent_guide_columns("fn a() {}", 4),
            Vec::<usize>::new()
        );
        assert_eq!(
            compute_indent_guide_columns("    let x = 1;", 4),
            Vec::<usize>::new()
        );
        assert_eq!(
            compute_indent_guide_columns("        let y = 2;", 4),
            vec![4]
        );
        assert_eq!(compute_indent_guide_columns("\t\t\tinner()", 4), vec![4, 8]);
        assert_eq!(
            compute_indent_guide_columns("      six_spaces", 2),
            vec![2, 4]
        );
        assert_eq!(
            compute_indent_guide_columns("        ", 4),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn ruler_column_boundary_matches_expected_width() {
        assert!(!exceeds_ruler_column(79, DEFAULT_RULER_COLUMN));
        assert!(exceeds_ruler_column(80, DEFAULT_RULER_COLUMN));
        assert!(!exceeds_ruler_column(120, 0));
    }

    #[test]
    fn gutter_width_only_changes_on_digit_bucket_crossing() {
        // Stable within the 3-digit bucket and scales with cell_width_px across all font sizes.
        assert_eq!(gutter_width_px(1, 8.0), 3.0 * 8.0 + GUTTER_CHROME_WIDTH_PX);
        assert_eq!(gutter_width_px(999, 8.0), 3.0 * 8.0 + GUTTER_CHROME_WIDTH_PX);
        assert_eq!(gutter_width_px(1_000, 8.0), 4.0 * 8.0 + GUTTER_CHROME_WIDTH_PX);
        assert_eq!(gutter_width_px(9_999, 8.0), 4.0 * 8.0 + GUTTER_CHROME_WIDTH_PX);
        assert_eq!(gutter_width_px(10_000, 8.0), 5.0 * 8.0 + GUTTER_CHROME_WIDTH_PX);
        assert_eq!(gutter_width_px(100_000, 8.0), 6.0 * 8.0 + GUTTER_CHROME_WIDTH_PX);
        // Large fonts (e.g. 24px -> ~14px cell) expand proportionally instead of clipping.
        assert!(gutter_width_px(1_000, 14.0) > gutter_width_px(1_000, 8.0) + 20.0);
        // Invalid cell widths fall back to the base width instead of producing NaN.
        assert_eq!(gutter_width_px(10_000, f32::NAN), GUTTER_BASE_WIDTH_PX);
    }

    #[test]
    fn line_number_col_width_is_constant_across_digit_steps_and_fits_gutter_chrome() {
        for cell_w in [6.0_f32, 7.2, 7.8, 8.4, 9.6, 12.0, 14.5] {
            assert_eq!(
                line_number_col_width_px(1, cell_w),
                line_number_col_width_px(9, cell_w)
            );
            assert_eq!(
                line_number_col_width_px(9, cell_w),
                line_number_col_width_px(10, cell_w)
            );
            assert_eq!(
                line_number_col_width_px(10, cell_w),
                line_number_col_width_px(23, cell_w)
            );
            assert_eq!(
                line_number_col_width_px(23, cell_w),
                line_number_col_width_px(999, cell_w)
            );
            assert_eq!(
                line_number_col_width_px(1_000, cell_w),
                line_number_col_width_px(9_999, cell_w)
            );
            for lines in [1_u64, 9, 10, 23, 99, 100, 999, 1_000, 20_000, 1_000_000] {
                let col_w = line_number_col_width_px(lines, cell_w);
                let total = gutter_width_px(lines, cell_w);
                // Fixed right padding (4) + git (7) + fold (16) + 3 inter-slot gaps (18) = 45px.
                assert!(
                    total >= col_w + 45.0,
                    "lines={lines} cell_w={cell_w}: total={total} < col_w+45={}",
                    col_w + 45.0
                );
            }
        }
    }
}
