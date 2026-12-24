// @author kongweiguang

use super::*;
use crate::{DiffError, DiffHunkHeader, HunkId, RepositoryRevision};
use kode_buffer::DocumentRevision;
use kpui::layout::RowSource;
use kpui::types::DocPx;

fn snapshot(old: &str, new: &str) -> DiffSnapshot {
    match DiffSnapshot::compute(
        old,
        new,
        RepositoryRevision::new(4),
        DocumentRevision::new(9),
    ) {
        Ok(value) => value,
        Err(error) => panic!("snapshot failed: {error}"),
    }
}

#[test]
fn ten_thousand_line_diff_uses_one_synchronized_index_and_intraline_slices() {
    let old = (0..10_000)
        .map(|line| format!("row {line} old"))
        .collect::<Vec<_>>()
        .join("\n");
    let new = (0..10_000)
        .map(|line| {
            if line == 5_000 {
                format!("row {line} new")
            } else {
                format!("row {line} old")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let diff = snapshot(&old, &new);
    let mut view = match SideBySideView::new(&diff, DocPx(20.0)) {
        Ok(value) => value,
        Err(error) => panic!("virtual index failed: {error:?}"),
    };
    assert_eq!(view.virtual_index().row_count(), 10_000);
    assert_eq!(view.row_source().row_count(), 10_000);
    assert!(view.set_scroll_anchor(DocPx(87_654.25)));
    assert_eq!(view.scroll_anchor(), DocPx(87_654.25));
    let changed = view
        .row_source()
        .row_at(5_000)
        .unwrap_or_else(|| panic!("changed row missing"));
    match changed.row {
        DiffRow::Modified { changes, .. } => {
            assert_eq!(changes.len(), 1);
            assert!(changes[0].old.end > changes[0].old.start);
            assert!(changes[0].new.end > changes[0].new.start);
        }
        _ => panic!("expected modified row"),
    }
    assert_eq!(
        view.row_source().key_at(5_000).map(|key| key.value()),
        Some(5_001)
    );
}

#[test]
fn hunk_transactions_guard_both_revisions_context_binary_and_empty_hunks() {
    let old = "head\nold value\nend\n";
    let new = "head\nnew value\nend\n";
    let diff = snapshot(old, new);
    let hunk = diff
        .hunks()
        .first()
        .unwrap_or_else(|| panic!("hunk missing"));
    let repo = RepositoryRevision::new(4);
    let doc = DocumentRevision::new(9);
    let next_repo = RepositoryRevision::new(5);
    let next_doc = DocumentRevision::new(10);

    assert_eq!(
        stage_hunk(hunk, old, repo, next_repo, doc, doc, false),
        Err(DiffError::StaleRevision {
            expected: repo,
            actual: next_repo
        })
    );
    assert_eq!(
        stage_hunk(hunk, old, repo, repo, doc, next_doc, false),
        Err(DiffError::StaleDocumentRevision {
            expected: doc,
            actual: next_doc
        })
    );
    assert!(
        stage_hunk(hunk, "head\nother\nend\n", repo, repo, doc, doc, false).is_err_and(
            |error| matches!(error, DiffError::Conflict { .. }) && error.has_refresh_action()
        )
    );
    assert_eq!(
        stage_hunk(hunk, old, repo, repo, doc, doc, true),
        Err(DiffError::BinaryFile)
    );
    assert_eq!(
        stage_hunk(hunk, old, repo, repo, doc, doc, false),
        Ok(new.to_owned())
    );
    assert_eq!(
        revert_hunk(hunk, new, repo, repo, doc, doc, false),
        Ok(old.to_owned())
    );

    let empty = DiffHunk {
        header: DiffHunkHeader::new(1, 0, 1, 0).with_id(HunkId::new(99)),
        rows: Vec::new(),
    };
    assert!(matches!(
        stage_hunk(&empty, "", repo, repo, doc, doc, false),
        Err(DiffError::Conflict { hunk: HunkId(99) })
    ));
}

#[test]
fn binary_and_huge_single_line_inputs_return_summary_cards() {
    let binary = snapshot("plain\0bytes", "other\0bytes");
    assert_eq!(
        binary.summary().map(|summary| summary.reason),
        Some(DiffSummaryReason::BinaryContent)
    );
    let huge_line = "x".repeat(1024 * 1024 + 1);
    let huge = snapshot(&huge_line, "small");
    assert_eq!(
        huge.summary().map(|summary| summary.reason),
        Some(DiffSummaryReason::HugeSingleLine)
    );
    assert!(huge.hunks().is_empty());
}

#[test]
fn equal_rows_preserve_independent_old_and_new_line_numbers_after_insert_and_delete() {
    let old = "a\nb\nc\nd\ne\nf\n";
    let new = "ins1\nins2\na\nb\nd\ne\nf\n";
    let diff = snapshot(old, new);

    let equal_a = diff
        .aligned_rows()
        .iter()
        .find_map(|row| match row {
            DiffRow::Equal(line) if line.text() == "a" => Some(line),
            _ => None,
        })
        .unwrap_or_else(|| panic!("equal row 'a' missing"));
    assert_eq!(equal_a.line_number(), 1);
    assert_eq!(equal_a.new_line_number(), 3);

    let equal_d = diff
        .aligned_rows()
        .iter()
        .find_map(|row| match row {
            DiffRow::Equal(line) if line.text() == "d" => Some(line),
            _ => None,
        })
        .unwrap_or_else(|| panic!("equal row 'd' missing"));
    assert_eq!(equal_d.line_number(), 4);
    assert_eq!(equal_d.new_line_number(), 5);

    let hunk_equal_a = diff
        .hunks()
        .iter()
        .flat_map(|h| h.rows())
        .find_map(|row| match row {
            DiffRow::Equal(line) if line.text() == "a" => Some(line),
            _ => None,
        })
        .unwrap_or_else(|| panic!("hunk equal row 'a' missing"));
    assert_eq!(hunk_equal_a.line_number(), 1);
    assert_eq!(hunk_equal_a.new_line_number(), 3);
}
