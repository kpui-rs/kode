// @author kongweiguang

//! Resumable fragment processing and structured cache convergence checks.

use super::super::stream::{cap_spans, shift_spans_for_edit, stable_fragment_len, utf8_prefix_len};
use super::job::{LexJob, PendingLine};
use super::{
    Checkpoint, HighlightCache, SyntaxCancellation, SyntaxEdit, SyntaxProgress, SyntaxWorkBudget,
    hash_bytes,
};
use crate::{
    HighlightSpan, LexerState, LineHighlight, MAX_LEX_LINES_PER_STEP, MAX_LINE_SLICE_BYTES,
    SyntaxBackend, SyntaxError, SyntaxSource,
};
use kode_buffer::{ByteOffset, DocumentRevision};
use std::mem::size_of;
use std::ops::Range;
use std::time::Instant;

enum SliceOutcome {
    BudgetReached,
    Completed,
    Converged(u64),
    Aborted,
}

struct SliceAccounting {
    budget: SyntaxWorkBudget,
    started: Instant,
    progress: SyntaxProgress,
    processed_bytes: usize,
    output_bytes: usize,
}

impl HighlightCache {
    /// Starts a cancellable job and rewinds to the nearest retained entry-state checkpoint.
    pub fn schedule_edit_with_cancellation(
        &mut self,
        revision: DocumentRevision,
        first_line: u64,
        end_line: u64,
        cancellation: SyntaxCancellation,
    ) {
        let start = self
            .checkpoints
            .before_or_at(first_line)
            .map_or(first_line, |checkpoint| checkpoint.line);
        self.job = Some(LexJob {
            revision,
            next_line: start,
            edited_end: end_line.max(first_line.saturating_add(1)),
            syntax_generation: self.syntax_generation,
            line_map_splice_completed: true,
            pending_line: None,
            cancellation,
        });
        self.metrics.convergence_line = None;
        self.metrics.last_slice_cancelled = false;
    }

    /// Tokenizes a resumable slice with the default 2,048-line, 256-KiB, and ~2-ms limits.
    pub fn step(
        &mut self,
        source: &(impl SyntaxSource + ?Sized),
        backend: &dyn SyntaxBackend,
        current_revision: DocumentRevision,
        line_budget: usize,
    ) -> Result<SyntaxProgress, SyntaxError> {
        let defaults = SyntaxWorkBudget::default();
        self.step_with_budget(
            source,
            backend,
            current_revision,
            SyntaxWorkBudget::new(
                line_budget.min(MAX_LEX_LINES_PER_STEP),
                defaults.max_bytes(),
                defaults.max_output_bytes(),
                defaults.time_limit(),
            ),
        )
    }

    /// Processes complete lines or fragments until one explicit slice budget is reached.
    pub fn step_with_budget(
        &mut self,
        source: &(impl SyntaxSource + ?Sized),
        backend: &dyn SyntaxBackend,
        current_revision: DocumentRevision,
        budget: SyntaxWorkBudget,
    ) -> Result<SyntaxProgress, SyntaxError> {
        let Some(mut job) = self.job.take() else {
            return Ok(SyntaxProgress {
                completed: true,
                ..SyntaxProgress::default()
            });
        };
        if self.job_is_stale(&job, source, current_revision) || job.cancellation.is_cancelled() {
            self.metrics.last_slice_cancelled = job.cancellation.is_cancelled();
            self.metrics.last_slice_bytes = 0;
            self.metrics.last_slice_output_bytes = 0;
            return Ok(SyntaxProgress {
                completed: true,
                aborted_stale: true,
                ..SyntaxProgress::default()
            });
        }
        let mut slice = SliceAccounting {
            budget,
            started: Instant::now(),
            progress: SyntaxProgress::default(),
            processed_bytes: 0,
            output_bytes: 0,
        };
        let outcome =
            self.process_job_slice(&mut job, source, backend, current_revision, &mut slice)?;
        self.metrics.last_slice_bytes = slice.processed_bytes;
        self.metrics.last_slice_output_bytes = slice.output_bytes;
        let keep_job = match outcome {
            SliceOutcome::BudgetReached => true,
            SliceOutcome::Completed => {
                slice.progress.completed = true;
                self.revision = Some(current_revision);
                false
            }
            SliceOutcome::Converged(line) => {
                slice.progress.completed = true;
                slice.progress.converged = true;
                self.metrics.convergence_line = Some(line);
                self.revision = Some(current_revision);
                false
            }
            SliceOutcome::Aborted => {
                self.metrics.last_slice_cancelled = job.cancellation.is_cancelled();
                return Ok(SyntaxProgress {
                    completed: true,
                    aborted_stale: true,
                    ..SyntaxProgress::default()
                });
            }
        };
        if keep_job && (source.revision() != current_revision || job.cancellation.is_cancelled()) {
            self.metrics.last_slice_cancelled = job.cancellation.is_cancelled();
            return Ok(SyntaxProgress {
                completed: true,
                aborted_stale: true,
                ..SyntaxProgress::default()
            });
        }
        if keep_job {
            self.job = Some(job);
        }
        self.assert_budget();
        Ok(slice.progress)
    }

    /// Runs one bounded worker slice and reports whether its job completed, converged, or must resume.
    fn process_job_slice(
        &mut self,
        job: &mut LexJob,
        source: &(impl SyntaxSource + ?Sized),
        backend: &dyn SyntaxBackend,
        current_revision: DocumentRevision,
        slice: &mut SliceAccounting,
    ) -> Result<SliceOutcome, SyntaxError> {
        while slice.progress.processed_lines < slice.budget.max_lines()
            && slice.processed_bytes < slice.budget.max_bytes()
            && slice.output_bytes < slice.budget.max_output_bytes()
            && slice.started.elapsed() < slice.budget.time_limit()
        {
            if job.cancellation.is_cancelled() || self.job_is_stale(job, source, current_revision) {
                return Ok(SliceOutcome::Aborted);
            }
            if job.next_line >= source.line_count() {
                return Ok(SliceOutcome::Completed);
            }
            if job.pending_line.is_none() {
                let line = job.next_line;
                let (line_base, line_end) = source.line_range(line)?;
                let state_in = self.state_before_line(line);
                job.pending_line = Some(PendingLine::new(line_base, line_end, state_in));
            }
            if job
                .pending_line
                .as_ref()
                .is_some_and(|pending| pending.cursor == pending.line_end)
            {
                if let Some(outcome) =
                    self.finish_pending_line(job, source, current_revision, &mut slice.progress)?
                {
                    return Ok(outcome);
                }
                continue;
            }
            let Some(pending) = job.pending_line.as_mut() else {
                continue;
            };
            if !lex_pending_fragment(pending, source, backend, current_revision, slice)? {
                break;
            }
        }
        if source.revision() != current_revision || job.cancellation.is_cancelled() {
            return Ok(SliceOutcome::Aborted);
        }
        if job.next_line >= source.line_count() && job.pending_line.is_none() {
            Ok(SliceOutcome::Completed)
        } else {
            Ok(SliceOutcome::BudgetReached)
        }
    }

    /// Publishes one completed line and checks whether its cached successor proves convergence.
    fn finish_pending_line(
        &mut self,
        job: &mut LexJob,
        source: &(impl SyntaxSource + ?Sized),
        current_revision: DocumentRevision,
        progress: &mut SyntaxProgress,
    ) -> Result<Option<SliceOutcome>, SyntaxError> {
        let Some(pending) = job.pending_line.take() else {
            return Ok(None);
        };
        let cached = pending.finish(current_revision, job.syntax_generation);
        let line = job.next_line;
        let prior_checkpoint = self.checkpoints.get(line);
        if !self.publish_line(line, cached, current_revision, job, source) {
            return Ok(Some(SliceOutcome::Aborted));
        }
        progress.processed_lines += 1;
        job.next_line = job.next_line.saturating_add(1);
        self.metrics.total_relexed_lines = self.metrics.total_relexed_lines.saturating_add(1);
        self.metrics.last_line_fragments = self
            .visible
            .get(line)
            .or_else(|| self.recent.get(line))
            .map_or(0, |item| item.segments.len());
        if self.try_converge(source, job, line, current_revision, prior_checkpoint)? {
            return Ok(Some(SliceOutcome::Converged(line)));
        }
        if job.next_line >= source.line_count() {
            return Ok(Some(SliceOutcome::Completed));
        }
        Ok(None)
    }

    /// Tokenizes one bounded line window without mutating the sparse cache.
    pub fn lex_window(
        source: &(impl SyntaxSource + ?Sized),
        backend: &dyn SyntaxBackend,
        line: u64,
        slice_offset: u64,
        requested_bytes: u64,
        state_in: LexerState,
    ) -> Result<LineHighlight, SyntaxError> {
        let (line_start, line_end) = source.line_range(line)?;
        let start = line_start
            .checked_add(slice_offset)
            .ok_or(SyntaxError::OffsetOverflow)?;
        if start > line_end {
            return Err(SyntaxError::LineOutOfBounds(line));
        }
        let end = ByteOffset(
            start
                .0
                .saturating_add(requested_bytes.min(MAX_LINE_SLICE_BYTES))
                .min(line_end.0),
        );
        let bytes = source.read_range(start, end)?;
        let text = String::from_utf8(bytes).map_err(|_| SyntaxError::InvalidUtf8(start))?;
        let final_fragment = end == line_end;
        let mut spans = Vec::new();
        let state_out = backend.tokenize_fragment(&text, state_in, &mut spans, final_fragment);
        cap_spans(&mut spans, text.len());
        Ok(LineHighlight {
            line_base: start,
            revision: source.revision(),
            state_in,
            state_out,
            spans,
        })
    }

    pub(super) fn adjust_fast_path(
        &mut self,
        edit: &SyntaxEdit,
        visible_lines: Range<u64>,
        revision: DocumentRevision,
        delta: i64,
    ) {
        let start = usize::try_from(visible_lines.start).unwrap_or(usize::MAX);
        let end = usize::try_from(visible_lines.end).unwrap_or(usize::MAX);
        for pool in [&mut self.visible, &mut self.recent] {
            let lines = pool.line_numbers().collect::<Vec<_>>();
            for line_number in lines {
                let is_visible =
                    usize::try_from(line_number).is_ok_and(|index| (start..end).contains(&index));
                if let Some(line) = pool.get_mut(line_number) {
                    if line_number > edit.line {
                        line.shift_base(delta);
                        line.stamp_revision(revision);
                    } else if line_number < edit.line {
                        line.stamp_revision(revision);
                    } else {
                        shift_spans_for_edit(
                            &mut line.segments,
                            edit.start_byte,
                            edit.end_byte,
                            edit.inserted_bytes,
                        );
                        line.source_len = line
                            .source_len
                            .saturating_add(u64::from(edit.inserted_bytes))
                            .saturating_sub(u64::from(
                                edit.end_byte.saturating_sub(edit.start_byte),
                            ));
                        line.source_hash = 0;
                        if is_visible {
                            line.stamp_revision(revision);
                        }
                    }
                }
                if line_number == edit.line {
                    pool.refresh_line_bytes(line_number);
                }
            }
        }
        self.revision = Some(revision);
    }

    /// Reuses a validated pre-publish checkpoint so publishing cannot erase its lookahead proof.
    pub(super) fn try_converge(
        &mut self,
        source: &(impl SyntaxSource + ?Sized),
        job: &LexJob,
        line: u64,
        revision: DocumentRevision,
        prior_checkpoint: Option<Checkpoint>,
    ) -> Result<bool, SyntaxError> {
        if line < job.edited_end || !job.line_map_splice_completed {
            return Ok(false);
        }
        let Some(checkpoint) = prior_checkpoint else {
            return Ok(false);
        };
        let Some(current) = self.visible.get(line).or_else(|| self.recent.get(line)) else {
            return Ok(false);
        };
        let current_base = current
            .segments
            .first()
            .map_or(ByteOffset::ZERO, |s| s.line_base);
        if checkpoint.syntax_generation != job.syntax_generation
            || checkpoint.revision.raw() > revision.raw()
            || checkpoint.line_base != current_base
            || checkpoint.source_len != current.source_len
            || checkpoint.source_hash != current.source_hash
            || checkpoint.state_in != current.state_in
            || checkpoint.state_out != current.state_out
            || !checkpoint.lookahead_valid
        {
            return Ok(false);
        }
        let next_line = line.saturating_add(1);
        if next_line >= source.line_count() {
            return Ok(false);
        }
        let (lookahead_base, lookahead_end) = source.line_range(next_line)?;
        let lookahead_len = lookahead_end.0.saturating_sub(lookahead_base.0);
        if checkpoint.lookahead_base != lookahead_base
            || checkpoint.lookahead_len != lookahead_len
            || checkpoint.lookahead_state_in != current.state_out
        {
            return Ok(false);
        }
        if let Some(next) = self
            .visible
            .get(next_line)
            .or_else(|| self.recent.get(next_line))
            && (next.source_hash != checkpoint.lookahead_hash
                || next.source_len != checkpoint.lookahead_len
                || next.state_in != checkpoint.lookahead_state_in)
        {
            return Ok(false);
        }
        self.checkpoints.set_lookahead_record(
            line,
            checkpoint.lookahead_base,
            checkpoint.lookahead_len,
            checkpoint.lookahead_hash,
            checkpoint.lookahead_state_in,
        );
        self.visible.stamp_from(next_line, revision);
        self.recent.stamp_from(next_line, revision);
        self.checkpoints.stamp_from(next_line, revision);
        Ok(true)
    }
}

/// Tokenizes one UTF-8 fragment and advances the pending line within the remaining slice budgets.
fn lex_pending_fragment(
    pending: &mut PendingLine,
    source: &(impl SyntaxSource + ?Sized),
    backend: &dyn SyntaxBackend,
    revision: DocumentRevision,
    slice: &mut SliceAccounting,
) -> Result<bool, SyntaxError> {
    let remaining =
        usize::try_from(pending.line_end.0.saturating_sub(pending.cursor.0)).unwrap_or(usize::MAX);
    let byte_allowance = slice
        .budget
        .max_bytes()
        .saturating_sub(slice.processed_bytes);
    let remaining_output = slice
        .budget
        .max_output_bytes()
        .saturating_sub(slice.output_bytes);
    let fragment_limit = (remaining_output / size_of::<HighlightSpan>()).clamp(1, 8 * 1024);
    let fragment_request = if remaining <= fragment_limit {
        remaining
    } else {
        fragment_limit.saturating_add(260)
    };
    let requested = remaining
        .min(MAX_LINE_SLICE_BYTES as usize)
        .min(fragment_request)
        .min(byte_allowance);
    if requested == 0 {
        return Ok(false);
    }
    let request_end = ByteOffset(pending.cursor.0.saturating_add(requested as u64));
    let bytes = source.read_range(pending.cursor, request_end)?;
    if bytes.is_empty() {
        return Err(SyntaxError::EmptySourceRead(pending.cursor));
    }
    slice.processed_bytes = slice.processed_bytes.saturating_add(bytes.len());
    let valid_len = utf8_prefix_len(&bytes, pending.cursor)?;
    let final_read = pending.cursor.0.saturating_add(valid_len as u64) >= pending.line_end.0;
    let fragment_len = stable_fragment_len(&bytes[..valid_len], final_read)?;
    if fragment_len == 0 {
        return Ok(false);
    }
    let fragment = std::str::from_utf8(&bytes[..fragment_len])
        .map_err(|_| SyntaxError::InvalidUtf8(pending.cursor))?;
    pending.source_hash = hash_bytes(pending.source_hash, fragment.as_bytes());
    let fragment_base = pending.cursor;
    let fragment_end = ByteOffset(fragment_base.0.saturating_add(fragment_len as u64));
    let is_final = fragment_end == pending.line_end;
    let mut spans = Vec::new();
    let next_state = backend.tokenize_fragment(fragment, pending.state, &mut spans, is_final);
    cap_spans(&mut spans, fragment.len());
    let spans_output = spans.len().saturating_mul(size_of::<HighlightSpan>());
    if spans_output > remaining_output {
        return Err(SyntaxError::OutputBudgetExceeded);
    }
    slice.output_bytes = slice.output_bytes.saturating_add(spans_output);
    pending.segments.push(LineHighlight {
        line_base: fragment_base,
        revision,
        state_in: pending.state,
        state_out: next_state,
        spans,
    });
    pending.state = next_state;
    pending.cursor = fragment_end;
    Ok(true)
}
