// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests proving multi-delta coalesced typing bursts stay on the incremental
//! Tree-sitter path, match fresh full parses, and fall back cleanly on invalid deltas.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use kode_buffer::TextBuffer;
use kode_core::services::DocumentId;

use super::super::super::highlight::types::SyntaxLineRange;
use super::super::super::highlight::{HighlightChunk, SyntaxEngineKind, SyntaxHighlightJob};
use super::super::{SyntaxEngineConfig, TreeSitterWorker};
use super::{IncrementalPlan, plan_incremental_edits};
use crate::workbench_app::editor::EditDelta;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|path| path.parent())
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

fn config() -> Option<SyntaxEngineConfig> {
    let root = workspace_root();
    let candidates = [
        std::env::var_os("KODE_GRAMMARS_DIR").map(PathBuf::from),
        Some(root.join("target").join("release").join("grammars")),
        Some(
            root.parent()
                .map_or_else(|| PathBuf::from("."), PathBuf::from)
                .join("kode")
                .join("target")
                .join("release")
                .join("grammars"),
        ),
    ];
    let grammars = candidates
        .into_iter()
        .flatten()
        .find(|dir| dir.join("rust.dll").is_file())?;
    let queries = root.join("apps").join("kode").join("assets").join("queries");
    Some(SyntaxEngineConfig::new(grammars, queries))
}

fn build_large_rust(functions: usize) -> String {
    let mut out = String::with_capacity(functions * 96);
    for idx in 0..functions {
        out.push_str(&format!(
            "pub fn generated_{idx:04}(value: u32) -> u32 {{\n    let msg = \"ok\";\n    let _ = msg;\n    value.wrapping_add({idx})\n}}\n"
        ));
    }
    out
}

fn line_count(source: &str) -> u64 {
    source.as_bytes().iter().filter(|&&b| b == b'\n').count() as u64 + 1
}

fn apply_edit(source: &mut String, start: usize, removed: usize, inserted: &str) -> EditDelta {
    let line_at = |text: &str, offset: usize| -> u64 {
        text.as_bytes()[..offset]
            .iter()
            .filter(|&&b| b == b'\n')
            .count() as u64
    };
    let old_start_line = line_at(source, start);
    let old_end_line = line_at(source, start + removed).saturating_add(1);
    let old_end_byte = start + removed;
    source.replace_range(start..old_end_byte, inserted);
    let new_end_byte = start + inserted.len();
    let inserted_lines = line_at(source, new_end_byte)
        .saturating_sub(old_start_line)
        .saturating_add(1);
    EditDelta::from_parts(
        old_start_line,
        old_end_line,
        inserted_lines,
        line_count(source),
        start as u64,
        old_end_byte as u64,
        new_end_byte as u64,
    )
}

fn make_job(
    doc: DocumentId,
    revision: u64,
    base_revision: u64,
    deltas: Vec<EditDelta>,
    start_line: u64,
    end_line: u64,
    source: &str,
) -> SyntaxHighlightJob {
    let buffer = TextBuffer::new(source).unwrap_or_else(|e| panic!("buffer failed: {e}"));
    SyntaxHighlightJob {
        document_id: doc,
        revision,
        path: "perf_large.rs".to_owned(),
        language_override: None,
        snapshot: buffer.piece_tree_snapshot(),
        base_revision,
        deltas,
        ranges: vec![SyntaxLineRange::new(start_line, end_line)],
    }
}

fn run_one(worker: &mut TreeSitterWorker, job: &SyntaxHighlightJob, source: &str) -> HighlightChunk {
    let cancel = AtomicBool::new(false);
    worker
        .process(job, source, &cancel)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("worker returned no chunk"))
}

#[test]
fn multi_delta_single_line_burst_uses_incremental_and_matches_full_parse() {
    let Some(cfg) = config() else {
        panic!("rust.dll grammar pack required for incremental Tree-sitter test");
    };
    let doc = DocumentId::new(301);
    let mut source = build_large_rust(600); // 3,000 lines
    let total = line_count(&source);

    let mut worker = TreeSitterWorker::new(cfg.clone());
    let initial = make_job(doc, 1, 1, Vec::new(), 0, total, &source);
    let chunk0 = run_one(&mut worker, &initial, &source);
    assert_eq!(chunk0.engine, SyntaxEngineKind::TreeSitter);
    assert_eq!(worker.parse_counters(), (0, 1, 0, false));

    // Coalesce 40 rapid single-line edits before the worker wakes up (simulating typing burst).
    let anchor = source.find("let msg = \"ok\"").unwrap_or(0) + 11;
    let mut cursor = anchor;
    let mut deltas = Vec::new();
    for step in 0..40_usize {
        let ch = if step % 9 == 4 { " " } else { "x" };
        deltas.push(apply_edit(&mut source, cursor, 0, ch));
        cursor += ch.len();
    }
    let updated_total = line_count(&source);
    assert_eq!(updated_total, total);
    assert_eq!(deltas.len(), 40);

    let burst_job = make_job(doc, 41, 1, deltas, 0, updated_total, &source);
    let incremental_chunk = run_one(&mut worker, &burst_job, &source);
    assert_eq!(incremental_chunk.engine, SyntaxEngineKind::TreeSitter);
    assert_eq!(
        worker.parse_counters(),
        (1, 1, 40, false),
        "40 coalesced single-line edits must apply sequentially without falling back to full_parse"
    );

    let mut reference = TreeSitterWorker::new(cfg);
    let fresh_job = make_job(doc, 41, 41, Vec::new(), 0, updated_total, &source);
    let fresh_chunk = run_one(&mut reference, &fresh_job, &source);
    assert_eq!(incremental_chunk.lines, fresh_chunk.lines);
}

#[test]
fn multi_delta_disjoint_and_line_join_edits_stay_sequential_and_exact() {
    let Some(cfg) = config() else {
        panic!("rust.dll grammar pack required for incremental Tree-sitter test");
    };
    let doc = DocumentId::new(302);
    let mut source = build_large_rust(500); // 2,500 lines
    let total = line_count(&source);

    let mut worker = TreeSitterWorker::new(cfg.clone());
    let _ = run_one(
        &mut worker,
        &make_job(doc, 1, 1, Vec::new(), 0, total, &source),
        &source,
    );

    // Distant edits plus a line join and a trailing newline edit on the last delta.
    let mut deltas = Vec::new();
    let early = source.find("generated_0005").unwrap_or(0);
    deltas.push(apply_edit(&mut source, early, 0, "/*a*/"));
    let late = source.find("generated_0450").unwrap_or(0);
    deltas.push(apply_edit(&mut source, late, 0, "/*b*/"));
    let join_nl = source[late..].find('\n').map_or(0, |off| late + off);
    deltas.push(apply_edit(&mut source, join_nl, 1, " "));
    let mid = source.find("generated_0200").unwrap_or(0);
    deltas.push(apply_edit(&mut source, mid, 0, "fn extra() {}\n"));
    let updated_total = line_count(&source);

    let inc_chunk = run_one(
        &mut worker,
        &make_job(doc, 5, 1, deltas, 0, updated_total, &source),
        &source,
    );
    assert_eq!(inc_chunk.engine, SyntaxEngineKind::TreeSitter);
    assert_eq!(worker.parse_counters(), (1, 1, 4, false));

    let mut reference = TreeSitterWorker::new(cfg);
    let fresh_chunk = run_one(
        &mut reference,
        &make_job(doc, 5, 5, Vec::new(), 0, updated_total, &source),
        &source,
    );
    assert_eq!(inc_chunk.lines, fresh_chunk.lines);
}

#[test]
fn multi_delta_with_interior_newline_uses_incremental_envelope_and_matches_full() {
    let Some(cfg) = config() else {
        panic!("rust.dll grammar pack required for incremental Tree-sitter test");
    };
    let doc = DocumentId::new(303);
    let mut source = build_large_rust(400); // 2,000 lines
    let total = line_count(&source);

    let mut worker = TreeSitterWorker::new(cfg.clone());
    let _ = run_one(
        &mut worker,
        &make_job(doc, 1, 1, Vec::new(), 0, total, &source),
        &source,
    );

    let mut pos = source.find("let _ = msg;").unwrap_or(0);
    let mut deltas = Vec::new();
    for piece in ["let a = 1;", "\n    ", "let b = 2;", "\n    ", "let c = 3;"] {
        deltas.push(apply_edit(&mut source, pos, 0, piece));
        pos += piece.len();
    }
    let updated_total = line_count(&source);
    let inc_chunk = run_one(
        &mut worker,
        &make_job(doc, 6, 1, deltas, 0, updated_total, &source),
        &source,
    );
    assert_eq!(inc_chunk.engine, SyntaxEngineKind::TreeSitter);
    assert_eq!(worker.parse_counters(), (1, 1, 1, true));

    let mut reference = TreeSitterWorker::new(cfg);
    let fresh_chunk = run_one(
        &mut reference,
        &make_job(doc, 6, 6, Vec::new(), 0, updated_total, &source),
        &source,
    );
    assert_eq!(inc_chunk.lines, fresh_chunk.lines);
}

#[test]
fn invalid_or_truncated_delta_list_falls_back_cleanly_to_full_parse() {
    let Some(cfg) = config() else {
        panic!("rust.dll grammar pack required for incremental Tree-sitter test");
    };
    let doc = DocumentId::new(304);
    let mut source = build_large_rust(300); // 1,500 lines
    let total = line_count(&source);

    let mut worker = TreeSitterWorker::new(cfg.clone());
    let _ = run_one(
        &mut worker,
        &make_job(doc, 1, 1, Vec::new(), 0, total, &source),
        &source,
    );

    // Build 5 deltas and drop the last one to simulate a truncated queue.
    let anchor = source.find("let msg = \"ok\"").unwrap_or(0);
    let mut cursor = anchor;
    let mut deltas = Vec::new();
    for piece in ["a", "b", "c", "d", "e"] {
        deltas.push(apply_edit(&mut source, cursor, 0, piece));
        cursor += piece.len();
    }
    let truncated = deltas[..4].to_vec();
    let updated_total = line_count(&source);
    let fallback_chunk = run_one(
        &mut worker,
        &make_job(doc, 6, 1, truncated, 0, updated_total, &source),
        &source,
    );
    assert_eq!(fallback_chunk.engine, SyntaxEngineKind::TreeSitter);
    assert_eq!(
        worker.parse_counters(),
        (0, 2, 0, false),
        "truncated delta list must fall back to full_parse"
    );

    let mut reference = TreeSitterWorker::new(cfg);
    let fresh_chunk = run_one(
        &mut reference,
        &make_job(doc, 6, 6, Vec::new(), 0, updated_total, &source),
        &source,
    );
    assert_eq!(fallback_chunk.lines, fresh_chunk.lines);

    // Also test out-of-bounds and wrong-line-count deltas directly on the planner.
    let sample = "fn a() {\n    let x = 1;\n}\n";
    let bogus_oob = EditDelta::from_parts(0, 1, 1, 4, 999, 999, 1000);
    assert!(plan_incremental_edits(sample, sample, &[bogus_oob]).is_none());
    let bogus_row = EditDelta::from_parts(2, 3, 1, 4, 0, 0, 1);
    assert!(plan_incremental_edits(sample, "xfn a() {\n    let x = 1;\n}\n", &[bogus_row]).is_none());
    assert!(matches!(
        plan_incremental_edits(
            sample,
            "xfn a() {\n    let x = 1;\n}\n",
            &[EditDelta::from_parts(0, 1, 1, 4, 0, 0, 1)]
        ),
        Some(IncrementalPlan::Sequential(edits)) if edits.len() == 1
    ));
}
