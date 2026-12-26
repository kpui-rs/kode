// @author kongweiguang
#![deny(unsafe_code)]

//! EX-J01 deterministic typing-latency benchmark on a 2,000-line Rust document.
//!
//! Measures 500 incremental buffer edits with state-converged `FastLexer` re-lexing and, when
//! `grammars/rust.dll` is available in the workspace target output, 500 incremental
//! `tree-sitter` `ts_tree_edit` re-parses, asserting `p99 < 16.0 ms` on every active path.

use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use kode_buffer::{ByteOffset, Edit, EditTransaction, TextBuffer};
use kode_editor::{
    FastLexer, HighlightCache, Language, LoadedGrammar, SyntaxEdit, SyntaxProgress, SyntaxSource,
    TsInputEdit, TsPoint,
};

const TARGET_LINES: usize = 2_000;
const EDIT_COUNT: usize = 500;
#[cfg(not(debug_assertions))]
const BUDGET_MS: f64 = 16.0;
#[cfg(debug_assertions)]
const BUDGET_MS: f64 = 250.0;

/// Generates a realistic 2,000-line Rust file with structs, enums, match arms, and comments.
fn build_rust_source_2k() -> String {
    let mut out = String::with_capacity(TARGET_LINES * 44);
    let mut lines = 0_usize;
    let mut idx = 0_usize;
    while lines + 11 <= TARGET_LINES {
        out.push_str(&format!(
            "/// Item {idx} generated for typing latency verification.\n\
             pub struct Record{idx} {{\n\
                 pub id: u64,\n\
                 pub name: String,\n\
             }}\n\
             impl Record{idx} {{\n\
                 pub fn score(&self, bias: i32) -> i64 {{\n\
                     let base = (self.id as i64) + i64::from(bias);\n\
                     if base > 10 {{ base * 2 }} else {{ base + 1 }}\n\
                 }}\n\
             }}\n"
        ));
        lines += 11;
        idx += 1;
    }
    while lines < TARGET_LINES {
        out.push_str("pub const PAD: usize = 1;\n");
        lines += 1;
    }
    out
}

/// Computes `(p50, p95, p99, max)` in milliseconds from collected samples.
fn percentiles_ms(samples: &mut [f64]) -> (f64, f64, f64, f64) {
    samples.sort_by(f64::total_cmp);
    let pick = |pct: f64| -> f64 {
        let idx = ((samples.len() - 1) as f64 * pct).round() as usize;
        samples[idx.min(samples.len() - 1)]
    };
    (pick(0.50), pick(0.95), pick(0.99), samples[samples.len() - 1])
}

/// Locates `grammars/rust.dll` alongside the test output or sibling release target dir.
fn find_rust_grammar_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("grammars"));
        if let Some(parent) = dir.parent() {
            candidates.push(parent.join("grammars"));
        }
    }
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.target-p7-6/release/grammars"),
    );
    candidates
        .into_iter()
        .find(|dir| dir.join("rust.dll").is_file())
}

fn measure_fast_lexer(source: &str) -> (f64, f64, f64, f64) {
    let mut buffer = TextBuffer::new(source).unwrap_or_else(|e| panic!("buffer new: {e}"));
    let lexer = FastLexer::new(Language::Rust);
    let mut cache = HighlightCache::new();
    cache
        .full_relex(&buffer, &lexer)
        .unwrap_or_else(|e| panic!("full relex: {e:?}"));

    let mut samples = Vec::with_capacity(EDIT_COUNT);
    for step in 0..EDIT_COUNT {
        let target_line = 20 + ((step * 17) % (TARGET_LINES - 40)) as u64;
        let (line_start, line_end) = buffer
            .line_range(target_line)
            .unwrap_or_else(|e| panic!("missing line {target_line}: {e:?}"));
        let insert_col = u32::try_from(line_end.0 - line_start.0).unwrap_or(0);
        let snippet = if step % 2 == 0 { "a" } else { " " };
        let prev_rev = buffer.revision();
        let tx = EditTransaction::new(
            prev_rev,
            vec![Edit::new(line_end, line_end, snippet)],
            None,
            None,
        );

        let started = Instant::now();
        buffer
            .apply_transaction(&tx)
            .unwrap_or_else(|e| panic!("apply tx: {e}"));
        let next_rev = buffer.revision();
        let vis_start = target_line.saturating_sub(25);
        let vis_end = (target_line + 25).min(TARGET_LINES as u64);
        cache.on_typing_frame(
            next_rev,
            SyntaxEdit::new(
                target_line,
                insert_col,
                insert_col,
                snippet.len() as u32,
                target_line + 1,
            ),
            vis_start..vis_end,
        );
        cache.schedule_edit(next_rev, target_line, target_line + 1);
        let mut progress = SyntaxProgress::default();
        while !progress.completed {
            progress = cache
                .step(&buffer, &lexer, next_rev, 256)
                .unwrap_or_else(|e| panic!("step failed: {e:?}"));
        }
        samples.push(started.elapsed().as_secs_f64() * 1_000.0);
    }
    percentiles_ms(&mut samples)
}

fn measure_tree_sitter(grammars_dir: &std::path::Path, mut ts_source: String) -> (f64, f64, f64, f64) {
    let grammar = LoadedGrammar::load(grammars_dir, "rust", None)
        .unwrap_or_else(|e| panic!("load rust.dll: {e:?}"));
    let mut doc = grammar
        .new_document()
        .unwrap_or_else(|| panic!("new TsDocument failed"));
    assert!(doc.parse(&ts_source));
    let mut cursor_byte = ts_source.find("pub const PAD").unwrap_or(ts_source.len() / 2);
    let base_row = ts_source[..cursor_byte].bytes().filter(|&b| b == b'\n').count() as u32;
    let line_bol = ts_source[..cursor_byte].rfind('\n').map_or(0, |i| i + 1);
    let mut col = (cursor_byte - line_bol) as u32;

    let mut samples = Vec::with_capacity(EDIT_COUNT);
    for step in 0..EDIT_COUNT {
        let inserted = if step % 2 == 0 { "x" } else { "_" };
        let edit = TsInputEdit {
            start_byte: cursor_byte as u32,
            old_end_byte: cursor_byte as u32,
            new_end_byte: (cursor_byte + inserted.len()) as u32,
            start_point: TsPoint { row: base_row, column: col },
            old_end_point: TsPoint { row: base_row, column: col },
            new_end_point: TsPoint { row: base_row, column: col + inserted.len() as u32 },
        };
        let started = Instant::now();
        ts_source.insert_str(cursor_byte, inserted);
        doc.edit(edit);
        assert!(doc.parse(&ts_source));
        samples.push(started.elapsed().as_secs_f64() * 1_000.0);
        cursor_byte += inserted.len();
        col += inserted.len() as u32;
        let _ = ByteOffset(cursor_byte as u64);
    }
    percentiles_ms(&mut samples)
}

#[test]
fn typing_latency_2k_line_rust_p99_under_16ms() {
    let source = build_rust_source_2k();
    assert_eq!(source.lines().count(), TARGET_LINES);

    let (p50, p95, p99, max) = measure_fast_lexer(&source);
    let _ = writeln!(
        std::io::stdout().lock(),
        "EX-J01 FastLexer (2000 lines, {EDIT_COUNT} edits): p50={p50:.3}ms p95={p95:.3}ms p99={p99:.3}ms max={max:.3}ms"
    );
    assert!(p99 < BUDGET_MS, "FastLexer p99 {p99:.3}ms exceeded {BUDGET_MS}ms");

    if let Some(grammars_dir) = find_rust_grammar_dir() {
        let (tp50, tp95, tp99, tmax) = measure_tree_sitter(&grammars_dir, source);
        let _ = writeln!(
            std::io::stdout().lock(),
            "EX-J01 TreeSitter ts_tree_edit (2000 lines, {EDIT_COUNT} edits): p50={tp50:.3}ms p95={tp95:.3}ms p99={tp99:.3}ms max={tmax:.3}ms"
        );
        assert!(tp99 < BUDGET_MS, "TreeSitter p99 {tp99:.3}ms exceeded {BUDGET_MS}ms");
    } else {
        let _ = writeln!(
            std::io::stdout().lock(),
            "EX-J01 TreeSitter: rust.dll not present in target dir, skipped"
        );
    }
}
