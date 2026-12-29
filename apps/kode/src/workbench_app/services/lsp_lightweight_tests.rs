// @author kongweiguang
#![deny(unsafe_code)]

//! Lightweight no-LSP viewing verification across all 11 core languages.
//!
//! Confirms that with `lsp.enabled = false` (the default), Kode spawns ZERO background language
//! servers while still delivering syntax highlighting, folding, outline/symbols, bracket matching,
//! and search across Rust, Java, `TypeScript`, JS, Python, Go, C++, JSON, YAML, TOML, and Markdown.

use kode_editor::{
    CompiledMatcher, FastLexer, FindOptions, FoldingMap, Language, LocalSymbolIndex,
    find_matching_bracket,
};

use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::shell_state::SettingsState;

struct Sample {
    filename: &'static str,
    expected_lang: Language,
    source: &'static str,
    needle: &'static str,
    expect_fold: bool,
    expect_symbol: bool,
    bracket_needle: Option<&'static str>,
}

const SAMPLES: &[Sample] = &[
    Sample {
        filename: "main.rs",
        expected_lang: Language::Rust,
        source: "fn greet() {\n    let x = 1;\n    println!(\"{x}\");\n}\n",
        needle: "greet",
        expect_fold: true,
        expect_symbol: true,
        bracket_needle: Some("{"),
    },
    Sample {
        filename: "Main.java",
        expected_lang: Language::Java,
        source: "class Main {\n    void run() {\n        int x = 1;\n    }\n}\n",
        needle: "run",
        expect_fold: true,
        expect_symbol: true,
        bracket_needle: Some("{"),
    },
    Sample {
        filename: "app.ts",
        expected_lang: Language::TypeScript,
        source: "function hello(name: string) {\n  return name;\n}\n",
        needle: "hello",
        expect_fold: true,
        expect_symbol: true,
        bracket_needle: Some("("),
    },
    Sample {
        filename: "app.js",
        expected_lang: Language::JavaScript,
        source: "function add(a, b) {\n  return a + b;\n}\n",
        needle: "add",
        expect_fold: true,
        expect_symbol: true,
        bracket_needle: Some("{"),
    },
    Sample {
        filename: "app.py",
        expected_lang: Language::Python,
        source: "def compute(x):\n    y = x + 1\n    return y\n",
        needle: "compute",
        expect_fold: true,
        expect_symbol: true,
        bracket_needle: Some("("),
    },
    Sample {
        filename: "main.go",
        expected_lang: Language::Go,
        source: "package main\nfunc main() {\n\tprintln(1)\n}\n",
        needle: "main",
        expect_fold: true,
        expect_symbol: true,
        bracket_needle: Some("{"),
    },
    Sample {
        filename: "main.cpp",
        expected_lang: Language::Cpp,
        source: "struct Node {\n    int value;\n};\n",
        needle: "Node",
        expect_fold: true,
        expect_symbol: true,
        bracket_needle: Some("{"),
    },
    Sample {
        filename: "config.json",
        expected_lang: Language::Json,
        source: "{\n  \"name\": \"kode\",\n  \"fast\": true\n}\n",
        needle: "kode",
        expect_fold: true,
        expect_symbol: false,
        bracket_needle: Some("{"),
    },
    Sample {
        filename: "workflow.yaml",
        expected_lang: Language::Yaml,
        source: "jobs:\n  build:\n    runs-on: windows-latest\n",
        needle: "windows-latest",
        expect_fold: true,
        expect_symbol: false,
        bracket_needle: None,
    },
    Sample {
        filename: "Cargo.toml",
        expected_lang: Language::Toml,
        source: "[package]\nname = \"kode\"\nversion = \"0.1.0\"\n",
        needle: "version",
        expect_fold: false,
        expect_symbol: false,
        bracket_needle: Some("["),
    },
    Sample {
        filename: "README.md",
        expected_lang: Language::Markdown,
        source: "# Kode\n\nFast viewer with [link](https://example.com).\n",
        needle: "viewer",
        expect_fold: false,
        expect_symbol: false,
        bracket_needle: Some("["),
    },
];

#[test]
fn default_settings_disable_lsp_and_spawn_zero_servers() {
    let settings = SettingsState::default();
    assert!(!settings.lsp_enabled);
    assert!(settings.jsonc_source.contains("\"lsp.enabled\": false"));
    assert!(!kode_core::workbench::ModuleFlags::default().lsp);

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-nolsp-default-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for sample in SAMPLES {
        std::fs::write(dir.join(sample.filename), sample.source).unwrap();
    }
    let mut wb = KodeWorkbench::new(&dir).unwrap();
    wb.set_startup_settings(settings);
    wb.set_wake_handle(crate::fixture::host::AsyncWakeHandle::default());
    assert!(!wb.is_lsp_auto_enabled());
    for sample in SAMPLES {
        let _ = wb.open_file(sample.filename);
        let _ = wb.poll_async_services();
        assert!(!wb.lsp_is_running(), "no LSP server may start for {}", sample.filename);
        assert!(wb.running_lsp_server_names().is_empty());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lightweight_viewing_provides_highlighting_folding_outline_brackets_and_search() {
    for sample in SAMPLES {
        let lang = Language::from_path(sample.filename)
            .unwrap_or_else(|| panic!("missing language detection for {}", sample.filename));
        assert_eq!(lang, sample.expected_lang, "wrong lang for {}", sample.filename);

        // Syntax highlighting via FastLexer produces non-empty spans without LSP.
        let lexer = FastLexer::new(lang);
        let mut state = kode_editor::LexerState::INITIAL;
        let mut total_spans = 0_usize;
        let mut buf = Vec::new();
        for line in sample.source.lines() {
            buf.clear();
            state = lexer.tokenize_line_capped(line, state, &mut buf);
            total_spans += buf.len();
        }
        assert!(total_spans > 0, "expected highlight spans for {}", sample.filename);

        // Folding works purely locally without LSP.
        let folds = FoldingMap::from_source_with_language(sample.source, Some(lang));
        if sample.expect_fold {
            assert!(
                !folds.regions().is_empty(),
                "expected fold region for {}",
                sample.filename
            );
        }

        // Local declaration outline works for languages with keyword declarations.
        if sample.expect_symbol {
            let index = LocalSymbolIndex::from_tokens(lang.id(), sample.source, &[]).unwrap();
            assert!(
                !index.declarations().is_empty(),
                "expected local outline symbols for {}",
                sample.filename
            );
        }

        // Bracket matching finds valid pairs locally.
        if let Some(ch) = sample.bracket_needle {
            let idx = sample.source.find(ch).unwrap();
            let pair = find_matching_bracket(sample.source, idx);
            assert!(pair.is_some(), "expected matching bracket for {}", sample.filename);
        }

        // Search locates needles locally.
        let matcher = CompiledMatcher::compile(sample.needle, FindOptions::default())
            .unwrap_or_else(|err| panic!("compile matcher failed for {}: {err:?}", sample.needle));
        let (hits, _) = matcher
            .find_all_in_scope(sample.source, None, 0, 16)
            .unwrap_or_else(|err| panic!("search failed for {}: {err:?}", sample.needle));
        assert!(
            !hits.is_empty(),
            "expected search hit for {} in {}",
            sample.needle,
            sample.filename
        );
    }
}
