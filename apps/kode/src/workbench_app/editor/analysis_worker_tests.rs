// @author kongweiguang
#![deny(unsafe_code)]

//! Focused regressions for the background analysis worker lifecycle, coalescing, and budgets.

use std::collections::BTreeSet;
use std::mem::{size_of, size_of_val};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kode_buffer::TextBuffer;
use kode_core::services::DocumentId;
use kode_editor::{GrammarRegistry, SemanticToken, SyntaxProvider};

use super::analysis_worker::{AnalysisJob, AnalysisResult, AnalysisWorker};
use super::builtin_grammars;
use crate::workbench_app::syntax::highlight::types::SyntaxLineRange;
use crate::workbench_app::syntax::highlight::{
    HighlightChunk, SyntaxEngineKind, SyntaxHighlightJob,
};
use crate::workbench_app::syntax::treesitter::SyntaxEngineConfig;

fn syntax_config() -> Option<SyntaxEngineConfig> {
    let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest
        .parent()
        .and_then(|path| path.parent())
        .map_or_else(|| std::path::PathBuf::from("."), std::path::PathBuf::from);
    let grammars = std::env::var("KODE_GRAMMARS_DIR")
        .ok()
        .map(std::path::PathBuf::from)
        .filter(|path| path.join("rust.dll").is_file())
        .or_else(|| {
            let sibling = root
                .parent()
                .map_or_else(|| std::path::PathBuf::from("."), std::path::PathBuf::from)
                .join("kode")
                .join("target")
                .join("release")
                .join("grammars");
            sibling.join("rust.dll").is_file().then_some(sibling)
        })?;
    let queries = root
        .join("apps")
        .join("kode")
        .join("assets")
        .join("queries");
    Some(SyntaxEngineConfig::new(grammars, queries))
}

fn poll_chunks(worker: &AnalysisWorker, timeout: Duration) -> Vec<HighlightChunk> {
    let deadline = Instant::now() + timeout;
    let mut chunks = Vec::new();
    loop {
        chunks.extend(worker.poll().chunks);
        if !chunks.is_empty() {
            return chunks;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for syntax chunks"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn grammar_registry() -> Arc<GrammarRegistry> {
    builtin_grammars().unwrap_or_else(|error| panic!("builtin grammars failed: {error}"))
}

fn snapshot_text(text: &str) -> kode_buffer::PieceTreeSnapshot {
    let buffer = TextBuffer::new(text).unwrap_or_else(|error| panic!("buffer failed: {error}"));
    buffer.piece_tree_snapshot()
}

fn job(
    document: u64,
    revision: u64,
    content_generation: u64,
    grammar_generation: u64,
    text: &str,
    due_at: Option<Instant>,
) -> AnalysisJob {
    AnalysisJob {
        document_id: DocumentId::new(document),
        document_revision: revision,
        content_generation,
        language_id: "rust".to_owned(),
        grammar_generation,
        snapshot: snapshot_text(text),
        due_at,
        panic_for_test: false,
    }
}

fn poll_until(
    worker: &AnalysisWorker,
    timeout: Duration,
    done: impl Fn(&[AnalysisResult]) -> bool,
) -> Vec<AnalysisResult> {
    let deadline = Instant::now() + timeout;
    let mut collected = Vec::new();
    loop {
        let poll = worker.poll();
        assert!(
            poll.failure.is_none(),
            "unexpected worker failure: {:?}",
            poll.failure
        );
        collected.extend(poll.results);
        if done(&collected) {
            return collected;
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for analysis result");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn wait_in_flight(worker: &AnalysisWorker, document: DocumentId) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while worker.in_flight_for_test() != Some(document) {
        assert!(
            Instant::now() < deadline,
            "worker did not start in-flight job for {document:?}"
        );
        std::thread::yield_now();
    }
}

fn large_rust_source(target_bytes: usize) -> String {
    let mut text = String::with_capacity(target_bytes + 64);
    let mut index = 0_u64;
    while text.len() < target_bytes {
        text.push_str(&format!(
            "fn generated_{index}() {{\n    let value = {index};\n    if value > 0 {{\n        value += 1;\n    }}\n}}\n"
        ));
        index = index.saturating_add(1);
    }
    text
}

#[test]
fn syntax_worker_publishes_tree_sitter_chunks_from_background_thread() {
    let Some(config) = syntax_config() else {
        return;
    };
    let grammars = grammar_registry();
    let mut worker = AnalysisWorker::spawn_with_syntax_config(Arc::clone(&grammars), config);
    let source = "fn main() { let value = 42; }\n";
    let buffer = TextBuffer::new(source).unwrap_or_else(|error| panic!("buffer failed: {error}"));
    worker.submit_syntax(SyntaxHighlightJob {
        document_id: DocumentId::new(21),
        revision: 7,
        path: "main.rs".to_owned(),
        language_override: None,
        snapshot: buffer.piece_tree_snapshot(),
        base_revision: 7,
        deltas: Vec::new(),
        ranges: vec![SyntaxLineRange::new(0, buffer.line_count())],
    });
    let chunks = poll_chunks(&worker, Duration::from_secs(3));
    assert_eq!(chunks[0].document_id, DocumentId::new(21));
    assert_eq!(chunks[0].revision, 7);
    assert_eq!(chunks[0].engine, SyntaxEngineKind::TreeSitter);
    worker.shutdown();
}

#[test]
fn worker_processes_job_and_returns_identity_folding_and_outline() {
    let grammars = grammar_registry();
    let worker = AnalysisWorker::spawn(Arc::clone(&grammars));
    let generation = grammars.generation();
    let source = "fn alpha() {\n    let x = 1;\n}\n";
    worker.submit(job(1, 5, 2, generation, source, None));
    let results = poll_until(&worker, Duration::from_secs(3), |results| {
        !results.is_empty()
    });
    assert_eq!(results.len(), 1);
    let result = &results[0];
    assert_eq!(result.document_id, DocumentId::new(1));
    assert_eq!(result.document_revision, 5);
    assert_eq!(result.content_generation, 2);
    assert_eq!(result.grammar_generation, generation);
    assert!(result.error.is_none());
    let folding = result
        .folding
        .as_ref()
        .unwrap_or_else(|| panic!("missing folding result"));
    assert!(
        folding
            .regions()
            .iter()
            .any(|region| region.start_line() == 0),
        "expected alpha block folding region"
    );
    let outline = result
        .outline
        .as_ref()
        .unwrap_or_else(|| panic!("missing outline result"));
    assert!(
        outline
            .declarations()
            .iter()
            .any(|declaration| declaration.name() == "alpha")
    );
}

#[test]
fn slow_superseded_job_is_discarded_when_newer_revision_arrives() {
    let grammars = grammar_registry();
    let worker = AnalysisWorker::spawn(Arc::clone(&grammars));
    let generation = grammars.generation();
    let slow_source = large_rust_source(1_800_000);
    worker.submit(job(1, 1, 10, generation, &slow_source, None));
    wait_in_flight(&worker, DocumentId::new(1));
    worker.submit(job(1, 2, 11, generation, "fn fast() {\n}\n", None));
    let results = poll_until(&worker, Duration::from_secs(5), |results| {
        results.iter().any(|result| result.document_revision == 2)
    });
    assert!(
        results.iter().all(|result| result.document_revision != 1),
        "superseded slow revision must never be returned"
    );
    let fast = results
        .iter()
        .find(|result| result.document_revision == 2)
        .unwrap_or_else(|| panic!("missing fast revision"));
    assert_eq!(fast.content_generation, 11);
    assert!(
        fast.outline
            .as_ref()
            .is_some_and(|outline| outline.declarations().iter().any(|d| d.name() == "fast"))
    );
}

#[test]
fn hundred_rapid_submits_keep_pending_bounded_by_document_count() {
    let grammars = grammar_registry();
    let worker = AnalysisWorker::spawn(Arc::clone(&grammars));
    let generation = grammars.generation();
    let due_at = Instant::now() + Duration::from_secs(60);
    for index in 0..100_u64 {
        let document = index % 4 + 1;
        let source = format!("fn doc_{}_{index}() {{\n}}\n", document);
        worker.submit(job(
            document,
            index + 1,
            0,
            generation,
            &source,
            Some(due_at),
        ));
        assert!(
            worker.pending_count() <= 4,
            "pending slots must stay bounded by open documents"
        );
    }
    assert_eq!(worker.pending_count(), 4);
    for document in 1..=4 {
        worker.cancel_document(DocumentId::new(document));
    }
    assert_eq!(worker.pending_count(), 0);
    assert!(!worker.has_work());
}

#[test]
fn cancel_document_drops_in_flight_and_pending_work() {
    let grammars = grammar_registry();
    let worker = AnalysisWorker::spawn(Arc::clone(&grammars));
    let generation = grammars.generation();
    let source = large_rust_source(600_000);
    worker.submit(job(7, 1, 0, generation, &source, None));
    wait_in_flight(&worker, DocumentId::new(7));
    worker.cancel_document(DocumentId::new(7));
    let deadline = Instant::now() + Duration::from_secs(3);
    while worker.has_work_for(DocumentId::new(7)) {
        assert!(Instant::now() < deadline, "cancelled work must drain");
        std::thread::yield_now();
    }
    let poll = worker.poll();
    assert!(
        poll.results.is_empty(),
        "cancelled document must not publish a result"
    );
    assert!(poll.failure.is_none());
}

#[test]
fn shutdown_is_bounded_with_pending_and_in_flight_work() {
    let grammars = grammar_registry();
    let generation = grammars.generation();
    let mut idle = AnalysisWorker::spawn(Arc::clone(&grammars));
    idle.submit(job(
        1,
        1,
        0,
        generation,
        "fn a() {\n}\n",
        Some(Instant::now() + Duration::from_secs(60)),
    ));
    let started = Instant::now();
    idle.shutdown();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "shutdown with future job must return promptly"
    );
    assert!(!idle.is_alive());

    let mut busy = AnalysisWorker::spawn(Arc::clone(&grammars));
    let source = large_rust_source(800_000);
    busy.submit(job(2, 1, 0, generation, &source, None));
    wait_in_flight(&busy, DocumentId::new(2));
    let started = Instant::now();
    busy.shutdown();
    assert!(
        started.elapsed() < Duration::from_millis(1500),
        "shutdown must stay bounded while lexing"
    );
}

#[test]
fn worker_panic_reports_one_failure_and_stops_accepting_work() {
    let grammars = grammar_registry();
    let worker = AnalysisWorker::spawn(Arc::clone(&grammars));
    let generation = grammars.generation();
    let mut panicking = job(9, 1, 0, generation, "fn boom() {\n}\n", None);
    panicking.panic_for_test = true;
    worker.submit(panicking);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut failure = None;
    while Instant::now() < deadline {
        let poll = worker.poll();
        if let Some(detail) = poll.failure {
            failure = Some(detail);
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let failure = failure.unwrap_or_else(|| panic!("worker panic was not reported"));
    assert!(failure.contains("stopped unexpectedly"));
    assert!(
        worker.poll().failure.is_none(),
        "failure must be reported once"
    );
    assert!(worker.is_failed());
    worker.submit(job(9, 2, 0, generation, "fn later() {\n}\n", None));
    assert!(!worker.has_work_for(DocumentId::new(9)));
}

#[test]
fn debounced_submit_replaces_pending_job_and_honors_reset_deadline() {
    let grammars = grammar_registry();
    let worker = AnalysisWorker::spawn(Arc::clone(&grammars));
    let generation = grammars.generation();
    let now = Instant::now();
    worker.submit(job(
        3,
        1,
        0,
        generation,
        "fn old() {\n}\n",
        Some(now + Duration::from_millis(120)),
    ));
    worker.submit(job(
        3,
        2,
        1,
        generation,
        "fn fresh() {\n}\n",
        Some(now + Duration::from_secs(60)),
    ));
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        worker.poll().results.is_empty(),
        "replaced timer must not fire at the old deadline"
    );
    worker.flush_document(DocumentId::new(3));
    let results = poll_until(&worker, Duration::from_secs(3), |results| {
        !results.is_empty()
    });
    assert_eq!(results[0].document_revision, 2);
}

#[test]
fn active_document_is_preferred_over_older_background_work() {
    let grammars = grammar_registry();
    let worker = AnalysisWorker::spawn(Arc::clone(&grammars));
    let generation = grammars.generation();
    let due_at = Instant::now() + Duration::from_millis(80);
    worker.submit(job(1, 1, 0, generation, "fn bg() {\n}\n", Some(due_at)));
    worker.submit(job(2, 1, 0, generation, "fn active() {\n}\n", Some(due_at)));
    worker.set_active_document(Some(DocumentId::new(2)));
    std::thread::sleep(Duration::from_millis(100));
    let result = poll_until(&worker, Duration::from_secs(3), |results| {
        !results.is_empty()
    });
    assert!(
        result
            .iter()
            .any(|result| result.document_id == DocumentId::new(2)),
        "active document result must be published"
    );
}

#[test]
fn cancel_missing_clears_closed_document_slots_only() {
    let grammars = grammar_registry();
    let worker = AnalysisWorker::spawn(Arc::clone(&grammars));
    let generation = grammars.generation();
    let due_at = Instant::now() + Duration::from_secs(60);
    worker.submit(job(1, 1, 0, generation, "fn keep() {\n}\n", Some(due_at)));
    worker.submit(job(2, 1, 0, generation, "fn gone() {\n}\n", Some(due_at)));
    let mut keep = BTreeSet::new();
    keep.insert(DocumentId::new(1));
    worker.cancel_missing(&keep);
    assert_eq!(worker.pending_count(), 1);
    assert!(worker.has_work_for(DocumentId::new(1)));
    assert!(!worker.has_work_for(DocumentId::new(2)));
}

#[test]
#[ignore = "manual 1 MiB / 5 MiB / 10 MiB size measurement probe"]
#[allow(
    clippy::print_stdout,
    reason = "Ignored manual size probe prints its timing and memory table"
)]
fn measure_analysis_sizes() {
    let grammars = grammar_registry();
    let generation = grammars.generation();
    let provider = grammars
        .get("rust")
        .unwrap_or_else(|| panic!("rust grammar missing"));
    let _ = generation;
    for target_mib in [1_usize, 5, 10] {
        let target_bytes = target_mib * 1024 * 1024;
        let source = large_rust_source(target_bytes);
        let snapshot_started = Instant::now();
        let buffer =
            TextBuffer::new(&source).unwrap_or_else(|error| panic!("buffer failed: {error}"));
        let snapshot = buffer.piece_tree_snapshot();
        let snapshot_ms = snapshot_started.elapsed().as_secs_f64() * 1000.0;

        let started = Instant::now();
        let bytes = snapshot
            .read_range(
                kode_buffer::ByteOffset(0),
                kode_buffer::ByteOffset(snapshot.len()),
            )
            .unwrap_or_else(|error| panic!("snapshot read failed: {error}"));
        let text = String::from_utf8(bytes).unwrap_or_else(|error| panic!("utf8 failed: {error}"));
        let tokens = provider
            .tokenize(&text)
            .unwrap_or_else(|error| panic!("tokenize failed: {error}"));
        let folding = kode_editor::FoldingMap::from_tokenized_source(&text, &tokens)
            .unwrap_or_else(|error| panic!("folding failed: {error}"));
        let symbols = kode_editor::LocalSymbolIndex::from_tokens("rust", &text, &tokens)
            .unwrap_or_else(|error| panic!("outline failed: {error}"));
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        let text_bytes = text.len();
        let token_bytes = tokens.capacity() * size_of::<SemanticToken>();
        let fold_bytes = size_of_val(folding.regions());
        let outline_decls = symbols.declarations().len();
        let outline_name_bytes: usize = symbols
            .declarations()
            .iter()
            .map(|declaration| declaration.name().len())
            .sum();
        let outline_bytes = size_of_val(symbols.declarations()) + outline_name_bytes;
        let retained_mib =
            (text_bytes + token_bytes + fold_bytes + outline_bytes) as f64 / (1024.0 * 1024.0);
        println!(
            "{target_mib} MiB: bytes={} snapshot_ms={snapshot_ms:.2} analysis_ms={elapsed_ms:.2} tokens={} folds={} outline={} retained_est={retained_mib:.1} MiB (text={:.1} tokens={:.1} folds={:.1} outline={:.1})",
            source.len(),
            tokens.len(),
            folding.regions().len(),
            outline_decls,
            text_bytes as f64 / (1024.0 * 1024.0),
            token_bytes as f64 / (1024.0 * 1024.0),
            fold_bytes as f64 / (1024.0 * 1024.0),
            outline_bytes as f64 / (1024.0 * 1024.0),
        );
        let _ = provider.language_id();
    }
}
