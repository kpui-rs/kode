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
