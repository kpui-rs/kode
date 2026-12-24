// @author kongweiguang
#![deny(unsafe_code)]

//! Type-erased WAL task adapter used by `TextBuffer` edit admission.

use std::io;
use std::sync::Arc;

use crate::buffer::piece_table::PieceTable;
use crate::{DocumentRevision, Edit};

use super::RecoveryTask;
use crate::buffer::persistence::stream::RecoveryStream;

/// One immutable edit transaction owned by the recovery worker until completion.
#[derive(Debug)]
pub(crate) struct WalTask {
    stream: Arc<RecoveryStream>,
    revision: DocumentRevision,
    edits: Vec<Edit>,
    current: PieceTable,
}

impl WalTask {
    /// Captures all data needed by the worker without borrowing the live buffer.
    pub(crate) fn new(
        stream: Arc<RecoveryStream>,
        revision: DocumentRevision,
        edits: &[Edit],
        current: &PieceTable,
    ) -> Self {
        Self {
            stream,
            revision,
            edits: edits.to_vec(),
            current: current.clone(),
        }
    }
}

impl RecoveryTask for WalTask {
    fn reserved_bytes(&self) -> usize {
        recovery_transaction_bytes(&self.edits).unwrap_or(usize::MAX)
    }

    fn run(&self) -> io::Result<()> {
        self.stream
            .append_transaction(self.revision, &self.edits, &self.current)
            .map(|_| ())
            .map_err(|error| io::Error::other(error.to_string()))
    }

    fn completed_revision(&self) -> Option<DocumentRevision> {
        Some(self.revision)
    }
}

/// Returns the exact payload budget charged for one logical edit transaction.
pub(crate) fn recovery_transaction_bytes(edits: &[Edit]) -> Option<usize> {
    edits.iter().try_fold(4_usize, |total, edit| {
        total
            .checked_add(20)
            .and_then(|bytes| bytes.checked_add(edit.replacement().len()))
    })
}
