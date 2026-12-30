// @author kongweiguang
#![deny(unsafe_code)]

//! Job execution pipeline and lock-free generation cancellation for the analysis worker.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use kode_buffer::ByteOffset;
use kode_editor::{FoldingMap, GrammarRegistry, LocalSymbolIndex, SyntaxProvider};

use super::{AnalysisJob, AnalysisResult};
use crate::workbench_app::editor::{MAX_ANALYSIS_SNAPSHOT_BYTES, outline::OutlineIndex};
use crate::workbench_app::syntax::highlight::{
    HighlightChunk, MAX_SYNTAX_DOCUMENT_BYTES, SyntaxHighlightJob,
};
use crate::workbench_app::syntax::treesitter::TreeSitterWorker;

/// Lock-free cancellation token combining per-job flag with a shared per-document generation.
#[derive(Clone, Debug)]
pub(super) struct JobCancellation {
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) latest_generation: Arc<AtomicU64>,
    pub(super) generation: u64,
}

impl JobCancellation {
    /// Marks this job cancelled immediately via its per-job flag.
    pub(super) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    /// Returns true if stopping, explicitly cancelled, or superseded by a newer generation.
    pub(super) fn is_superseded(&self, stop: &AtomicBool) -> bool {
        stop.load(Ordering::Acquire)
            || self.cancel.load(Ordering::Acquire)
            || self.latest_generation.load(Ordering::Acquire) != self.generation
    }
}

/// Stage boundaries checked for stale-generation cancellation during full analysis.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AnalysisStage {
    Tokenize,
    Folding,
    Symbols,
    Publish,
}

#[cfg(test)]
pub(super) type StageHook<'a> = &'a (dyn Fn(AnalysisStage) + Sync);

/// Decodes a syntax snapshot and hands it to the worker-owned Tree-sitter registry.
pub(super) fn process_syntax_job(
    job: &SyntaxHighlightJob,
    syntax: &mut TreeSitterWorker,
    cancel: &AtomicBool,
    stop: &AtomicBool,
) -> Option<Vec<HighlightChunk>> {
    if is_cancelled(cancel, stop) {
        return None;
    }
    if job.snapshot.len() > MAX_SYNTAX_DOCUMENT_BYTES {
        return Some(fallback_job_chunks(job));
    }
    let bytes = match job
        .snapshot
        .read_range(ByteOffset(0), ByteOffset(job.snapshot.len()))
    {
        Ok(bytes) => bytes,
        Err(_) => return Some(fallback_job_chunks(job)),
    };
    if is_cancelled(cancel, stop) {
        return None;
    }
    let source = match String::from_utf8(bytes) {
        Ok(source) => source,
        Err(_) => return Some(fallback_job_chunks(job)),
    };
    let chunks = syntax.process(job, &source, cancel);
    if is_cancelled(cancel, stop) {
        return None;
    }
    Some(chunks)
}

fn fallback_job_chunks(job: &SyntaxHighlightJob) -> Vec<HighlightChunk> {
    job.ranges
        .iter()
        .map(|range| {
            HighlightChunk::fallback(
                job.document_id,
                job.revision,
                range.start_line,
                range.end_line,
            )
        })
        .collect()
}

/// Converts one immutable snapshot with a shared lex pass and stage-level cancellation checks.
pub(super) fn process_job(
    job: &AnalysisJob,
    grammars: &GrammarRegistry,
    cancellation: &JobCancellation,
    stop: &AtomicBool,
) -> Option<AnalysisResult> {
    process_job_inner(
        job,
        grammars,
        cancellation,
        stop,
        #[cfg(test)]
        None,
    )
}

/// Runs `process_job` with a test hook fired before each stage cancellation check.
#[cfg(test)]
pub(super) fn process_job_with_stage_hook(
    job: &AnalysisJob,
    grammars: &GrammarRegistry,
    cancellation: &JobCancellation,
    stop: &AtomicBool,
    stage_hook: Option<StageHook<'_>>,
) -> Option<AnalysisResult> {
    process_job_inner(job, grammars, cancellation, stop, stage_hook)
}

fn process_job_inner(
    job: &AnalysisJob,
    grammars: &GrammarRegistry,
    cancellation: &JobCancellation,
    stop: &AtomicBool,
    #[cfg(test)] stage_hook: Option<StageHook<'_>>,
) -> Option<AnalysisResult> {
    if cancellation.is_superseded(stop) {
        return None;
    }
    #[cfg(test)]
    if job.panic_for_test {
        panic!("injected analysis worker panic");
    }
    if job.snapshot.len() > MAX_ANALYSIS_SNAPSHOT_BYTES {
        return Some(AnalysisResult::empty(job));
    }
    let decoded = match read_snapshot_text(job, cancellation, stop) {
        Ok(Some(decoded)) => decoded,
        Ok(None) => return None,
        Err(error) => return Some(AnalysisResult::error(job, error)),
    };
    #[cfg(test)]
    let source: Arc<str> = Arc::from(decoded);
    #[cfg(test)]
    let text: &str = &source;
    #[cfg(not(test))]
    let text: &str = &decoded;
    let Some(provider) = grammars.get(&job.language_id) else {
        return Some(AnalysisResult::error(
            job,
            format!("analysis grammar '{}' is not installed", job.language_id),
        ));
    };
    let result = run_analysis_stages(
        job,
        provider.as_ref(),
        text,
        cancellation,
        stop,
        #[cfg(test)]
        stage_hook,
    )?;
    #[cfg(test)]
    let mut result = result;
    #[cfg(test)]
    {
        result.source_text = Some(Arc::clone(&source));
    }
    Some(result)
}

/// Runs tokenize, folding, symbol indexing, and outline construction with stage cancellation.
fn run_analysis_stages(
    job: &AnalysisJob,
    provider: &dyn SyntaxProvider,
    text: &str,
    cancellation: &JobCancellation,
    stop: &AtomicBool,
    #[cfg(test)] stage_hook: Option<StageHook<'_>>,
) -> Option<AnalysisResult> {
    let superseded = |#[cfg(test)] stage: AnalysisStage| {
        #[cfg(test)]
        if let Some(hook) = stage_hook {
            hook(stage);
        }
        cancellation.is_superseded(stop)
    };
    if superseded(
        #[cfg(test)]
        AnalysisStage::Tokenize,
    ) {
        return None;
    }
    let tokens = match provider.tokenize(text) {
        Ok(tokens) => tokens,
        Err(error) => {
            return (!cancellation.is_superseded(stop)).then(|| {
                AnalysisResult::error(job, format!("analysis tokenization failed: {error}"))
            });
        }
    };
    if superseded(
        #[cfg(test)]
        AnalysisStage::Folding,
    ) {
        return None;
    }
    let folding = match FoldingMap::from_tokenized_source(text, &tokens) {
        Ok(folding) => folding,
        Err(error) => {
            return (!cancellation.is_superseded(stop)).then(|| {
                AnalysisResult::error(job, format!("analysis folding/outline failed: {error}"))
            });
        }
    };
    if superseded(
        #[cfg(test)]
        AnalysisStage::Symbols,
    ) {
        return None;
    }
    let symbols = match LocalSymbolIndex::from_tokens(provider.language_id(), text, &tokens) {
        Ok(symbols) => symbols,
        Err(error) => {
            return (!cancellation.is_superseded(stop)).then(|| {
                AnalysisResult::error(job, format!("analysis folding/outline failed: {error}"))
            });
        }
    };
    if superseded(
        #[cfg(test)]
        AnalysisStage::Publish,
    ) {
        return None;
    }
    Some(AnalysisResult::success(
        job,
        folding,
        OutlineIndex::from_local(&symbols),
    ))
}

/// Reads and decodes one immutable snapshot, returning `None` when a newer job superseded it.
fn read_snapshot_text(
    job: &AnalysisJob,
    cancellation: &JobCancellation,
    stop: &AtomicBool,
) -> Result<Option<String>, String> {
    let bytes = job
        .snapshot
        .read_range(ByteOffset(0), ByteOffset(job.snapshot.len()))
        .map_err(|error| format!("analysis snapshot read failed: {error}"))?;
    if cancellation.is_superseded(stop) {
        return Ok(None);
    }
    let decoded = String::from_utf8(bytes)
        .map_err(|error| format!("analysis snapshot utf8 failed: {error}"))?;
    if cancellation.is_superseded(stop) {
        return Ok(None);
    }
    Ok(Some(decoded))
}

/// Checks both the superseded-job token and the worker-wide stop flag between long phases.
fn is_cancelled(cancel: &AtomicBool, stop: &AtomicBool) -> bool {
    cancel.load(Ordering::Acquire) || stop.load(Ordering::Acquire)
}
