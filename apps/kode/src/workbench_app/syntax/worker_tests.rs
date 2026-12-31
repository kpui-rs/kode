// @author kongweiguang
#![deny(unsafe_code)]

//! Worker-thread Tree-sitter equivalence, chunk-boundary, and fallback regression tests.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use kode_buffer::TextBuffer;
use kode_core::services::DocumentId;

use super::highlight::types::SyntaxLineRange;
use super::highlight::{HighlightChunk as Chunk, SyntaxEngineKind, SyntaxHighlightJob};
use super::treesitter::{SyntaxEngineConfig, TreeSitterWorker};
use super::visible_editor_lines_window;
use crate::workbench_app::editor::EditDelta;
use crate::workbench_app::model::SyntaxKind;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|path| path.parent())
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

fn grammars_dir() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("KODE_GRAMMARS_DIR") {
        let path = PathBuf::from(explicit);
        if path.join("rust.dll").is_file() {
            return Some(path);
        }
    }
    let root = workspace_root();
    let candidates = [
        root.join("target").join("release").join("grammars"),
        root.parent()
            .map_or_else(|| PathBuf::from("."), PathBuf::from)
            .join(".target-final")
            .join("release")
            .join("grammars"),
        root.parent()
            .map_or_else(|| PathBuf::from("."), PathBuf::from)
            .join("kode")
            .join("target")
            .join("release")
            .join("grammars"),
    ];
    candidates
        .into_iter()
        .find(|candidate| candidate.join("rust.dll").is_file())
}

fn config() -> Option<SyntaxEngineConfig> {
    let grammars = grammars_dir()?;
    let queries = workspace_root()
        .join("apps")
        .join("kode")
        .join("assets")
        .join("queries");
    Some(SyntaxEngineConfig::new(grammars, queries))
}

fn empty_config() -> SyntaxEngineConfig {
    let base = std::env::temp_dir().join("kode_a6_empty_grammars");
    let _ = std::fs::create_dir_all(&base);
    SyntaxEngineConfig::new(base.join("grammars"), base.join("queries"))
}

fn job(
    document: DocumentId,
    revision: u64,
    base_revision: u64,
    path: &str,
    deltas: Vec<EditDelta>,
    ranges: Vec<SyntaxLineRange>,
    source: &str,
) -> SyntaxHighlightJob {
    let buffer = TextBuffer::new(source).unwrap_or_else(|error| panic!("buffer failed: {error}"));
    SyntaxHighlightJob {
        document_id: document,
        revision,
        path: path.to_owned(), language_override: None,
        snapshot: buffer.piece_tree_snapshot(),
        base_revision,
        deltas,
        ranges,
    }
}

fn process_full(
    worker: &mut TreeSitterWorker,
    document: DocumentId,
    revision: u64,
    path: &str,
    source: &str,
) -> Chunk {
    let total = TextBuffer::new(source)
        .unwrap_or_else(|error| panic!("buffer failed: {error}"))
        .line_count();
    let cancel = AtomicBool::new(false);
    let chunks = worker.process(
        &job(
            document,
            revision,
            revision,
            path,
            Vec::new(),
            vec![SyntaxLineRange::new(0, total)],
            source,
        ),
        source,
        &cancel,
    );
    chunks
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("worker returned no full-document chunk"))
}

fn build_rust_source(lines: usize) -> String {
    let mut source = String::new();
    for index in 0..lines {
        source.push_str(&format!(
            "fn generated_{index}(value: u32) -> u32 {{\n    let text = \"ok\";\n    value + {index}\n}}\n"
        ));
    }
    source
}

fn line_count(source: &str) -> u64 {
    TextBuffer::new(source).map_or(1, |buffer| buffer.line_count())
}

fn delta_for_edit(old: &str, start: usize, removed: usize, inserted: &str) -> EditDelta {
    let mut new = String::with_capacity(old.len() + inserted.len());
    new.push_str(&old[..start]);
    new.push_str(inserted);
    new.push_str(&old[start + removed..]);
    let line_at = |text: &str, offset: usize| -> u64 {
        text[..offset].bytes().filter(|byte| *byte == b'\n').count() as u64
    };
    let old_start_line = line_at(old, start);
    let old_end_line = line_at(old, start + removed).saturating_add(1);
    let inserted_lines = line_at(&new, start + inserted.len())
        .saturating_sub(old_start_line)
        .saturating_add(1);
    EditDelta::from_parts(
        old_start_line,
        old_end_line,
        inserted_lines,
        line_count(&new),
        start as u64,
        (start + removed) as u64,
        (start + inserted.len()) as u64,
    )
}

fn assert_ts_chunk(chunk: &Chunk) {
    assert_eq!(
        chunk.engine,
        SyntaxEngineKind::TreeSitter,
        "expected Tree-sitter chunk for {} lines {}..{}",
        chunk.line_start,
        chunk.line_end,
        chunk.lines.len()
    );
}

#[test]
fn syntax_worker_window_from_every_line_matches_full_document_query() {
    let Some(config) = config() else {
        return;
    };
    let source = build_rust_source(24);
    let total = line_count(&source);
    let document = DocumentId::new(10);
    let cancel = AtomicBool::new(false);
    let mut worker = TreeSitterWorker::new(config);
    let full = process_full(&mut worker, document, 1, "main.rs", &source);
    assert_ts_chunk(&full);
    for start in 0..total {
        let end = start.saturating_add(7).min(total);
        let chunks = worker.process(
            &job(
                document,
                1,
                1,
                "main.rs",
                Vec::new(),
                vec![SyntaxLineRange::new(start, end)],
                &source,
            ),
            &source,
            &cancel,
        );
        let chunk = chunks
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("missing chunk at line {start}"));
        assert_ts_chunk(&chunk);
        assert_eq!(chunk.line_start, start);
        assert_eq!(
            chunk.lines,
            full.lines[start as usize..end as usize].to_vec(),
            "window starting at line {start} diverged from the full-document query"
        );
    }
}

#[test]
fn syntax_worker_five_hundred_random_edits_match_fresh_full_reparse() {
    let Some(config) = config() else {
        return;
    };
    let document = DocumentId::new(11);
    let cancel = AtomicBool::new(false);
    let mut incremental = TreeSitterWorker::new(config.clone());
    let mut reference = TreeSitterWorker::new(config);
    let mut source = build_rust_source(18);
    let _ = process_full(&mut incremental, document, 1, "main.rs", &source);
    let _ = process_full(&mut reference, document, 1, "main.rs", &source);
    let mut state = 0x1234_5678_9abc_def0_u64;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        state >> 33
    };
    let alphabet = ["x", "1", " ", "\n", "a"];
    for step in 0..500_u64 {
        let revision = step + 2;
        let mut start = if source.is_empty() {
            0
        } else {
            (next() as usize) % source.len()
        };
        while start > 0 && !source.is_char_boundary(start) {
            start -= 1;
        }
        let removed = if source.len() > 10 && (next() % 3 == 0 || source.len() > 60_000) {
            1 + ((next() as usize) % 3).min(source.len() - start - 1)
        } else {
            0
        };
        let inserted = if removed == 0 || next() % 2 == 0 {
            alphabet[(next() as usize) % alphabet.len()]
        } else {
            ""
        };
        let delta = delta_for_edit(&source, start, removed, inserted);
        let mut updated = String::with_capacity(source.len() + inserted.len());
        updated.push_str(&source[..start]);
        updated.push_str(inserted);
        updated.push_str(&source[start + removed..]);
        let total = line_count(&updated);
        let chunks = incremental.process(
            &job(
                document,
                revision,
                revision - 1,
                "main.rs",
                vec![delta],
                vec![SyntaxLineRange::new(0, total)],
                &updated,
            ),
            &updated,
            &cancel,
        );
        let incremental_chunk = chunks
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("incremental chunk missing at step {step}"));
        assert_ts_chunk(&incremental_chunk);
        let reference_chunk = process_full(&mut reference, document, revision, "main.rs", &updated);
        assert_eq!(
            incremental_chunk.lines, reference_chunk.lines,
            "incremental parse diverged from fresh reparse at step {step}"
        );
        source = updated;
    }
}

#[test]
fn syntax_worker_crosses_sixteen_kibibyte_strings_and_comments() {
    let Some(config) = config() else {
        return;
    };
    let long_string = "a".repeat(20 * 1024);
    let long_comment = "b".repeat(20 * 1024);
    let source =
        format!("fn main() {{\n    let s = \"{long_string}\";\n    /* {long_comment} */\n}}\n");
    let total = line_count(&source);
    let document = DocumentId::new(12);
    let mut worker = TreeSitterWorker::new(config);
    let chunk = process_full(&mut worker, document, 1, "main.rs", &source);
    assert_ts_chunk(&chunk);
    let string_line = &chunk.lines[1].spans;
    let comment_line = &chunk.lines[2].spans;
    assert!(
        string_line
            .iter()
            .any(|span| span.kind == SyntaxKind::String && span.end_byte > 16 * 1024),
        "string beyond the 16 KiB query boundary must survive chunked queries"
    );
    assert!(
        comment_line
            .iter()
            .any(|span| span.kind == SyntaxKind::Comment && span.end_byte > 16 * 1024),
        "comment beyond the 16 KiB query boundary must survive chunked queries"
    );
    assert_eq!(chunk.line_end, total);
}

#[test]
fn syntax_worker_handles_crlf_cjk_emoji_and_eof_ranges() {
    let Some(config) = config() else {
        return;
    };
    let crlf = "fn main() {\r\n    let x = 1;\r\n}\r\n";
    let lf = "fn main() {\n    let x = 1;\n}\n";
    let document = DocumentId::new(13);
    let mut worker = TreeSitterWorker::new(config);
    let crlf_chunk = process_full(&mut worker, document, 1, "main.rs", crlf);
    let lf_chunk = process_full(&mut worker, document, 2, "main.rs", lf);
    assert_ts_chunk(&crlf_chunk);
    assert_eq!(
        crlf_chunk.lines[0].spans, lf_chunk.lines[0].spans,
        "CRLF must not shift line-relative spans"
    );
    for line in &crlf_chunk.lines {
        let content_len = line.spans.last().map_or(0, |span| span.end_byte) as usize;
        assert!(
            content_len <= 11 + 16,
            "CRLF line spans stay inside content"
        );
    }

    let unicode_source =
        "fn main() {\n    let s = \"中文😀é\"; // 注释😀\n    let end = s.len();\n}\n";
    let unicode_chunk = process_full(&mut worker, document, 3, "main.rs", unicode_source);
    assert_ts_chunk(&unicode_chunk);
    let line_text = unicode_source.lines().nth(1).unwrap_or("");
    for span in &unicode_chunk.lines[1].spans {
        let start = span.start_byte as usize;
        let end = span.end_byte as usize;
        assert!(line_text.is_char_boundary(start));
        assert!(line_text.is_char_boundary(end));
    }
    assert!(
        unicode_chunk.lines[1]
            .spans
            .iter()
            .any(|span| span.kind == SyntaxKind::String)
    );
    let total = line_count(unicode_source);
    let cancel = AtomicBool::new(false);
    let eof = worker.process(
        &job(
            document,
            3,
            3,
            "main.rs",
            Vec::new(),
            vec![SyntaxLineRange::new(total - 1, total)],
            unicode_source,
        ),
        unicode_source,
        &cancel,
    );
    let eof_chunk = eof
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("EOF chunk missing"));
    assert_eq!(
        eof_chunk.lines,
        unicode_chunk.lines[(total - 1) as usize..].to_vec()
    );
}

#[test]
fn syntax_worker_undo_redo_reverts_incremental_tree_to_fresh_parse() {
    let Some(config) = config() else {
        return;
    };
    let document = DocumentId::new(14);
    let cancel = AtomicBool::new(false);
    let mut worker = TreeSitterWorker::new(config.clone());
    let original = "fn main() {\n    let value = 1;\n}\n";
    let insert_at = original.find("1").unwrap_or(0);
    let delta = delta_for_edit(original, insert_at, 1, "42");
    let edited = "fn main() {\n    let value = 42;\n}\n";
    let _ = worker.process(
        &job(
            document,
            2,
            1,
            "main.rs",
            vec![delta],
            vec![SyntaxLineRange::new(0, line_count(edited))],
            edited,
        ),
        edited,
        &cancel,
    );
    let undo_delta = delta.inverted();
    let undone = worker.process(
        &job(
            document,
            3,
            2,
            "main.rs",
            vec![undo_delta],
            vec![SyntaxLineRange::new(0, line_count(original))],
            original,
        ),
        original,
        &cancel,
    );
    let undone_chunk = undone
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("undo chunk missing"));
    let mut reference = TreeSitterWorker::new(config);
    let fresh = process_full(&mut reference, document, 3, "main.rs", original);
    assert_eq!(undone_chunk.lines, fresh.lines);
}

#[test]
fn syntax_worker_rus_typescript_markdown_ready_and_java_falls_back() {
    let Some(config) = config() else {
        return;
    };
    let cases = [
        ("main.rs", "fn main() { let s = \"hi\"; }\n", "rust.dll"),
        (
            "app.ts",
            "export function greet(name: string): number { return 1; }\n",
            "typescript.dll",
        ),
        (
            "README.md",
            "# Heading\n\n[link](https://example.com)\n",
            "markdown.dll",
        ),
    ];
    let document = DocumentId::new(15);
    for (path, source, dll) in cases {
        if !PathBuf::from(&config.grammars_dir).join(dll).is_file() {
            continue;
        }
        let mut worker = TreeSitterWorker::new(config.clone());
        let chunk = process_full(&mut worker, document, 1, path, source);
        assert_ts_chunk(&chunk);
    }

    let java_dll = PathBuf::from(&config.grammars_dir).join("java.dll").is_file();
    let mut java_worker = TreeSitterWorker::new(config);
    let java = "public class Main { public static void main(String[] args) {} }\n";
    let java_chunk = process_full(&mut java_worker, document, 1, "Main.java", java);
    let expected = if java_dll { SyntaxEngineKind::TreeSitter } else { SyntaxEngineKind::Fallback };
    assert_eq!(java_chunk.engine, expected, "Java engine must match java.dll presence");
    let buffer =
        TextBuffer::new(java).unwrap_or_else(|error| panic!("java buffer failed: {error}"));
    let lines = visible_editor_lines_window(
        &buffer,
        "Main.java",
        super::LineWindow {
            start_line: 0,
            max_lines: 1,
            start_col: 0,
            max_cols: 120,
            cursor_offset: None,
        },
    )
    .unwrap_or_else(|error| panic!("java fallback projection failed: {error}"));
    assert!(
        lines[0]
            .spans
            .iter()
            .any(|span| span.kind == SyntaxKind::Keyword),
        "FastLexer fallback must still highlight Java keywords"
    );
}

#[test]
fn syntax_worker_missing_grammar_dll_falls_back_for_every_language() {
    let mut worker = TreeSitterWorker::new(empty_config());
    let chunk = process_full(
        &mut worker,
        DocumentId::new(16),
        1,
        "main.rs",
        "fn main() {}\n",
    );
    assert_eq!(chunk.engine, SyntaxEngineKind::Fallback);
    assert_eq!(worker.retained_count(), 0);
    assert_eq!(worker.retained_bytes(), 0);
}
