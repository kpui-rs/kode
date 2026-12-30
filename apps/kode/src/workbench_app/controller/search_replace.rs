// @author kongweiguang
#![deny(unsafe_code)]

//! Workbench controller adapter binding safe global search/replace to `DocumentRegistry` and `UndoTree`.
//!
//! Integration Owner wiring:
//! 1. Add `mod search_replace;` in `apps/kode/src/workbench_app/controller.rs`.
//! 2. Optionally expose a `pub(crate) fn apply_document_replace_tx(&mut self, doc_id: DocumentId, tx: EditTransaction) -> Result<(), String>`
//!    in `controller/editor_ops/search.rs` delegating into `self.apply_multi_edit_atomic` so lockstep
//!    cursor and redo stacks stay aligned when replacing inside open dirty buffers.

use std::path::{Path, PathBuf};

use kode_buffer::{ByteOffset, Edit, EditTransaction, TextBuffer};
use kode_core::services::{DocumentId, DocumentRegistry, ResourceKey};

#[allow(
    unused_imports,
    reason = "Re-exported as the single controller entry point for Integration Owner wiring"
)]
pub(crate) use crate::search_panel::replace::{
    DirtyApplyError, GlobalReplaceHost, GlobalReplaceReport, OpenBufferState, ReplaceFileIssue,
    ReplaceMatchSpan, ReplaceSkipReason, ReplaceSnapshot, capture_file_snapshot,
    execute_global_replace, fnv1a_64, replace_spans_in_text, resolve_workspace_file,
    validate_sorted_spans, write_file_atomic,
};

use super::KodeWorkbench;

const HASH_CHUNK_BYTES: u64 = 64 * 1024;

impl KodeWorkbench {
    /// Synchronizes `modal.scope` (`FindModalScope`) into `scope.kind` (`SearchScopeKind`) using
    /// the controller's live active file path before previewing or executing replace operations.
    #[allow(
        dead_code,
        reason = "Controller entry point alongside input/search_modal sync"
    )]
    pub(crate) fn sync_replace_scope_kind(
        &self,
        view_state: &mut crate::search_panel::view_state::SearchPanelViewState,
    ) -> kode_core::search::SearchScopeKind {
        let active_rel = self.active_relative_path();
        let active_opt = (!active_rel.is_empty()).then_some(active_rel.as_str());
        crate::workbench_app::emit::project::search::scope::sync_modal_scope_to_kind(
            view_state,
            active_opt,
        )
    }
}

/// Computes a streaming 64-bit FNV-1a digest over a `TextBuffer` without duplicating the whole file.
pub(crate) fn buffer_content_hash(buffer: &TextBuffer) -> Result<u64, String> {
    let total = buffer.len();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut pos = 0_u64;
    while pos < total {
        let end = pos.saturating_add(HASH_CHUNK_BYTES).min(total);
        let bytes = buffer
            .read_range(ByteOffset(pos), ByteOffset(end))
            .map_err(|error| format!("failed to read open buffer for hash: {error}"))?;
        for byte in bytes {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        pos = end;
    }
    Ok(hash)
}

/// Captures live open-buffer state for `canonical_path` if it is currently mounted in `registry`.
pub(crate) fn capture_open_buffer_state(
    registry: &DocumentRegistry,
    canonical_path: &Path,
) -> Option<OpenBufferState> {
    let key = ResourceKey::File(canonical_path.to_path_buf());
    let entry = registry.document_for_key(&key)?;
    let content_hash = buffer_content_hash(entry.buffer()).ok()?;
    Some(OpenBufferState {
        dirty: entry.buffer().is_dirty(),
        revision: entry.buffer().revision().raw(),
        content_hash,
    })
}

/// Verifies dirty state, revision, and every expected UTF-8 span, then builds one descending
/// `EditTransaction` suitable for atomic `UndoTree::apply` execution.
pub(crate) fn build_dirty_edit_transaction(
    buffer: &TextBuffer,
    expected_revision: u64,
    spans: &[ReplaceMatchSpan],
    replacement: &str,
) -> Result<EditTransaction, DirtyApplyError> {
    if !buffer.is_dirty() || buffer.revision().raw() != expected_revision {
        return Err(DirtyApplyError::Stale(ReplaceSkipReason::StaleRevision));
    }
    let sorted = validate_sorted_spans(spans).map_err(DirtyApplyError::Stale)?;
    for span in &sorted {
        let bytes = buffer
            .read_range(
                ByteOffset(span.start_byte as u64),
                ByteOffset(span.end_byte as u64),
            )
            .map_err(|_| DirtyApplyError::Stale(ReplaceSkipReason::StaleContent))?;
        let actual = std::str::from_utf8(&bytes)
            .map_err(|_| DirtyApplyError::Stale(ReplaceSkipReason::InvalidUtf8))?;
        if actual != span.expected_text {
            return Err(DirtyApplyError::Stale(ReplaceSkipReason::StaleContent));
        }
    }
    let edits: Vec<Edit> = sorted
        .iter()
        .rev()
        .map(|span| {
            Edit::new(
                ByteOffset(span.start_byte as u64),
                ByteOffset(span.end_byte as u64),
                replacement,
            )
        })
        .collect();
    Ok(EditTransaction::new(buffer.revision(), edits, None, None))
}

/// Bridges the tested `GlobalReplaceHost` contract onto `DocumentRegistry` plus an undo applier.
pub(crate) struct WorkbenchReplaceHost<'a, F> {
    root: &'a Path,
    workspace_gen: u64,
    registry: &'a mut DocumentRegistry,
    reload_queue: &'a mut Vec<PathBuf>,
    apply_dirty_tx: F,
}

impl<'a, F> WorkbenchReplaceHost<'a, F>
where
    F: FnMut(&mut DocumentRegistry, DocumentId, EditTransaction) -> Result<(), String>,
{
    /// Creates a guarded host bound to the active workspace root, generation, and registry.
    pub(crate) fn new(
        root: &'a Path,
        workspace_gen: u64,
        registry: &'a mut DocumentRegistry,
        reload_queue: &'a mut Vec<PathBuf>,
        apply_dirty_tx: F,
    ) -> Self {
        Self {
            root,
            workspace_gen,
            registry,
            reload_queue,
            apply_dirty_tx,
        }
    }
}

impl<F> GlobalReplaceHost for WorkbenchReplaceHost<'_, F>
where
    F: FnMut(&mut DocumentRegistry, DocumentId, EditTransaction) -> Result<(), String>,
{
    fn workspace_root(&self) -> &Path {
        self.root
    }

    fn workspace_gen(&self) -> u64 {
        self.workspace_gen
    }

    fn open_buffer_state(&self, canonical_path: &Path) -> Option<OpenBufferState> {
        capture_open_buffer_state(self.registry, canonical_path)
    }

    fn apply_dirty_buffer(
        &mut self,
        canonical_path: &Path,
        expected_revision: u64,
        edits: &[ReplaceMatchSpan],
        replacement: &str,
    ) -> Result<usize, DirtyApplyError> {
        let key = ResourceKey::File(canonical_path.to_path_buf());
        let doc_id = self
            .registry
            .document_for_key(&key)
            .map(|entry| entry.document_id())
            .ok_or(DirtyApplyError::Stale(
                ReplaceSkipReason::DirtyBufferUnavailable,
            ))?;
        let tx = {
            let entry = self
                .registry
                .document(doc_id)
                .ok_or(DirtyApplyError::Stale(
                    ReplaceSkipReason::DirtyBufferUnavailable,
                ))?;
            build_dirty_edit_transaction(entry.buffer(), expected_revision, edits, replacement)?
        };
        let count = edits.len();
        (self.apply_dirty_tx)(self.registry, doc_id, tx).map_err(DirtyApplyError::Failed)?;
        Ok(count)
    }

    fn mark_clean_buffer_for_reload(&mut self, canonical_path: &Path) {
        self.reload_queue.push(canonical_path.to_path_buf());
    }
}

impl KodeWorkbench {
    /// Captures preview-time `(workspace_gen, file_id, content_hash)` snapshots for target files.
    pub(crate) fn capture_global_replace_snapshots(
        &self,
        workspace_gen: u64,
        targets: Vec<(String, Vec<ReplaceMatchSpan>)>,
    ) -> (Vec<ReplaceSnapshot>, Vec<ReplaceFileIssue>) {
        let mut snapshots = Vec::with_capacity(targets.len());
        let mut issues = Vec::new();
        for (relative_path, matches) in targets {
            let open_state = resolve_workspace_file(&self.root, &relative_path)
                .ok()
                .and_then(|canonical| capture_open_buffer_state(&self.registry, &canonical));
            match capture_file_snapshot(
                &self.root,
                workspace_gen,
                &relative_path,
                matches,
                open_state,
            ) {
                Ok(snapshot) => snapshots.push(snapshot),
                Err(issue) => issues.push(issue),
            }
        }
        (snapshots, issues)
    }

    /// Executes safe global replace, preserving undo for dirty buffers via `apply_dirty_tx`.
    ///
    /// Returns the honest [`GlobalReplaceReport`] along with canonical paths of clean open buffers
    /// that must be reloaded after atomic disk replacement.
    #[allow(
        dead_code,
        reason = "Generic test/integration hook alongside execute_confirmed_global_replace"
    )]
    pub(crate) fn execute_global_replace_with<F>(
        &mut self,
        workspace_gen: u64,
        snapshots: &[ReplaceSnapshot],
        replacement: &str,
        apply_dirty_tx: F,
    ) -> (GlobalReplaceReport, Vec<PathBuf>)
    where
        F: FnMut(&mut DocumentRegistry, DocumentId, EditTransaction) -> Result<(), String>,
    {
        let mut reload_queue = Vec::new();
        let mut host = WorkbenchReplaceHost::new(
            &self.root,
            workspace_gen,
            &mut self.registry,
            &mut reload_queue,
            apply_dirty_tx,
        );
        let report = execute_global_replace(snapshots, replacement, &mut host);
        (report, reload_queue)
    }
}
