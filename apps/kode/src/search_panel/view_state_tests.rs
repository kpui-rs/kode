// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for search panel presentation state, glob filters, and visible-hit projection.

use super::*;

#[test]
fn regex_pattern_error_flags_invalid_patterns_only() {
    let err = regex_pattern_error("[unclosed").unwrap_or_default();
    assert!(err.contains("unclosed character class"), "{err}");
    assert_eq!(regex_pattern_error("foo(bar)"), None);
    assert_eq!(regex_pattern_error(""), None);
}

#[test]
fn preview_debounce_fires_only_after_the_short_delay() {
    let mut view = SearchPanelViewState::default();
    view.schedule_preview(100, 75);
    assert!(!view.take_due_preview(174));
    assert!(view.take_due_preview(175));
    assert!(!view.take_due_preview(200));
}

#[test]
fn tree_state_tracks_collapse_expand_and_prunes_stale_paths() {
    let mut tree = SearchTreeState::new();
    assert!(!tree.is_collapsed("src\\main.rs"));
    assert!(tree.toggle_file("src\\main.rs"));
    assert!(tree.is_collapsed("./src/main.rs"));
    assert!(!tree.toggle_file("src/main.rs"));
    assert!(!tree.is_collapsed("src/main.rs"));

    tree.collapse_all(["src/a.rs", "src/b.rs"]);
    assert_eq!(tree.collapsed_count(), 2);
    let active: BTreeSet<String> = ["src/a.rs".to_owned()].into_iter().collect();
    tree.prune_missing(&active);
    assert_eq!(tree.collapsed_count(), 1);
    assert!(tree.is_collapsed("src/a.rs"));
    assert!(!tree.is_collapsed("src/b.rs"));

    tree.expand_all();
    assert_eq!(tree.collapsed_count(), 0);
}

#[test]
fn filter_state_compiles_includes_and_auto_negated_excludes() {
    let mut filters = SearchFilterState::new();
    assert!(!filters.has_active_filter());

    filters.include_spec = "*.rs, src/**".to_owned();
    filters.exclude_spec = "target/, !*.gen.rs, ".to_owned();
    let compiled = filters.compile();
    assert!(compiled.matches("src/lib.rs"));
    assert!(!compiled.matches("target/debug.rs"));
    assert!(!compiled.matches("src/schema.gen.rs"));
    assert!(!compiled.matches("README.md"));

    filters.clear();
    assert!(!filters.has_active_filter());
}

#[test]
fn replace_ui_requires_confirmation_only_for_multiple_files() {
    let mut ui = SearchReplaceUiState::default();
    assert!(!ui.request_replace_all(0, 0));
    assert!(ui.request_replace_all(1, 3));
    assert!(ui.confirm_pending.is_none());

    assert!(!ui.request_replace_all(4, 12));
    assert_eq!(ui.confirm_pending, Some((4, 12)));
    assert!(ui.confirm_replace_all());
    assert!(ui.confirm_pending.is_none());
}
