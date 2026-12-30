// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic regressions for stage-level stale cancellation and large-file debounce coalescing.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kode_buffer::TextBuffer;
use kode_core::services::DocumentId;
use kode_editor::{FoldingMap, GrammarRegistry, LocalSymbolIndex, SyntaxProvider};

use super::job::{AnalysisStage, JobCancellation, process_job_with_stage_hook};
use super::{AnalysisJob, AnalysisResult, AnalysisWorker};
use crate::workbench_app::editor::outline::OutlineIndex;
use crate::workbench_app::editor::{
    ANALYSIS_DEBOUNCE, LARGE_ANALYSIS_DEBOUNCE, LARGE_DOCUMENT_LINE_THRESHOLD,
    analysis_debounce_for_lines, builtin_grammars,
};

fn grammar_registry() -> Arc<GrammarRegistry> {
    builtin_grammars().unwrap_or_else(|error| panic!("builtin grammars failed: {error}"))
}

fn snapshot_job(
    document: u64,
    revision: u64,
    generation: u64,
    text: &str,
    due_at: Option<Instant>,
) -> AnalysisJob {
    let buffer = TextBuffer::new(text).unwrap_or_else(|error| panic!("buffer failed: {error}"));
    AnalysisJob {
        document_id: DocumentId::new(document),
        document_revision: revision,
        content_generation: revision,
        language_id: "rust".to_owned(),
        grammar_generation: generation,
        snapshot: buffer.piece_tree_snapshot(),
        due_at,
        panic_for_test: false,
    }
}

fn large_rust_document(min_lines: u64, final_marker: u64) -> String {
    let mut text = String::new();
    let mut idx = 0_u64;
    let mut lines = 0_u64;
    while lines < min_lines {
        text.push_str(&format!(
            "fn block_{idx}() {{\n    let value = {idx};\n    let _ = value;\n}}\n"
        ));
        idx = idx.saturating_add(1);
        lines = lines.saturating_add(4);
    }
    text.push_str(&format!("fn edit_marker_{final_marker}() {{\n}}\n"));
    text
}

fn poll_until_result(worker: &AnalysisWorker, timeout: Duration) -> Vec<AnalysisResult> {
    let deadline = Instant::now() + timeout;
    let mut results = Vec::new();
    loop {
        let poll = worker.poll();
        assert!(
            poll.failure.is_none(),
            "unexpected failure: {:?}",
            poll.failure
        );
        results.extend(poll.results);
        if !results.is_empty() {
            return results;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for analysis result"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn adaptive_debounce_widens_only_at_large_document_threshold() {
    assert_eq!(analysis_debounce_for_lines(0), ANALYSIS_DEBOUNCE);
    assert_eq!(analysis_debounce_for_lines(1), ANALYSIS_DEBOUNCE);
    assert_eq!(
        analysis_debounce_for_lines(LARGE_DOCUMENT_LINE_THRESHOLD - 1),
        ANALYSIS_DEBOUNCE
    );
    assert_eq!(
        analysis_debounce_for_lines(LARGE_DOCUMENT_LINE_THRESHOLD),
        LARGE_ANALYSIS_DEBOUNCE
    );
    assert_eq!(analysis_debounce_for_lines(20_000), LARGE_ANALYSIS_DEBOUNCE);
    assert!(LARGE_ANALYSIS_DEBOUNCE < Duration::from_millis(250));
}

#[test]
fn generation_supersede_cancels_at_every_stage_boundary() {
    let grammars = grammar_registry();
    let generation = grammars.generation();
    let source = "fn alpha() {\n    let x = 1;\n}\n";
    let job = snapshot_job(11, 1, generation, source, None);
    let stop = AtomicBool::new(false);

    let stages = [
        AnalysisStage::Tokenize,
        AnalysisStage::Folding,
        AnalysisStage::Symbols,
        AnalysisStage::Publish,
    ];
    for (index, target) in stages.iter().copied().enumerate() {
        let latest = Arc::new(AtomicU64::new(1));
        let cancel = JobCancellation {
            cancel: Arc::new(AtomicBool::new(false)),
            latest_generation: Arc::clone(&latest),
            generation: 1,
        };
        let seen = Mutex::new(Vec::new());
        let hook = |stage: AnalysisStage| {
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(stage);
            if stage == target {
                latest.fetch_add(1, Ordering::AcqRel);
            }
        };
        let output = process_job_with_stage_hook(&job, &grammars, &cancel, &stop, Some(&hook));
        assert!(
            output.is_none(),
            "superseding at {target:?} must abort without publishing"
        );
        let visited = seen
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(
            visited.as_slice(),
            &stages[..=index],
            "later stages must be skipped after superseding at {target:?}"
        );
    }

    let latest = Arc::new(AtomicU64::new(7));
    let active = JobCancellation {
        cancel: Arc::new(AtomicBool::new(false)),
        latest_generation: latest,
        generation: 7,
    };
    let seen = Mutex::new(Vec::new());
    let hook = |stage: AnalysisStage| {
        seen.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(stage);
    };
    let output = process_job_with_stage_hook(&job, &grammars, &active, &stop, Some(&hook));
    assert!(output.is_some(), "matching generation must publish cleanly");
    assert_eq!(
        seen.into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_slice(),
        &stages
    );
}

#[test]
fn rapid_burst_of_20_edits_on_large_doc_coalesces_to_single_final_pass() {
    let grammars = grammar_registry();
    let generation = grammars.generation();
    let mut worker = AnalysisWorker::spawn(Arc::clone(&grammars));
    let mut final_source = String::new();

    for edit in 1..=20_u64 {
        let source = large_rust_document(5_200, edit);
        let buffer =
            TextBuffer::new(&source).unwrap_or_else(|error| panic!("buffer failed: {error}"));
        let line_count = buffer.line_count();
        assert!(line_count >= LARGE_DOCUMENT_LINE_THRESHOLD);
        let debounce = analysis_debounce_for_lines(line_count);
        assert_eq!(debounce, LARGE_ANALYSIS_DEBOUNCE);
        worker.submit(AnalysisJob {
            document_id: DocumentId::new(42),
            document_revision: edit,
            content_generation: edit,
            language_id: "rust".to_owned(),
            grammar_generation: generation,
            snapshot: buffer.piece_tree_snapshot(),
            due_at: Some(Instant::now() + debounce),
            panic_for_test: false,
        });
        if edit == 20 {
            final_source = source;
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    assert_eq!(
        worker.started_passes_for_test(),
        0,
        "large-doc debounce must hold all 20 edits before starting analysis"
    );

    let results = poll_until_result(&worker, Duration::from_secs(5));
    assert_eq!(results.len(), 1);
    assert_eq!(worker.started_passes_for_test(), 1);
    assert_eq!(worker.published_passes_for_test(), 1);
    let result = &results[0];
    assert_eq!(result.document_revision, 20);
    assert_eq!(result.content_generation, 20);

    let provider = grammars
        .get("rust")
        .unwrap_or_else(|| panic!("rust grammar missing"));
    let tokens = provider
        .tokenize(&final_source)
        .unwrap_or_else(|error| panic!("tokenize failed: {error}"));
    let expected_folding = FoldingMap::from_tokenized_source(&final_source, &tokens)
        .unwrap_or_else(|error| panic!("folding failed: {error}"));
    let expected_symbols = LocalSymbolIndex::from_tokens("rust", &final_source, &tokens)
        .unwrap_or_else(|error| panic!("symbols failed: {error}"));
    let expected_outline = OutlineIndex::from_local(&expected_symbols);

    assert_eq!(result.folding.as_ref(), Some(&expected_folding));
    assert_eq!(result.outline.as_ref(), Some(&expected_outline));
    worker.shutdown();
}

#[test]
fn retired_generation_stays_invalid_across_close_reopen_and_stays_bounded() {
    let grammars = grammar_registry();
    let generation = grammars.generation();
    let mut worker = AnalysisWorker::spawn(Arc::clone(&grammars));
    let due_at = Instant::now() + Duration::from_secs(60);

    for id in 1..=10_u64 {
        worker.submit(snapshot_job(
            id,
            1,
            generation,
            "fn keep() {}\n",
            Some(due_at),
        ));
    }
    assert_eq!(worker.latest_generations_len_for_test(), 10);

    let old_counter = {
        let state = super::engine::lock_state(&worker.shared.state);
        state
            .latest_generations
            .get(&DocumentId::new(1))
            .cloned()
            .unwrap_or_else(|| panic!("missing generation counter"))
    };
    let old_gen = old_counter.load(Ordering::Acquire);
    let old_job_cancel = JobCancellation {
        cancel: Arc::new(AtomicBool::new(false)),
        latest_generation: old_counter,
        generation: old_gen,
    };

    for id in 1..=5_u64 {
        worker.cancel_document(DocumentId::new(id));
    }
    assert_eq!(worker.latest_generations_len_for_test(), 5);
    assert!(old_job_cancel.is_superseded(&AtomicBool::new(false)));

    let mut keep = BTreeSet::new();
    keep.insert(DocumentId::new(6));
    keep.insert(DocumentId::new(7));
    worker.cancel_missing(&keep);
    assert_eq!(worker.latest_generations_len_for_test(), 2);

    worker.submit(snapshot_job(1, 2, generation, "fn reopened() {}\n", None));
    assert!(
        old_job_cancel.is_superseded(&AtomicBool::new(false)),
        "old generation from closed doc must stay invalidated after id reuse"
    );
    let results = poll_until_result(&worker, Duration::from_secs(3));
    assert_eq!(results[0].document_id, DocumentId::new(1));
    assert_eq!(results[0].document_revision, 2);

    worker.shutdown();
    assert_eq!(worker.latest_generations_len_for_test(), 0);
}
