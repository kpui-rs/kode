// @author kongweiguang
#![deny(unsafe_code)]

//! Golden token assertions for all 10 first-batch Tree-sitter languages plus Markdown fenced-code
//! injection highlighting against real compiled `grammars/<lang>.dll` and external `.scm` bundles.

use std::path::PathBuf;

use crate::syntax::{
    GrammarRegistry, GrammarStatus, TOKEN_ATTRIBUTE, TOKEN_COMMENT, TOKEN_FUNCTION, TOKEN_KEYWORD,
    TOKEN_NUMBER, TOKEN_STRING, TOKEN_TAG, TOKEN_TYPE,
};
use crate::HighlightSpan;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

fn grammars_dir() -> PathBuf {
    if let Ok(explicit) = std::env::var("KODE_GRAMMARS_DIR") {
        let p = PathBuf::from(explicit);
        if p.is_dir() {
            return p;
        }
    }
    if let Some(p) = workspace_root()
        .parent()
        .map(|p| p.join(".target-final/release/grammars"))
        && p.is_dir()
    {
        return p;
    }
    workspace_root().join("target/release/grammars")
}

fn queries_dir() -> PathBuf {
    workspace_root().join("apps/kode/assets/queries")
}

fn token_at(source: &str, spans: &[HighlightSpan], needle: &str) -> Option<u16> {
    let start = source.find(needle)? as u32;
    let end = start + needle.len() as u32;
    spans
        .iter()
        .find(|s| s.start_byte <= start && s.end_byte >= end)
        .map(|s| s.token_kind)
}

fn highlight(reg: &mut GrammarRegistry, lang: &str, src: &str) -> Option<Vec<HighlightSpan>> {
    if !reg.grammars_dir().join(format!("{lang}.dll")).is_file() {
        return None;
    }
    let status = reg.ensure_loaded(lang).clone();
    assert!(matches!(status, GrammarStatus::Ready { .. }), "{lang}: expected Ready, got {status:?}");
    let mut doc = reg.grammar(lang)?.new_document()?;
    assert!(doc.parse(src), "{lang}: parse failed");
    let spans = reg.query_spans_with_injections(lang, &doc, src, 0, src.len());
    // Spans must be strictly sorted and non-overlapping.
    for pair in spans.windows(2) {
        assert!(pair[0].end_byte <= pair[1].start_byte, "{lang}: overlapping spans {pair:?}");
    }
    Some(spans)
}

#[cfg(windows)]
#[test]
fn golden_tokens_systems_and_config_languages() {
    let mut reg = GrammarRegistry::new(grammars_dir(), queries_dir());

    let rust = "//! module doc\n// line comment\n#[derive(Debug)]\npub const MAX_RETRY_COUNT: usize = 3;\npub mod demo;\nuse std::fmt::Result;\npub fn greet(x: u32) -> String {\n    let msg = \"kpui\";\n    let n = 42;\n    let _ = MAX_RETRY_COUNT;\n    msg.to_owned()\n}\n";
    if let Some(spans) = highlight(&mut reg, "rust", rust) {
        assert_eq!(token_at(rust, &spans, "//! module doc"), Some(TOKEN_COMMENT), "rust doc comment");
        assert_eq!(token_at(rust, &spans, "// line comment"), Some(TOKEN_COMMENT), "rust line comment");
        assert_eq!(token_at(rust, &spans, "pub"), Some(TOKEN_KEYWORD), "rust pub");
        assert_eq!(token_at(rust, &spans, "MAX_RETRY_COUNT"), Some(TOKEN_NUMBER), "rust SCREAMING_CASE constant");
        let const_use = rust.rfind("MAX_RETRY_COUNT").unwrap_or(0) as u32;
        assert_eq!(
            spans.iter().find(|s| s.start_byte <= const_use && s.end_byte >= const_use + 15).map(|s| s.token_kind),
            Some(TOKEN_NUMBER),
            "rust SCREAMING_CASE constant use must beat @constructor"
        );
        let mod_pos = rust.find("mod demo").unwrap_or(0) as u32;
        assert_eq!(spans.iter().find(|s| s.start_byte <= mod_pos && s.end_byte >= mod_pos + 3).map(|s| s.token_kind), Some(TOKEN_KEYWORD), "rust mod");
        assert_eq!(token_at(rust, &spans, "use"), Some(TOKEN_KEYWORD), "rust use");
        assert_eq!(token_at(rust, &spans, "fn"), Some(TOKEN_KEYWORD), "rust fn");
        assert_eq!(token_at(rust, &spans, "let"), Some(TOKEN_KEYWORD), "rust let");
        assert_eq!(token_at(rust, &spans, "greet"), Some(TOKEN_FUNCTION), "rust function");
        assert_eq!(token_at(rust, &spans, "String"), Some(TOKEN_TYPE), "rust type");
        assert_eq!(token_at(rust, &spans, "\"kpui\""), Some(TOKEN_STRING), "rust string");
        assert_eq!(token_at(rust, &spans, "42"), Some(TOKEN_NUMBER), "rust number");
        assert!(spans.iter().any(|s| s.token_kind == TOKEN_ATTRIBUTE), "rust attribute expected: {spans:?}");
    }

    let toml = "# comment\n[package]\nname = \"kode\"\nversion = 1\n";
    if let Some(spans) = highlight(&mut reg, "toml", toml) {
        assert_eq!(token_at(toml, &spans, "# comment"), Some(TOKEN_COMMENT), "toml comment");
        assert_eq!(token_at(toml, &spans, "\"kode\""), Some(TOKEN_STRING), "toml string");
        assert_eq!(token_at(toml, &spans, "1"), Some(TOKEN_NUMBER), "toml number");
        assert_eq!(token_at(toml, &spans, "name"), Some(TOKEN_TAG), "toml key");
    }

    let json = "{\"name\": \"kode\", \"count\": 7, \"ok\": true}\n";
    if let Some(spans) = highlight(&mut reg, "json", json) {
        assert_eq!(token_at(json, &spans, "\"kode\""), Some(TOKEN_STRING), "json string");
        assert_eq!(token_at(json, &spans, "7"), Some(TOKEN_NUMBER), "json number");
        assert_eq!(token_at(json, &spans, "true"), Some(TOKEN_KEYWORD), "json bool");
    }

    let c_src = "// c comment\nint main() { const char *s = \"ok\"; return 0; }\n";
    if let Some(spans) = highlight(&mut reg, "c", c_src) {
        assert_eq!(token_at(c_src, &spans, "// c comment"), Some(TOKEN_COMMENT), "c comment");
        assert_eq!(token_at(c_src, &spans, "return"), Some(TOKEN_KEYWORD), "c return");
        assert_eq!(token_at(c_src, &spans, "\"ok\""), Some(TOKEN_STRING), "c string");
        assert_eq!(token_at(c_src, &spans, "0"), Some(TOKEN_NUMBER), "c number");
    }

    let yaml = "# cfg\nname: kode\nport: 8080\nenabled: true\n";
    if let Some(spans) = highlight(&mut reg, "yaml", yaml) {
        assert_eq!(token_at(yaml, &spans, "# cfg"), Some(TOKEN_COMMENT), "yaml comment");
        assert_eq!(token_at(yaml, &spans, "8080"), Some(TOKEN_NUMBER), "yaml number");
        assert_eq!(token_at(yaml, &spans, "true"), Some(TOKEN_KEYWORD), "yaml bool");
    }
}

#[cfg(windows)]
#[test]
fn golden_tokens_scripting_markup_and_markdown_injection() {
    let mut reg = GrammarRegistry::new(grammars_dir(), queries_dir());

    let ts = "// note\nconst MAX_ITEMS = 9;\nexport function hello(name: string): number {\n    const s = \"hi\";\n    return MAX_ITEMS + 42;\n}\n";
    if let Some(spans) = highlight(&mut reg, "typescript", ts) {
        assert_eq!(token_at(ts, &spans, "// note"), Some(TOKEN_COMMENT), "ts comment");
        assert_eq!(token_at(ts, &spans, "MAX_ITEMS"), Some(TOKEN_NUMBER), "ts SCREAMING_CASE constant");
        assert_eq!(token_at(ts, &spans, "function"), Some(TOKEN_KEYWORD), "ts function kw");
        assert_eq!(token_at(ts, &spans, "const"), Some(TOKEN_KEYWORD), "ts const");
        assert_eq!(token_at(ts, &spans, "return"), Some(TOKEN_KEYWORD), "ts return");
        assert_eq!(token_at(ts, &spans, "hello"), Some(TOKEN_FUNCTION), "ts func name");
        assert_eq!(token_at(ts, &spans, "\"hi\""), Some(TOKEN_STRING), "ts string");
        assert_eq!(token_at(ts, &spans, "42"), Some(TOKEN_NUMBER), "ts number");
    }

    let py = "# py comment\nDEFAULT_LIMIT = 5\ndef add(a, b):\n    msg = \"sum\"\n    return DEFAULT_LIMIT + 3\n";
    if let Some(spans) = highlight(&mut reg, "python", py) {
        assert_eq!(token_at(py, &spans, "# py comment"), Some(TOKEN_COMMENT), "py comment");
        assert_eq!(token_at(py, &spans, "DEFAULT_LIMIT"), Some(TOKEN_NUMBER), "py SCREAMING_CASE constant");
        assert_eq!(token_at(py, &spans, "def"), Some(TOKEN_KEYWORD), "py def");
        assert_eq!(token_at(py, &spans, "return"), Some(TOKEN_KEYWORD), "py return");
        assert_eq!(token_at(py, &spans, "add"), Some(TOKEN_FUNCTION), "py func");
        assert_eq!(token_at(py, &spans, "\"sum\""), Some(TOKEN_STRING), "py string");
        assert_eq!(token_at(py, &spans, "3"), Some(TOKEN_NUMBER), "py number");
    }

    let sh = "# shell\nif true; then\n    echo \"hi\"\nfi\n";
    if let Some(spans) = highlight(&mut reg, "bash", sh) {
        assert_eq!(token_at(sh, &spans, "# shell"), Some(TOKEN_COMMENT), "bash comment");
        assert_eq!(token_at(sh, &spans, "if"), Some(TOKEN_KEYWORD), "bash if");
        assert_eq!(token_at(sh, &spans, "\"hi\""), Some(TOKEN_STRING), "bash string");
    }

    let html = "<!-- hi --><div class=\"card\">ok</div>\n";
    if let Some(spans) = highlight(&mut reg, "html", html) {
        assert_eq!(token_at(html, &spans, "<!-- hi -->"), Some(TOKEN_COMMENT), "html comment");
        assert_eq!(token_at(html, &spans, "div"), Some(TOKEN_TAG), "html tag");
        assert_eq!(token_at(html, &spans, "\"card\""), Some(TOKEN_STRING), "html string");
    }

    let md = "# Title\n\n```rust\nfn main() {\n    let s = \"injected\";\n}\n```\n";
    if let Some(spans) = highlight(&mut reg, "markdown", md) {
        assert_eq!(token_at(md, &spans, "fn"), Some(TOKEN_KEYWORD), "md injected rust fn");
        assert_eq!(token_at(md, &spans, "let"), Some(TOKEN_KEYWORD), "md injected rust let");
        assert_eq!(token_at(md, &spans, "\"injected\""), Some(TOKEN_STRING), "md injected rust string");
    }
}
