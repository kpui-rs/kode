// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for pure three-text `(head, index, work)` line-level staging synthesis.

use std::collections::BTreeSet;

use super::{StageLine, drop_selected_lines, synthesize_stage_lines, synthesize_unstage_lines, take_selected_lines};

#[test]
fn four_line_hunk_stages_only_lines_two_and_three() {
    let head = "header\n";
    let work = "header\nline1\nline2\nline3\nline4\n";
    let selected = BTreeSet::from([StageLine::New(2), StageLine::New(3)]);
    let staged = synthesize_stage_lines(head, head, work, &selected);
    assert_eq!(staged, "header\nline2\nline3\n");
}

#[test]
fn unrelated_staged_content_survives_three_text_toggle() {
    let head = "a\nb\nc\nd\ne\n";
    let index = "a\nX\nc\nd\ne\n";
    let work = "a\nB\nc\nd\nE\nf\n";
    let selected = BTreeSet::from([StageLine::New(5)]);
    assert_eq!(
        synthesize_stage_lines(head, index, work, &selected),
        "a\nX\nc\nd\ne\nf\n"
    );
    let del_and_add = BTreeSet::from([StageLine::Old(4), StageLine::New(4)]);
    assert_eq!(
        synthesize_stage_lines(head, index, work, &del_and_add),
        "a\nX\nc\nd\nE\n"
    );
}

#[test]
fn single_line_unstage_and_worktree_revert_leave_siblings_intact() {
    let head = "a\nb\nc\nd\ne\n";
    let work = "a\nB\nc\nd\nE\nf\n";
    let step1 = synthesize_stage_lines(
        head,
        head,
        work,
        &BTreeSet::from([StageLine::Old(4), StageLine::New(4), StageLine::New(5)]),
    );
    assert_eq!(step1, "a\nb\nc\nd\nE\nf\n");
    let step2 = synthesize_unstage_lines(head, &step1, work, &BTreeSet::from([StageLine::New(5)]));
    assert_eq!(step2, "a\nb\nc\nd\nE\n");
    let reverted = drop_selected_lines(
        head,
        work,
        &BTreeSet::from([StageLine::Old(1), StageLine::New(1)]),
    );
    assert_eq!(reverted, "a\nb\nc\nd\nE\nf\n");
}

#[test]
fn crlf_and_missing_eof_newline_are_preserved_exactly() {
    let head = "a\r\nb\r\nc";
    let work = "a\r\nB\r\nC\r\nc";
    let out = take_selected_lines(head, work, &BTreeSet::from([StageLine::New(2)]));
    assert_eq!(out, "a\r\nb\r\nC\r\nc");
}
