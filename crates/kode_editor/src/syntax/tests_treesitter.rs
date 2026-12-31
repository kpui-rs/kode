// @author kongweiguang
#![deny(unsafe_code)]

//! Integration tests for pure-C `tree-sitter 0.26.11` runtime, confined DLL loader,
//! incremental `ts_tree_edit`, `.scm` query bundles, and graceful `FastLexer` fallback.

use std::path::PathBuf;

use super::{
    FIRST_BATCH_LANGUAGES, GrammarLoadError, GrammarRegistry, GrammarStatus, LoadedGrammar,
    PluggableSyntaxEngine, TOKEN_COMMENT, TOKEN_KEYWORD, TOKEN_NUMBER, TOKEN_STRING,
    TreeSitterEngine, TsInputEdit, TsPoint, confine_grammar_dll_path,
};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

#[test]
fn confine_rejects_traversal_and_invalid_language_ids() {
    let tmp = std::env::temp_dir().join("kode_ts_confine_test");
    let _ = std::fs::create_dir_all(&tmp);
    assert!(matches!(
        confine_grammar_dll_path(&tmp, "../evil"),
        Err(GrammarLoadError::InvalidLanguageId(_))
    ));
    assert!(matches!(
        confine_grammar_dll_path(&tmp, "Rust"),
        Err(GrammarLoadError::InvalidLanguageId(_))
    ));
    assert!(matches!(
        confine_grammar_dll_path(&tmp, "a/b"),
        Err(GrammarLoadError::InvalidLanguageId(_))
    ));
    assert!(matches!(
        confine_grammar_dll_path(&tmp, "nonexistent_lang"),
        Err(GrammarLoadError::Missing(_))
    ));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn missing_dll_falls_back_gracefully_to_fast_lexer() {
    let tmp = std::env::temp_dir().join("kode_ts_empty_grammars");
    let _ = std::fs::create_dir_all(&tmp);
    let queries = workspace_root().join("apps").join("kode").join("assets").join("queries");
    let engine = TreeSitterEngine::new(GrammarRegistry::new(&tmp, queries));
    let status = engine.status("rust");
    assert_eq!(status, GrammarStatus::Missing);
    assert_eq!(status.statusbar_key(), "syntax-backend-fallback-missing");
    let spans = engine.highlight_line("rs", "fn main() {}", None);
    assert!(spans.iter().any(|s| s.token_kind == TOKEN_KEYWORD));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn all_ten_first_batch_query_files_exist() {
    let queries = workspace_root().join("apps").join("kode").join("assets").join("queries");
    assert_eq!(FIRST_BATCH_LANGUAGES.len(), 10);
    for lang in FIRST_BATCH_LANGUAGES {
        let scm = queries.join(lang).join("highlights.scm");
        assert!(scm.is_file(), "missing query file: {}", scm.display());
    }
}

#[cfg(windows)]
#[test]
fn real_rust_dll_parses_queries_and_handles_incremental_edit() {
    let grammars_dir = grammars_test_dir();
    let dll = grammars_dir.join("rust.dll");
    if !dll.is_file() {
        return;
    }
    let scm_path = workspace_root()
        .join("apps")
        .join("kode")
        .join("assets")
        .join("queries")
        .join("rust")
        .join("highlights.scm");
    let scm = std::fs::read_to_string(scm_path).unwrap_or_default();
    let grammar = LoadedGrammar::load(&grammars_dir, "rust", Some(&scm))
        .unwrap_or_else(|err| panic!("failed to load rust.dll: {err:?}"));
    assert!((13..=15).contains(&grammar.abi_version()));
    assert!(grammar.has_query(), "rust/highlights.scm failed to compile");

    let mut doc = grammar
        .new_document()
        .unwrap_or_else(|| panic!("expected TsDocument"));
    let src = "// greeting\nfn main() { let s = \"hi\"; let n = 42; }\n";
    assert!(doc.parse(src));
    let spans = grammar.query_spans(&doc, src, 0, src.len());
    assert!(spans.iter().any(|s| s.token_kind == TOKEN_COMMENT));
    assert!(spans.iter().any(|s| s.token_kind == TOKEN_KEYWORD));
    assert!(spans.iter().any(|s| s.token_kind == TOKEN_STRING));
    assert!(spans.iter().any(|s| s.token_kind == TOKEN_NUMBER));

    // Apply incremental edit replacing `42` with `1337` and verify re-parse updates span end.
    let edited = "// greeting\nfn main() { let s = \"hi\"; let n = 1337; }\n";
    let start = src.find("42").unwrap_or(0) as u32;
    doc.edit(TsInputEdit {
        start_byte: start,
        old_end_byte: start + 2,
        new_end_byte: start + 4,
        start_point: TsPoint { row: 1, column: start - 12 },
        old_end_point: TsPoint { row: 1, column: start - 10 },
        new_end_point: TsPoint { row: 1, column: start - 8 },
    });
    assert!(doc.parse(edited));
    let updated = grammar.query_spans(&doc, edited, 0, edited.len());
    assert!(
        updated
            .iter()
            .any(|s| s.token_kind == TOKEN_NUMBER && s.byte_len() == 4)
    );
}

#[test]
fn missing_query_degrades_to_load_failed_instead_of_false_ready() {
    let grammars_dir = grammars_test_dir();
    if !grammars_dir.join("rust.dll").is_file() {
        return;
    }
    let empty_q = std::env::temp_dir().join("kode_ts_empty_queries");
    let _ = std::fs::create_dir_all(&empty_q);
    let mut reg = GrammarRegistry::new(&grammars_dir, &empty_q);
    let status = reg.ensure_loaded("rust");
    assert!(matches!(status, GrammarStatus::LoadFailed(_)), "expected LoadFailed, got {status:?}");
    let _ = std::fs::remove_dir_all(&empty_q);
}

fn grammars_test_dir() -> PathBuf {
    if let Ok(explicit) = std::env::var("KODE_GRAMMARS_DIR") {
        let p = PathBuf::from(explicit);
        if p.is_dir() {
            return p;
        }
    }
    let final_dir = workspace_root().parent().map(|p| p.join(".target-final/release/grammars"));
    if let Some(p) = final_dir && p.is_dir() {
        return p;
    }
    workspace_root().join("target").join("release").join("grammars")
}

#[cfg(windows)]
#[test]
fn all_ten_grammar_dlls_load_and_validate_abi() {
    let grammars_dir = grammars_test_dir();
    let queries_dir = workspace_root().join("apps").join("kode").join("assets").join("queries");
    let mut failures = Vec::new();
    for lang in FIRST_BATCH_LANGUAGES {
        let dll = grammars_dir.join(format!("{lang}.dll"));
        if !dll.is_file() {
            continue;
        }
        let hi = std::fs::read_to_string(queries_dir.join(lang).join("highlights.scm")).ok();
        let inj = std::fs::read_to_string(queries_dir.join(lang).join("injections.scm")).ok();
        let grammar = LoadedGrammar::load_bundle(&grammars_dir, lang, hi.as_deref(), inj.as_deref())
            .unwrap_or_else(|err| panic!("failed to load {lang}.dll: {err:?}"));
        assert!(
            (13..=15).contains(&grammar.abi_version()),
            "{lang}.dll ABI out of range: {}",
            grammar.abi_version()
        );
        if let Some((offset, code)) = grammar.query_error() {
            let src = hi.as_deref().unwrap_or("");
            let start = floor_char_boundary(src, offset as usize);
            let end = floor_char_boundary(src, src.len().min(start.saturating_add(40)));
            failures.push(format!("{lang}/highlights.scm: err={code} @{offset} near {:?}", &src[start..end]));
        }
        if let Some((offset, code)) = grammar.injection_error() {
            let src = inj.as_deref().unwrap_or("");
            let start = floor_char_boundary(src, offset as usize);
            let end = floor_char_boundary(src, src.len().min(start.saturating_add(40)));
            failures.push(format!("{lang}/injections.scm: err={code} @{offset} near {:?}", &src[start..end]));
        }
    }
    assert!(failures.is_empty(), "query errors:\n{}", failures.join("\n"));
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

#[cfg(windows)]
#[test]
fn markdown_dll_overlays_inline_styles_and_prefixes_without_breaking_fences() {
    let grammars_dir = grammars_test_dir();
    if !grammars_dir.join("markdown.dll").is_file() {
        return;
    }
    let queries_dir = workspace_root().join("apps").join("kode").join("assets").join("queries");
    let mut registry = GrammarRegistry::new(&grammars_dir, &queries_dir);
    let status = registry.ensure_loaded("markdown").clone();
    assert!(matches!(status, GrammarStatus::Ready { .. }), "markdown status: {status:?}");
    let mut doc = registry
        .grammar("markdown")
        .and_then(LoadedGrammar::new_document)
        .unwrap_or_else(|| panic!("expected markdown TsDocument"));
    let src = concat!(
        "# Title\n\n",
        "Mix **bold** *italic* ***both*** ~~strike~~ `code` [Go Section 2](#section-2)\n\n",
        "> Quoted `note` here\n\n",
        "- List item with **strong**\n\n",
        "```rust\n",
        "fn main() { let x = 1; }\n",
        "```\n",
    );
    assert!(doc.parse(src));
    let spans = registry.query_spans_with_injections("markdown", &doc, src, 0, src.len());
    let span_covering = |needle: &str| {
        let start = src.find(needle).unwrap_or_else(|| panic!("missing {needle}")) as u32;
        let end = start + needle.len() as u32;
        spans
            .iter()
            .find(|s| s.start_byte <= start && s.end_byte >= end)
            .map(|s| s.token_kind)
    };
    assert_eq!(span_covering("Title"), Some(crate::TOKEN_MARKDOWN_CODE));
    assert_eq!(span_covering("**bold**"), Some(TOKEN_KEYWORD));
    assert_eq!(span_covering("*italic*"), Some(TOKEN_COMMENT));
    assert_eq!(span_covering("***both***"), Some(TOKEN_KEYWORD));
    assert_eq!(span_covering("~~strike~~"), Some(TOKEN_COMMENT));
    assert_eq!(span_covering("`code`"), Some(TOKEN_STRING));
    assert_eq!(span_covering("[Go Section 2](#section-2)"), Some(crate::TOKEN_ATTRIBUTE));
    assert_eq!(span_covering(">"), Some(crate::TOKEN_TYPE));
    let list_dash = src.find("- List item").unwrap_or(0) as u32;
    assert_eq!(
        spans
            .iter()
            .find(|s| s.start_byte <= list_dash && s.end_byte > list_dash)
            .map(|s| s.token_kind),
        Some(TOKEN_NUMBER)
    );
    // Fenced code must still be present and never polluted by markdown_inline.
    let fn_start = src.find("fn main").unwrap_or(0) as u32;
    assert!(
        spans.iter().any(|s| s.start_byte <= fn_start && s.end_byte > fn_start),
        "fenced rust code lost syntax spans: {spans:?}"
    );
}
