// @author kongweiguang
#![deny(unsafe_code)]

//! KODEJ03 transactional write-ahead log with crash-safe streaming recovery.

mod budget;
mod cache;
mod checkpoint;
mod commit;
mod crc32c;
mod delta;
mod frame;
mod gate;
mod intent;
#[cfg(test)]
mod legacy;
mod paths;
mod recovery;
mod replay;
mod resync;
mod rotate;
mod scan;
mod status;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::DocumentRevision;
use crate::Edit;
use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::piece_table::PieceTable;

#[cfg(test)]
pub(crate) use self::budget::MAX_TRANSACTION_EDITS;
pub(crate) use self::budget::validate_transaction_edits;
pub(crate) use self::cache::AppendCache;
#[cfg(test)]
pub(crate) use self::cache::fail_next_cache_build;
use self::cache::{cache_after_append, committed_payload_matches, finish_compaction};
pub(crate) use self::commit::checkpoint_phase;
use self::commit::{create_journal, post_commit_error, write_prepared};
#[cfg(test)]
pub(crate) use self::gate::production_scan_count;
pub(crate) use self::gate::{
    generation_has_discard, is_incomplete_header, recovery_error, scan_file, scan_file_any,
};
pub(crate) use self::intent::{append_discard_intent_file_with_source, append_save_intent_file};
#[cfg(test)]
#[allow(
    unused_imports,
    reason = "Legacy journal test API is retained for compatibility."
)]
pub(crate) use self::legacy::{
    append_wal, append_wal_file_with, append_wal_with, load_wal, load_wal_file,
};
pub(crate) use self::paths::{
    journal_has_records, journal_needs_recovery, journal_path, path_exists,
};
pub(crate) use self::recovery::ensure_compatible_journal;

/// Atomically publishes a complete initial checkpoint without an intermediate empty transaction.
pub(crate) fn write_initial_checkpoint(
    journal: &Path,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    table: &PieceTable,
) -> io::Result<()> {
    checkpoint::write_checkpoint_table(
        journal,
        source,
        revision,
        table,
        &checkpoint::replace_journal,
    )
}
pub(crate) use self::recovery::{
    append_save_intent, clear_wal, replay_wal_file_filtered, rewrite_checkpoint_table_for_save,
};
#[cfg(test)]
pub(crate) use self::recovery::{rewrite_checkpoint_for_save, rewrite_checkpoint_for_save_with};
pub(crate) use self::replay::ReplayOutcome;
pub(crate) use self::rotate::rotate_generation;
pub(crate) use self::scan::{ScanOutcome, ScanReport};
pub(crate) use self::status::JournalStatus;

pub(crate) const COMPACTION_THRESHOLD_BYTES: u64 = 32 * 1024 * 1024;

/// Compaction and publication seams used by deterministic append tests.
pub(crate) struct AppendHooks<'a> {
    pub(crate) compaction_threshold_bytes: u64,
    pub(crate) replace: checkpoint::ReplaceFn<'a>,
}

struct AppendContext<'a> {
    journal: &'a Path,
    source: Option<FileFingerprint>,
    base_revision: Option<DocumentRevision>,
    revision: DocumentRevision,
    edits: &'a [Edit],
    current: &'a PieceTable,
    hooks: AppendHooks<'a>,
    strict_checkpoint: bool,
    sync_failure: u8,
}

/// Publication phase reached before a checkpoint durability failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckpointPhase {
    /// The old checkpoint is still authoritative.
    BeforeReplace,
    /// Replacement occurred but its directory entry is not confirmed durable.
    AfterReplaceBeforeDirSync,
    /// Replacement is durable but backup retirement failed.
    BackupCleanup,
}

/// Indicates that the delta is durable but its optional compaction checkpoint failed.
#[derive(Debug)]
pub(crate) struct CheckpointDegradedError {
    phase: CheckpointPhase,
}

impl CheckpointDegradedError {
    pub(crate) const fn new(phase: CheckpointPhase) -> Self {
        Self { phase }
    }

    pub(crate) const fn phase(&self) -> CheckpointPhase {
        self.phase
    }
}

impl std::fmt::Display for CheckpointDegradedError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "checkpoint compaction failed during {:?}",
            self.phase
        )
    }
}

impl std::error::Error for CheckpointDegradedError {}

#[derive(Clone, Copy)]
struct AppendBasis {
    base_revision: Option<DocumentRevision>,
    strict_checkpoint: bool,
}

struct PreparedAppend {
    offset: u64,
    next_seq: u64,
    next_group: u64,
    truncate: bool,
    already_committed: bool,
    report: ScanReport,
}

/// Appends to an exact generation with its manifest baseline revision.
#[allow(
    clippy::too_many_arguments,
    reason = "The production append keeps revision, payload, cache, and fault controls explicit."
)]
pub(crate) fn append_wal_file_at_baseline(
    journal: &Path,
    source: Option<FileFingerprint>,
    base_revision: DocumentRevision,
    revision: DocumentRevision,
    edits: &[Edit],
    current: &PieceTable,
    cache: &mut Option<AppendCache>,
    sync_failure: u8,
    compaction_threshold_bytes: u64,
) -> io::Result<PathBuf> {
    append_wal_file_with_base_and_cache(
        journal.to_path_buf(),
        source,
        AppendBasis {
            base_revision: Some(base_revision),
            strict_checkpoint: true,
        },
        revision,
        edits,
        current,
        AppendHooks {
            compaction_threshold_bytes,
            replace: &checkpoint::replace_journal,
        },
        cache,
        sync_failure,
    )
}

#[cfg(test)]
fn append_wal_file_with_base(
    journal: PathBuf,
    source: Option<FileFingerprint>,
    basis: AppendBasis,
    revision: DocumentRevision,
    edits: &[Edit],
    current: &PieceTable,
    hooks: AppendHooks<'_>,
) -> io::Result<PathBuf> {
    let mut cache = None;
    append_wal_file_with_base_and_cache(
        journal, source, basis, revision, edits, current, hooks, &mut cache, 0,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "Legacy test hooks and production cache controls share one internal append path."
)]
fn append_wal_file_with_base_and_cache(
    journal: PathBuf,
    source: Option<FileFingerprint>,
    basis: AppendBasis,
    revision: DocumentRevision,
    edits: &[Edit],
    current: &PieceTable,
    hooks: AppendHooks<'_>,
    cache: &mut Option<AppendCache>,
    sync_failure: u8,
) -> io::Result<PathBuf> {
    validate_transaction_edits(edits)
        .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
    if revision.raw() == 0 {
        return Err(JournalStatus::RevisionMismatch {
            expected: 1,
            actual: 0,
        }
        .into_io());
    }
    if let Some(parent) = journal.parent() {
        fs::create_dir_all(parent)?;
    }
    let context = AppendContext {
        journal: &journal,
        source,
        base_revision: basis.base_revision,
        revision,
        edits,
        current,
        hooks,
        strict_checkpoint: basis.strict_checkpoint,
        sync_failure,
    };
    if path_exists(&journal)? {
        // Cache reuse is optional; a stale or uncloneable cache falls back to a rescan.
        let cached_file = match cache.as_mut() {
            Some(existing) if existing.revalidate(&journal) => existing.try_clone().ok(),
            _ => None,
        };
        if cached_file.is_none() {
            *cache = None;
        }
        let mut file = match cached_file {
            Some(file) => file,
            None => crate::buffer::mmap_win32::open_wal_exclusive(&journal, true)?,
        };
        let prepared = prepare_append(&file, &context, cache)?;
        if prepared.already_committed {
            file.sync_all()
                .map_err(|_| JournalStatus::DurabilityUncertain.into_io())?;
            crate::buffer::mmap_win32::sync_parent_dir(context.journal)
                .map_err(|_| JournalStatus::DurabilityUncertain.into_io())?;
            let length = file.metadata().map_err(post_commit_error)?.len();
            *cache = AppendCache::from_file(&file, prepared.report).ok();
            drop(file);
            finish_compaction(&context, length, cache).map_err(post_commit_error)?;
            return Ok(journal);
        }
        let (length, receipt) = write_prepared(&mut file, &context, &prepared)?;
        *cache = cache_after_append(&file, &context, &prepared, receipt, length).ok();
        drop(file);
        finish_compaction(&context, length, cache).map_err(post_commit_error)?;
        return Ok(journal);
    }
    let (length, _) = create_journal(&context)?;
    *cache = AppendCache::open(&journal, source).ok().flatten();
    finish_compaction(&context, length, cache).map_err(post_commit_error)?;
    Ok(journal)
}

fn prepare_append(
    file: &fs::File,
    context: &AppendContext<'_>,
    cache: &mut Option<AppendCache>,
) -> io::Result<PreparedAppend> {
    let report = match cache
        .as_ref()
        .filter(|cache| cache.revalidate(context.journal))
    {
        Some(cache) => cache.report.clone(),
        None => scan_file(file, context.source)?,
    };
    if report.last_discard_intent.is_some() {
        return Err(JournalStatus::DiscardedGeneration.into_io());
    }
    let duplicate = match committed_payload_matches(
        file,
        &report,
        context.revision,
        context.edits,
        context.current,
    ) {
        Ok(matches) => matches,
        Err(error) if report.committed_doc_rev == context.revision.raw() => {
            return Err(post_commit_error(error));
        }
        Err(error) => return Err(error),
    };
    if duplicate {
        return Ok(PreparedAppend {
            offset: report.committed_group_end,
            next_seq: report.committed_sequence,
            next_group: report.max_tx_group_id,
            truncate: false,
            already_committed: true,
            report,
        });
    }
    let (offset, truncate) = match report.outcome {
        ScanOutcome::Clean => (report.committed_group_end, false),
        ScanOutcome::TruncatedTail {
            committed_group_end,
            ..
        } => (committed_group_end, true),
        ScanOutcome::InteriorCorruption {
            valid_prefix_end,
            corrupt_offset,
        } => {
            return Err(JournalStatus::ManualRecoveryRequired {
                valid_prefix_end,
                corrupt_offset,
            }
            .into_io());
        }
    };
    let expected = expected_next_revision(context, &report)?;
    if context.revision.raw() != expected {
        return Err(JournalStatus::RevisionMismatch {
            expected,
            actual: context.revision.raw(),
        }
        .into_io());
    }
    let next_seq = report
        .committed_sequence
        .checked_add(1)
        .ok_or_else(|| JournalStatus::InvalidRecord("journal sequence exhausted").into_io())?;
    let next_group = report.max_tx_group_id.checked_add(1).ok_or_else(|| {
        JournalStatus::InvalidRecord("journal group identifier exhausted").into_io()
    })?;
    Ok(PreparedAppend {
        offset,
        next_seq,
        next_group,
        truncate,
        already_committed: false,
        report,
    })
}

fn expected_next_revision(context: &AppendContext<'_>, report: &ScanReport) -> io::Result<u64> {
    if report.doc_group_count != 0 {
        return report.committed_doc_rev.checked_add(1).ok_or_else(|| {
            JournalStatus::RevisionMismatch {
                expected: u64::MAX,
                actual: context.revision.raw(),
            }
            .into_io()
        });
    }
    match context.base_revision {
        Some(base) => base.raw().checked_add(1).ok_or_else(|| {
            JournalStatus::RevisionMismatch {
                expected: u64::MAX,
                actual: context.revision.raw(),
            }
            .into_io()
        }),
        None => Ok(context.revision.raw()),
    }
}

/// Converts an internal buffer failure into an invalid journal operation error.
pub(super) fn buffer_to_io(error: crate::BufferError) -> io::Error {
    io::Error::other(error.to_string())
}

/// Creates a consistent invalid-data error for malformed journal bytes.
pub(super) fn invalid_data(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
