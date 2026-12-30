// @author kongweiguang
#![deny(unsafe_code)]

//! Physical visual-row windowing helpers keeping Side-by-Side and Top-Bottom panes aligned when wrapped.

use kode_git::{DiffRow, DiffViewRow};

use super::super::viewport::wrap_line_segments;

/// Computes the exact emitted visual row count for one aligned Side-by-Side row.
///
/// Both panes emit `max(left_segs, right_segs)` lines so left and right stay lockstep-aligned.
pub(in crate::workbench_app::emit::diff) fn sbs_visual_span(row: &DiffViewRow, word_wrap: bool, wrap_cols: usize) -> usize {
    if !word_wrap {
        return 1;
    }
    match row {
        DiffViewRow::UnchangedFold { .. } => 1,
        DiffViewRow::Content { row: inner, .. } => match inner {
            DiffRow::Modified { old, new, .. } => wrap_line_segments(old.text(), wrap_cols)
                .len()
                .max(wrap_line_segments(new.text(), wrap_cols).len())
                .max(1),
            DiffRow::Equal(line) | DiffRow::Added(line) | DiffRow::Removed(line) => {
                wrap_line_segments(line.text(), wrap_cols).len().max(1)
            }
            DiffRow::Gap => 1,
        },
    }
}

/// Which pane side is being measured for single-pane wrapped height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::workbench_app::emit::diff) enum WrapPaneSide {
    Left,
    Right,
}

/// Computes the exact emitted visual row count for one single-pane (`TopBottom`) row.
pub(in crate::workbench_app::emit::diff) fn single_side_visual_span(
    row: &DiffViewRow,
    word_wrap: bool,
    wrap_cols: usize,
    side: WrapPaneSide,
) -> usize {
    if !word_wrap {
        return 1;
    }
    let is_left = side == WrapPaneSide::Left;
    match row {
        DiffViewRow::UnchangedFold { .. } => 1,
        DiffViewRow::Content { row: inner, .. } => match inner {
            DiffRow::Modified { old, new, .. } => {
                let text = if is_left { old.text() } else { new.text() };
                wrap_line_segments(text, wrap_cols).len().max(1)
            }
            DiffRow::Equal(line) => wrap_line_segments(line.text(), wrap_cols).len().max(1),
            DiffRow::Added(line) if !is_left => {
                wrap_line_segments(line.text(), wrap_cols).len().max(1)
            }
            DiffRow::Removed(line) if is_left => {
                wrap_line_segments(line.text(), wrap_cols).len().max(1)
            }
            DiffRow::Added(_) | DiffRow::Removed(_) | DiffRow::Gap => 1,
        },
    }
}

/// Advances through `rows` to find the first row intersecting physical visual window `[start, start+limit)`.
///
/// Returns `(row_index, first_segment_skip)` for each intersecting row so wrapped rows scrolling
/// off the top edge emit only their remaining visible continuation segments.
pub(super) fn visible_visual_window<F>(
    rows: &[DiffViewRow],
    start: usize,
    limit: usize,
    mut span_of: F,
) -> Vec<(usize, usize)>
where
    F: FnMut(&DiffViewRow) -> usize,
{
    let end = start.saturating_add(limit);
    let mut cursor = 0_usize;
    let mut out = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        let span = span_of(row).max(1);
        let next = cursor.saturating_add(span);
        if next <= start {
            cursor = next;
            continue;
        }
        if cursor >= end {
            break;
        }
        let seg_skip = start.saturating_sub(cursor);
        out.push((idx, seg_skip));
        cursor = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_buffer::DocumentRevision;
    use kode_git::{DiffDocument, DiffSnapshot, RepositoryRevision};

    #[test]
    fn wrapped_sbs_window_skips_offscreen_segments_without_overshooting_logical_rows() {
        let long_a = format!("a = \"{}\";\n", "x".repeat(150));
        let long_b = format!("b = \"{}\";\n", "y".repeat(150));
        let snap = DiffSnapshot::compute(
            &format!("{long_a}tail\n"),
            &format!("{long_b}tail\n"),
            RepositoryRevision::new(1),
            DocumentRevision::new(1),
        )
        .unwrap_or_else(|e| panic!("diff failed: {e}"));
        let doc = DiffDocument::from_snapshot(
            1,
            "wrap.rs".to_owned(),
            kode_git::DiffCompareMode::IndexVsWorktree,
            snap,
            kode_git::DiffWhitespacePolicy::Exact,
        );
        let rows = doc.visible_rows();
        assert_eq!(rows.len(), 2);
        let first_span = sbs_visual_span(&rows[0], true, 54);
        assert!(
            first_span >= 3,
            "expected wrapped line span >= 3, got {first_span}"
        );

        // Scrolling to visual row 2 must land inside row 0 segment 2, NOT overshoot to EOF!
        let win = visible_visual_window(&rows, 2, 2, |r| sbs_visual_span(r, true, 54));
        assert_eq!(win[0], (0, 2));
        assert_eq!(win[1], (1, 0));
    }
}
