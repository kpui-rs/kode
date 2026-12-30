// @author kongweiguang

//! Folding regression tests for token-aware structural scanning.

use std::thread;

use crate::grammars::{GrammarError, GrammarRegistry, LanguageDefinition, SemanticToken};
use crate::{FoldKind, FoldingMap, Language, SemanticRole};

/// Waits for one of the two bounded compile permits during parallel test execution.
fn install_rust_provider(registry: &GrammarRegistry) {
    for _ in 0..10_000 {
        match registry.hot_reload(LanguageDefinition::builtin(Language::Rust)) {
            Err(GrammarError::CompilationConcurrencyLimit { .. }) => thread::yield_now(),
            result => {
                assert!(result.is_ok());
                return;
            }
        }
    }
    panic!("grammar compile permit did not become available");
}

/// Proves brace folding ignores braces in strings, line comments, and block comments.
#[test]
fn token_aware_folding_ignores_string_and_comment_braces() {
    let registry = GrammarRegistry::new();
    install_rust_provider(&registry);
    let provider = registry.get("rust").unwrap();
    let source = concat!(
        "fn outer() {\n",
        "    let close = \"}\";\n",
        "    // }\n",
        "    /* } */\n",
        "    if ready {\n",
        "        run();\n",
        "    }\n",
        "}\n",
        "tail();\n",
    );
    let map = FoldingMap::from_provider(provider.as_ref(), source).unwrap();
    let braces = map
        .regions()
        .iter()
        .filter(|region| region.kind() == FoldKind::Brace)
        .collect::<Vec<_>>();
    assert_eq!(braces.len(), 2);
    assert!(braces.iter().any(|region| region.start_line() == 0));
    assert!(braces.iter().any(|region| region.start_line() == 4));
}

/// Ensures the language-free fallback never treats raw punctuation as structural syntax.
#[test]
fn language_free_folding_uses_indentation_only() {
    let map = FoldingMap::from_lines(["fn item() {", "    let text = \"}\";", "}"]);
    assert!(
        map.regions()
            .iter()
            .all(|region| region.kind() == FoldKind::Indentation)
    );
}

/// Checks pre-tokenized braces are ignored when their semantic role hides structure.
#[test]
fn tokenized_source_accepts_role_ranges_directly() {
    let source = "{\n  \"}\"\n}\n";
    let start = source.find('"').unwrap() as u64;
    let quote_end = source[start as usize + 1..].find('"').unwrap() as u64 + start + 2;
    let token = SemanticToken::new(start..quote_end, SemanticRole::String).unwrap();
    let map = FoldingMap::from_tokenized_source(source, &[token]).unwrap();
    assert_eq!(
        map.regions()
            .iter()
            .filter(|region| region.kind() == FoldKind::Brace)
            .count(),
        1
    );
}

/// Ensures zero-delta same-line edits skip full rebuilds and preserve sticky cache revision,
/// while edits affecting a collapsed header still expand and bump revision.
#[test]
fn same_line_edit_preserves_revision_and_collapsed_header_expands() {
    let mut src = String::new();
    for i in 0..200 {
        src.push_str(&format!("fn item_{i}() {{\n    let x = {i};\n    x\n}}\n"));
    }
    let mut map = FoldingMap::from_source_with_language(&src, Some(Language::Rust));
    let _ = map.sticky_index();
    let rev_before = map.revision();
    let lines = map.physical_line_count();
    map.apply_edit(0..1, 1, lines);
    assert_eq!(map.revision(), rev_before);

    assert!(map.fold(0));
    let rev_folded = map.revision();
    map.apply_edit(0..1, 1, lines);
    assert!(map.revision() > rev_folded);
    assert!(map.collapsed_hidden_count(0).is_none());
}

/// Verifies `from_tokenized_source` rebuilds projection once and prefers brace regions on ties.
#[test]
fn tokenized_source_builds_in_single_pass_and_prefers_brace_kind() {
    let source = "fn alpha() {\n    let value = 1;\n}\n";
    let map = FoldingMap::from_tokenized_source(source, &[]).unwrap();
    assert_eq!(map.revision(), 1);
    assert_eq!(map.regions().len(), 1);
    assert_eq!(map.regions()[0].start_line(), 0);
    assert_eq!(map.regions()[0].end_line(), 2);
    assert_eq!(map.regions()[0].kind(), FoldKind::Brace);
}
