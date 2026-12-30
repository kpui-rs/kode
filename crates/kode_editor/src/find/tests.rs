// @author kongweiguang
#![deny(unsafe_code)]

//! Comprehensive section 7.1 unit and stress tests for `kode_editor::find`.

use std::sync::Arc;
use std::time::Instant;

use kode_buffer::ByteOffset;

use super::{
    BACKTRACK_TIMEOUT_MS, CompiledMatcher, FilterLinesProjection, FindBarState, FindError,
    FindOptions, FindStatus, FindStreamScanner, MAX_HISTORY_ENTRIES, MAX_OVERVIEW_RULER_MARKS,
    MatchSpan, apply_replace_plan, build_highlight_snapshot, plan_replace_all, plan_replace_one,
    preserve_case,
};

#[test]
fn lookaround_and_backreferences_match_accurately() {
    let opts = FindOptions {
        use_regex: true,
        case_sensitive: true,
        ..FindOptions::default()
    };

    let src = "fn alpha() {}\nlet beta = 1;\nfn gamma() {}\n";
    let lookbehind = CompiledMatcher::compile(r"(?<=fn )\w+", opts)
        .unwrap_or_else(|e| panic!("lookbehind compile: {e}"));
    let (hits, total) = lookbehind
        .find_all_in_scope(src, None, 0, 100)
        .unwrap_or_else(|e| panic!("lookbehind exec: {e}"));
    assert_eq!(total, 2);
    let matched: Vec<&str> = hits
        .iter()
        .map(|m| &src[m.start_byte as usize..m.end_byte as usize])
        .collect();
    assert_eq!(matched, vec!["alpha", "gamma"]);

    let dup_src = "hello hello world foo foo bar";
    let backref = CompiledMatcher::compile(r"(\w+)\s+\1", opts)
        .unwrap_or_else(|e| panic!("backref compile: {e}"));
    let (dups, dup_total) = backref
        .find_all_in_scope(dup_src, None, 0, 100)
        .unwrap_or_else(|e| panic!("backref exec: {e}"));
    assert_eq!(dup_total, 2);
    let dup_text: Vec<&str> = dups
        .iter()
        .map(|m| &dup_src[m.start_byte as usize..m.end_byte as usize])
        .collect();
    assert_eq!(dup_text, vec!["hello hello", "foo foo"]);

    let named = CompiledMatcher::compile(r"(?<w>\w+)=\k<w>", opts)
        .unwrap_or_else(|e| panic!("named backref compile: {e}"));
    let named_src = "x=x y=z key=key";
    let (named_hits, _) = named
        .find_all_in_scope(named_src, None, 0, 100)
        .unwrap_or_else(|e| panic!("named backref exec: {e}"));
    assert_eq!(named_hits.len(), 2);
}

#[test]
fn redos_pattern_aborts_within_300ms_under_backtrack_guard() {
    let opts = FindOptions {
        use_regex: true,
        case_sensitive: true,
        ..FindOptions::default()
    };
    // Force bounded backtracking via a positive lookahead wrapping the classic ReDoS shape.
    let pattern = r"(?=(a+)+b)";
    let evil = format!("{}c", "a".repeat(40));
    let matcher = CompiledMatcher::compile(pattern, opts)
        .unwrap_or_else(|e| panic!("redos compile: {e}"));
    let started = Instant::now();
    let result = matcher.find_all_in_scope(&evil, None, 0, 10);
    let elapsed_ms = started.elapsed().as_millis();
    assert!(
        matches!(
            result,
            Err(FindError::BacktrackLimitExceeded | FindError::RegexTimeout)
        ),
        "expected bounded abort, got {result:?}"
    );
    assert!(
        elapsed_ms <= u128::from(BACKTRACK_TIMEOUT_MS + 50),
        "ReDoS guard took {elapsed_ms}ms (limit 300ms)"
    );
}

#[test]
fn zero_width_regex_patterns_advance_without_looping() {
    let opts = FindOptions {
        use_regex: true,
        ..FindOptions::default()
    };
    for pattern in ["^", ".*", "$"] {
        let matcher = CompiledMatcher::compile(pattern, opts)
            .unwrap_or_else(|e| panic!("compile {pattern}: {e}"));
        let (hits, total) = matcher
            .find_all_in_scope("ab\ncd", None, 0, 100)
            .unwrap_or_else(|e| panic!("exec {pattern}: {e}"));
        assert!(total > 0 && hits.len() <= 100, "pattern={pattern} total={total}");
    }
}

#[test]
fn multiline_regex_replace_all_expands_captures_and_blocks_during_scan() {
    let opts = FindOptions {
        use_regex: true,
        case_sensitive: true,
        preserve_case: false,
        ..FindOptions::default()
    };
    let src = "let a = 1;\nreturn a;\nlet b = 2;\nreturn b;\n";
    let query = r"let (\w+) = (\d+);\nreturn \1;";
    let matcher =
        CompiledMatcher::compile(query, opts).unwrap_or_else(|e| panic!("compile: {e}"));
    let (hits, total) = matcher
        .find_all_in_scope(src, None, 0, 100)
        .unwrap_or_else(|e| panic!("exec: {e}"));
    assert_eq!(total, 2);

    let mut state = FindBarState::new();
    state.query = query.to_string();
    state.replacement = "const $1 = $2;".to_string();
    state.options = opts;
    state.begin_generation(1);
    // Replace All MUST refuse while scanning.
    assert_eq!(
        plan_replace_all(src, &matcher, &state),
        Err(FindError::ScanInProgress)
    );

    state.set_matches(hits, total);
    let plan = plan_replace_all(src, &matcher, &state)
        .unwrap_or_else(|e| panic!("replace all plan: {e}"));
    assert_eq!(plan.replaced_count, 2);
    // Edits MUST be strictly descending for single-Undo application.
    assert!(plan.edits[0].start_byte > plan.edits[1].start_byte);
    let out = apply_replace_plan(src, &plan);
    assert_eq!(out, "const a = 1;\nconst b = 2;\n");

    // Preserve case helper.
    assert_eq!(preserve_case("baz", "FOO"), "BAZ");
    assert_eq!(preserve_case("baz", "Foo"), "Baz");
    assert_eq!(preserve_case("BAZ", "foo"), "baz");

    // Multi-cursor Ctrl+Alt+Shift+J spans.
    let ranges = state.all_selection_ranges();
    assert_eq!(ranges.len(), 2);

    // Replace one.
    let one = plan_replace_one(src, &matcher, &state)
        .unwrap_or_else(|e| panic!("replace one: {e}"))
        .unwrap_or_else(|| panic!("expected edit"));
    assert_eq!(one.replaced_count, 1);
}

#[test]
fn regex_capture_expansion_preserves_anchor_context_and_handles_edge_tokens() {
    let opts = FindOptions {
        use_regex: true,
        case_sensitive: true,
        ..FindOptions::default()
    };
    let src = "xfn skip()\nfn billing_run() {}\n";
    let matcher = CompiledMatcher::compile(r"\bfn (\w+)", opts)
        .unwrap_or_else(|e| panic!("compile: {e}"));
    let (hits, total) = matcher
        .find_all_in_scope(src, None, 0, 10)
        .unwrap_or_else(|e| panic!("exec: {e}"));
    assert_eq!(total, 1);
    let expanded = matcher
        .expand_for_match(src, hits[0], 0, "pub fn $1 /* $$9=$9 $ */", false)
        .unwrap_or_else(|e| panic!("expand: {e}"));
    assert_eq!(expanded, "pub fn billing_run /* $9= $ */");
}

#[test]
fn filter_lines_pins_active_edit_line_until_cursor_leaves() {
    let mut filter = FilterLinesProjection::new();
    filter.active = true;
    filter.rebuild(10, &[2, 7]);
    assert_eq!(filter.visible_lines, vec![2, 7]);
    assert_eq!(filter.hidden_gaps.len(), 3);
    assert!(filter.is_line_visible(2));
    assert!(!filter.is_line_visible(3));

    // User edits line 2 so it no longer matches the query; it stays pinned while cursor is on 2.
    filter.pin_active_edit_line(2);
    filter.rebuild(10, &[7]);
    assert!(filter.is_line_visible(2));
    assert!(filter.is_line_visible(7));

    // Moving cursor to line 7 releases line 2 and hides it safely.
    assert!(filter.on_cursor_moved(7, 10, &[7]));
    assert!(!filter.is_line_visible(2));
    assert!(filter.is_line_visible(7));
}

#[test]
fn selection_scope_translates_safely_and_history_caps_at_32() {
    let mut state = FindBarState::new();
    state.selection_scope = Some(ByteOffset(10)..ByteOffset(30));
    state.translate_selection_scope(0, 0, 5, 100);
    assert_eq!(state.selection_scope, Some(ByteOffset(15)..ByteOffset(35)));
    state.translate_selection_scope(15, 25, 0, 90);
    assert_eq!(state.selection_scope, Some(ByteOffset(15)..ByteOffset(25)));

    for i in 0..45 {
        state.record_query_history(&format!("q{i}"));
        state.record_replace_history(&format!("r{i}"));
    }
    assert_eq!(state.query_history.len(), MAX_HISTORY_ENTRIES);
    assert_eq!(state.replace_history.len(), MAX_HISTORY_ENTRIES);
    assert_eq!(state.query_history.front().map(String::as_str), Some("q44"));
}

#[test]
fn async_32mb_five_generation_cancellation_delivers_only_latest_generation() {
    let line = "alpha beta gamma NEEDLE delta epsilon\n";
    let repeats = (32 * 1024 * 1024) / line.len();
    let mut buf = Vec::with_capacity(repeats * line.len());
    for _ in 0..repeats {
        buf.extend_from_slice(line.as_bytes());
    }
    let bytes: Arc<[u8]> = Arc::from(buf);
    let opts = FindOptions {
        case_sensitive: true,
        ..FindOptions::default()
    };
    let mut state = FindBarState::new();
    let mut active_scanner: Option<FindStreamScanner> = None;

    // Rapidly launch 5 generations; cancel the previous 4 immediately.
    for gen_idx in 1..=5_u64 {
        if let Some(prev) = active_scanner.take() {
            prev.cancel();
        }
        let query = if gen_idx == 5 { "NEEDLE" } else { "alpha" };
        let generation = state.begin_generation(1);
        let matcher =
            CompiledMatcher::compile(query, opts).unwrap_or_else(|e| panic!("compile: {e}"));
        active_scanner = Some(FindStreamScanner::spawn(
            Arc::clone(&bytes),
            matcher,
            generation,
            1,
        ));
    }

    let final_scanner = active_scanner.unwrap_or_else(|| panic!("missing final scanner"));
    let batches = final_scanner.drain_until_done();
    for batch in batches {
        let _ = state.apply_progress_batch(batch);
    }
    assert_eq!(state.generation, 5);
    assert_eq!(state.status, FindStatus::Ready);
    assert_eq!(state.total_count, repeats);
    assert!(
        state.truncated && state.counter_label().ends_with('+'),
        "expected truncated '+' badge for {repeats} matches (> 100k exact cap), got {}",
        state.counter_label()
    );
}

#[test]
fn highlight_snapshot_separates_active_and_caps_overview_ruler_at_512() {
    let mut state = FindBarState::new();
    let matches: Vec<MatchSpan> = (0..5_000_u64)
        .map(|i| MatchSpan::new(i * 10, i * 10 + 4))
        .collect();
    state.set_matches(matches, 5_000);
    let snap = build_highlight_snapshot(&state, 0, 200, 50_000);
    assert_eq!(snap.active_match, Some(MatchSpan::new(0, 4)));
    assert!(snap.visible_matches.len() >= 19);
    assert!(!snap.visible_matches.contains(&MatchSpan::new(0, 4)));
    assert!(snap.ruler_marks.len() <= MAX_OVERVIEW_RULER_MARKS);
    assert!(snap.ruler_marks.iter().any(|m| m.is_active));
    assert_eq!(state.counter_label(), "1 / 5000");

    state.card_overlaps_active_match = true;
    assert!((state.card_opacity() - 0.35).abs() < 1e-4);
}
