// @author kongweiguang
#![deny(unsafe_code)]

//! Streaming replay of committed groups with baseline-aware revision filtering.

use std::fs::File;
use std::io;

use crate::buffer::piece_table::PieceTable;
use crate::{ByteOffset, DocumentRevision, Edit};

use super::frame::{HEADER_BYTES, KIND_CHECKPOINT, KIND_TX_SHARD};
use super::scan::ScanReport;
use super::{buffer_to_io, invalid_data};

mod delta;
mod group;

pub(super) use group::GroupReader;

/// The recovered revision and bounded forward/inverse evidence for the latest delta.
#[derive(Debug)]
pub(crate) struct ReplayOutcome {
    pub(crate) revision: Option<DocumentRevision>,
    pub(crate) undo_edits: Vec<Edit>,
    pub(crate) forward_edits: Vec<Edit>,
    pub(crate) undo_unavailable_reason: Option<&'static str>,
    /// Number of applied content transitions after the selected disk baseline.
    pub(crate) undo_depth_replayed: u64,
}

impl Default for ReplayOutcome {
    fn default() -> Self {
        Self {
            revision: None,
            undo_edits: Vec::new(),
            forward_edits: Vec::new(),
            undo_unavailable_reason: Some("no recovered delta"),
            undo_depth_replayed: 0,
        }
    }
}

/// Replays the complete committed history from the captured initial baseline.
#[cfg(test)]
pub(super) fn replay_committed(
    file: &File,
    report: &ScanReport,
    table: &mut PieceTable,
) -> io::Result<Option<DocumentRevision>> {
    Ok(replay_inner(file, report, table, 0, true)?.revision)
}

/// Replays filtered groups and retains inverse edits for the latest logical delta.
pub(super) fn replay_committed_filtered_with_undo(
    file: &File,
    report: &ScanReport,
    table: &mut PieceTable,
    skip_through: DocumentRevision,
) -> io::Result<ReplayOutcome> {
    replay_inner(file, report, table, skip_through.raw(), false)
}

/// Runs the complete candidate transaction before publishing any recovered root.
#[allow(
    clippy::too_many_lines,
    reason = "Checkpoint and delta groups share one candidate replay transaction."
)]
fn replay_inner(
    file: &File,
    report: &ScanReport,
    table: &mut PieceTable,
    skip_through: u64,
    allow_sparse_initial: bool,
) -> io::Result<ReplayOutcome> {
    if report.doc_group_count == 0 {
        return Ok(ReplayOutcome::default());
    }
    let mut candidate = table.clone();
    let mut position = HEADER_BYTES as u64;
    let mut expected_sequence = 1_u64;
    let mut last_rev = skip_through;
    let mut doc_groups = 0_u64;
    let mut replayed = false;
    let mut undo_edits = Vec::new();
    let mut forward_edits = Vec::new();
    let mut undo_unavailable_reason = Some("no recovered delta");
    let mut undo_depth_replayed = 0_u64;
    while position < report.committed_group_end {
        let mut reader = GroupReader::new(
            file,
            report.committed_group_end,
            position,
            expected_sequence,
        )?;
        let kind = reader.kind();
        let doc_rev = reader.doc_rev();
        let mut deferred = None;
        match kind {
            KIND_CHECKPOINT => {
                if doc_groups != 0 {
                    return Err(invalid_data("checkpoint follows document history"));
                }
                doc_groups += 1;
                if skip_through > 0 && doc_rev <= skip_through {
                    delta::validate_utf8_reader(&mut reader)?;
                } else {
                    let mut fresh = PieceTable::new();
                    fresh
                        .replace_from_reader(ByteOffset::ZERO, ByteOffset::ZERO, &mut reader)
                        .map_err(buffer_to_io)?;
                    candidate = fresh;
                    last_rev = doc_rev;
                    replayed = true;
                    undo_edits.clear();
                    forward_edits.clear();
                    undo_unavailable_reason = Some("checkpoint has no bounded inverse");
                    undo_depth_replayed = undo_depth_replayed.checked_add(1).ok_or_else(|| {
                        invalid_data("recovered undo depth exceeds the revision domain")
                    })?;
                }
            }
            KIND_TX_SHARD => {
                let first_document = doc_groups == 0;
                doc_groups += 1;
                deferred = Some((delta::spool(&mut reader)?, first_document));
            }
            _ => {}
        }
        let receipt = reader.finish()?;
        position = receipt.end;
        expected_sequence = receipt.next_sequence;
        if let Some((spool, first_document)) = deferred {
            if skip_through > 0 && doc_rev <= skip_through {
                continue;
            }
            let needs_continuation = !first_document || skip_through > 0 || !allow_sparse_initial;
            if doc_rev == 0 || (needs_continuation && last_rev.checked_add(1) != Some(doc_rev)) {
                return Err(invalid_data("delta revision does not continue history"));
            }
            let evidence = delta::apply(&spool, &mut candidate)?;
            undo_edits = evidence.inverse;
            forward_edits = evidence.forward;
            undo_unavailable_reason = evidence.unavailable_reason;
            undo_depth_replayed = undo_depth_replayed
                .checked_add(1)
                .ok_or_else(|| invalid_data("recovered undo depth exceeds the revision domain"))?;
            last_rev = doc_rev;
            replayed = true;
        }
    }
    if doc_groups != report.doc_group_count {
        return Err(invalid_data("committed replay state changed during scan"));
    }
    if replayed && report.committed_doc_rev > skip_through && last_rev != report.committed_doc_rev {
        return Err(invalid_data(
            "committed replay revision changed during scan",
        ));
    }
    if replayed {
        *table = candidate;
        return Ok(ReplayOutcome {
            revision: Some(DocumentRevision::new(last_rev)),
            undo_edits,
            forward_edits,
            undo_unavailable_reason,
            undo_depth_replayed,
        });
    }
    Ok(ReplayOutcome::default())
}
