// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests covering Domain A pure editing core helpers (`WP-P7-A-EDIT`).

use super::*;
use crate::find::{CompiledMatcher, FindBarState, FindOptions, MatchSpan, plan_replace_all};
use crate::grammars::{Snippet, SnippetEngine, SnippetVariables};

#[test]
fn active_snippet_session_cycles_stops_and_shifts_on_edit() {
    let mut engine = SnippetEngine::new();
    engine.insert(Snippet::new("fn", "fn ${1:name}(${2:arg}) {$0}"));
    let expanded = engine
        .expand("fn", &SnippetVariables::new())
        .unwrap_or_else(|| panic!("snippet missing"));
    let mut sess =
        ActiveSnippetSession::from_expansion(&expanded, 10).unwrap_or_else(|| panic!("no stops"));
    let (i1, r1) = sess.current_stop().unwrap_or_else(|| panic!("stop 1"));
    assert_eq!(i1, 1);
    assert_eq!(r1, 13..17);
    // Replace `name` (4 bytes) with `hello_world` (11 bytes) -> shifts later stops +7.
    sess.apply_edit_delta(13, 4, 11);
    let (i2, r2) = sess.next_stop().unwrap_or_else(|| panic!("stop 2"));
    assert_eq!(i2, 2);
    assert_eq!(r2, 25..28);
    let (i0, _) = sess.next_stop().unwrap_or_else(|| panic!("stop 0"));
    assert_eq!(i0, 0);
    assert!(sess.next_stop().is_none());
    assert_eq!(sess.prev_stop().map(|(i, _)| i), Some(2));
}

#[test]
fn block_comment_round_trips_and_case_transforms_handle_unicode() {
    let src = "let x = 1; let y = 2;";
    let (commented, range) =
        toggle_block_comment(src, 4, 10, Some(Language::Rust)).unwrap_or_else(|| panic!("rs"));
    assert_eq!(commented, "let /* x = 1; */ let y = 2;");
    let (uncommented, back) = toggle_block_comment(&commented, range.0, range.1, Some(Language::Rust))
        .unwrap_or_else(|| panic!("unwrap"));
    assert_eq!(uncommented, src);
    assert_eq!(back, (4, 10));

    let (title, _) = transform_case("hello_world café bar", 0, 21, CaseTransform::Title);
    assert_eq!(title, "Hello_World Café Bar");
    let (upper, _) = transform_case("ab cd", 0, 5, CaseTransform::Upper);
    assert_eq!(upper, "AB CD");
    let (lower, _) = transform_case("AB CD", 0, 5, CaseTransform::Lower);
    assert_eq!(lower, "ab cd");
}

#[test]
fn surround_reindent_and_final_newline_behave_cleanly() {
    let (wrapped, inner) =
        surround_selection_with_delimiter("foo bar", 4, 7, '`').unwrap_or_else(|| panic!("tick"));
    assert_eq!(wrapped, "foo `bar`");
    assert_eq!(inner, (5, 8));

    let pasted = "line1\n    line2\n        line3\n\n    line4";
    assert_eq!(
        reindent_pasted_block(pasted, "  ", 4),
        "line1\n  line2\n      line3\n\n  line4"
    );
    assert_eq!(ensure_final_newline("abc", "\r\n"), "abc\r\n");
    assert_eq!(ensure_final_newline("abc\n", "\n"), "abc\n");
}

#[test]
fn rainbow_brackets_assign_cyclic_depths_and_skip_strings_comments() {
    let code = "fn f() { let s = \"(\"; /* [ */ return (((((({})))))); }";
    let spans = compute_rainbow_brackets(code);
    assert!(!spans.is_empty());
    // Outer `(` and `)` match at depth 0; string `(` and comment `[` are ignored.
    assert_eq!(spans[0].depth, 0);
    assert!(spans[0].matched);
    assert_eq!(spans[1].depth, 0);
    assert!(spans[1].matched);
    assert!(spans.iter().any(|s| s.depth == 5));
    assert!(spans.iter().all(|s| s.depth < RAINBOW_DEPTH_COUNT));
}

#[test]
fn occurrences_find_in_selection_preview_and_large_file_guard() {
    let src = "foo bar foo baz foo";
    assert_eq!(next_occurrence_range(src, "foo", 3), Some((8, 11)));
    assert_eq!(next_occurrence_range(src, "foo", 17), Some((0, 3)));
    assert_eq!(
        all_occurrence_ranges(src, "foo", 2),
        vec![(0, 3), (8, 11)]
    );

    let spans = vec![
        MatchSpan {
            start_byte: 0,
            end_byte: 3,
        },
        MatchSpan {
            start_byte: 8,
            end_byte: 11,
        },
        MatchSpan {
            start_byte: 16,
            end_byte: 19,
        },
    ];
    let scoped = filter_spans_in_selection(&spans, 5, 15);
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].start_byte, 8);

    let matcher =
        CompiledMatcher::compile("foo", FindOptions::default()).unwrap_or_else(|e| panic!("{e:?}"));
    let mut state = FindBarState::default();
    state.replacement = "qux".to_owned();
    state.set_matches(vec![spans[1]], 1);
    let plan = plan_replace_all(src, &matcher, &state).unwrap_or_else(|e| panic!("{e:?}"));
    let preview = preview_replace_plan(src, &plan);
    assert_eq!(preview.len(), 1);
    assert_eq!(preview[0].before, "foo");
    assert_eq!(preview[0].after, "qux");

    let gbk_bytes = [0xC4, 0xE3, 0xBA, 0xC3];
    let g1 = classify_large_file(LARGE_FILE_READ_ONLY_BYTES + 1, &gbk_bytes);
    assert!(g1.read_only_chunked);
    assert_eq!(g1.encoding, DetectedEncoding::GbkOrLegacy);
    let g2 = classify_large_file(128, b"\xEF\xBB\xBFhello");
    assert!(!g2.read_only_chunked);
    assert_eq!(g2.encoding, DetectedEncoding::Utf8Bom);
}
