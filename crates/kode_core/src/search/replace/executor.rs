// @author kongweiguang

//! Guarded replace-all execution with authoritative owner re-resolution.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use kode_buffer::{
    BufferError, ByteOffset, Edit, EditTransaction, SaveOutcome, TextBuffer, UndoTree,
};

use crate::services::document::{DocumentRegistry, ResourceId, ResourceKey};

use super::{
    DiskFingerprint, ReplaceAllReport, ReplaceItemOutcome, ReplacePlanItem, SourceKind, StaleReason,
};

/// Re-resolves authoritative ownership and verifies plan items before execution.
///
/// Implementations must check that the owner state captured at plan time still holds.
/// Any transition (closed→open+dirty, dirty→closed+discarded, revision/fingerprint
/// mismatch, or expected-text mismatch) invalidates the item.
pub trait ReplaceOwnerGuard: Send + Sync {
    /// Verifies one plan item against current authoritative state.
    ///
    /// Returns `Ok(())` when the item is still valid, or `Err(StaleReason)` when it
    /// must be re-previewed.
    fn verify_item(&self, item: &ReplacePlanItem) -> Result<(), StaleReason>;

    /// Returns the workspace generation for staleness comparison.
    fn workspace_generation(&self) -> u64;
}

/// Guard implemented over `DocumentRegistry` plus filesystem identity checks.
#[derive(Debug)]
pub struct RegistryReplaceGuard {
    registry: Arc<Mutex<DocumentRegistry>>,
    workspace_generation: u64,
}

impl RegistryReplaceGuard {
    /// Creates a guard over the shared document registry.
    #[must_use]
    pub fn new(registry: Arc<Mutex<DocumentRegistry>>, workspace_generation: u64) -> Self {
        Self {
            registry,
            workspace_generation,
        }
    }
}

impl ReplaceOwnerGuard for RegistryReplaceGuard {
    /// Re-resolves the owner through the registry and verifies all captured state.
    fn verify_item(&self, item: &ReplacePlanItem) -> Result<(), StaleReason> {
        let registry = self
            .registry
            .lock()
            .map_err(|_| StaleReason::OwnerUnresolved)?;
        verify_registry_item(&registry, self.workspace_generation, item)
    }

    /// Returns the pinned workspace generation.
    fn workspace_generation(&self) -> u64 {
        self.workspace_generation
    }
}

/// Verifies an item against an already locked authoritative registry.
fn verify_registry_item(
    registry: &DocumentRegistry,
    workspace_generation: u64,
    item: &ReplacePlanItem,
) -> Result<(), StaleReason> {
    if item.workspace_generation != workspace_generation {
        return Err(StaleReason::WorkspaceGenerationMismatch);
    }
    match item.source_kind {
        SourceKind::OpenDocument => {
            let Some(document_id) = item.document_id else {
                return Err(StaleReason::OwnerUnresolved);
            };
            let Some(entry) = registry.document(document_id) else {
                return Err(StaleReason::DirtyToClosedDiscarded);
            };
            if entry.resource_id() != item.resource_id {
                return Err(StaleReason::OwnerUnresolved);
            }
            if item.document_revision != Some(entry.buffer().revision().raw())
                || item.source_generation != Some(entry.buffer().source_generation().raw())
            {
                return Err(StaleReason::RevisionMismatch);
            }
            verify_expected_text(entry.buffer(), item)
        }
        SourceKind::ClosedFile => {
            let canonical =
                std::fs::canonicalize(&item.path).map_err(|_| StaleReason::OwnerUnresolved)?;
            let key = ResourceKey::File(canonical);
            if let Some(entry) = registry.document_for_key(&key) {
                if entry.buffer().is_dirty() {
                    return Err(StaleReason::ClosedToOpenDirty);
                }
                return Err(StaleReason::OwnerUnresolved);
            }
            verify_disk_fingerprint(item)
        }
    }
}

/// Verifies the expected text still matches at the planned UTF-8 range.
fn verify_expected_text(buffer: &TextBuffer, item: &ReplacePlanItem) -> Result<(), StaleReason> {
    let start = ByteOffset(item.utf8_range.start);
    let end = ByteOffset(item.utf8_range.end);
    let bytes = buffer
        .read_range(start, end)
        .map_err(|_| StaleReason::ExpectedTextMismatch)?;
    let actual = std::str::from_utf8(&bytes).map_err(|_| StaleReason::ExpectedTextMismatch)?;
    if actual != item.expected_text {
        return Err(StaleReason::ExpectedTextMismatch);
    }
    Ok(())
}

/// Verifies physical identity, modified stamp, size, and content digest together.
fn verify_disk_fingerprint(item: &ReplacePlanItem) -> Result<(), StaleReason> {
    let Some(expected) = item.disk_fingerprint else {
        return Err(StaleReason::FingerprintMismatch);
    };
    let actual =
        DiskFingerprint::capture(&item.path).map_err(|_| StaleReason::FingerprintMismatch)?;
    if actual == expected {
        Ok(())
    } else {
        Err(StaleReason::FingerprintMismatch)
    }
}

/// Executes replace-all plans with per-item authoritative verification.
pub struct ReplaceAllExecutor<'a> {
    guard: &'a dyn ReplaceOwnerGuard,
    registry: Arc<Mutex<DocumentRegistry>>,
}

impl std::fmt::Debug for ReplaceAllExecutor<'_> {
    /// Reports the executor without exposing the guard trait object.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReplaceAllExecutor")
            .field("workspace_generation", &self.guard.workspace_generation())
            .finish_non_exhaustive()
    }
}

impl<'a> ReplaceAllExecutor<'a> {
    /// Creates an executor using the supplied owner guard and registry.
    #[must_use]
    pub fn new(guard: &'a dyn ReplaceOwnerGuard, registry: Arc<Mutex<DocumentRegistry>>) -> Self {
        Self { guard, registry }
    }

    /// Executes closed-file plans, or rejects open plans that lack an explicit undo owner.
    ///
    /// Open documents must use [`ReplaceAllExecutor::execute_with_history`]. This prevents the
    /// compatibility entry point from silently discarding inverses or corrupting prior history.
    pub fn execute(&self, plan: &[ReplacePlanItem]) -> ReplaceAllReport {
        self.execute_internal(plan, None)
    }

    /// Executes a plan with the caller's authoritative history for open-document mutations.
    ///
    /// The same `UndoTree` must own every open document in the plan. Each open group is applied
    /// as one coalescing-barrier transaction while its registry lock remains held.
    pub fn execute_with_history(
        &self,
        plan: &[ReplacePlanItem],
        history: &mut UndoTree,
    ) -> ReplaceAllReport {
        self.execute_internal(plan, Some(history))
    }

    /// Groups resources and carries the optional history through each locked group execution.
    fn execute_internal(
        &self,
        plan: &[ReplacePlanItem],
        mut history: Option<&mut UndoTree>,
    ) -> ReplaceAllReport {
        let mut report = ReplaceAllReport::default();
        let mut groups: BTreeMap<ResourceId, Vec<&ReplacePlanItem>> = BTreeMap::new();
        for item in plan {
            groups.entry(item.resource_id).or_default().push(item);
        }
        for (_, items) in groups {
            let outcome = self.execute_group(&items, &mut history);
            report.outcomes.push((items[0].resource_id, outcome));
        }
        report
    }

    /// Revalidates every item both before locking and again under the registry lock.
    fn execute_group(
        &self,
        items: &[&ReplacePlanItem],
        history: &mut Option<&mut UndoTree>,
    ) -> ReplaceItemOutcome {
        let Some(first) = items.first() else {
            return ReplaceItemOutcome::Failed {
                error: String::from("empty replace group"),
            };
        };
        if items.iter().any(|item| {
            item.source_kind != first.source_kind
                || item.document_id != first.document_id
                || (first.source_kind == SourceKind::ClosedFile
                    && item.path.as_path() != first.path.as_path())
        }) {
            return ReplaceItemOutcome::Stale {
                reason: StaleReason::OwnerUnresolved,
            };
        }
        for item in items {
            if let Err(reason) = self.guard.verify_item(item) {
                return ReplaceItemOutcome::Stale { reason };
            }
        }
        let mut registry = match self.registry.lock() {
            Ok(registry) => registry,
            Err(_) => {
                return ReplaceItemOutcome::Failed {
                    error: String::from("document registry lock poisoned"),
                };
            }
        };
        // This second pass is intentionally under the same lock used for mutation/publication.
        for item in items {
            if let Err(reason) =
                verify_registry_item(&registry, self.guard.workspace_generation(), item)
            {
                return ReplaceItemOutcome::Stale { reason };
            }
        }
        match first.source_kind {
            SourceKind::OpenDocument => self.execute_open_group(&mut registry, items, history),
            SourceKind::ClosedFile => self.execute_closed_group(&registry, items),
        }
    }

    /// Applies one open-document group through the caller's `UndoTree`, never directly to history-less storage.
    fn execute_open_group(
        &self,
        registry: &mut DocumentRegistry,
        items: &[&ReplacePlanItem],
        history: &mut Option<&mut UndoTree>,
    ) -> ReplaceItemOutcome {
        let Some(document_id) = items[0].document_id else {
            return ReplaceItemOutcome::Failed {
                error: String::from("open document item missing document identity"),
            };
        };
        for item in items {
            if let Err(reason) =
                verify_registry_item(registry, self.guard.workspace_generation(), item)
            {
                return ReplaceItemOutcome::Stale { reason };
            }
        }
        let Some(history) = history.as_deref_mut() else {
            return ReplaceItemOutcome::Failed {
                error: String::from(
                    "open document replace-all requires execute_with_history for undo ownership",
                ),
            };
        };
        let Some(entry) = registry.document_mut(document_id) else {
            return ReplaceItemOutcome::Stale {
                reason: StaleReason::DirtyToClosedDiscarded,
            };
        };
        let transaction = replacement_transaction(entry.buffer(), items);
        history.break_coalescing();
        match history.apply(entry.buffer_mut(), transaction) {
            Ok(()) => ReplaceItemOutcome::Replaced,
            Err(error) => ReplaceItemOutcome::Failed {
                error: format!("open document transaction failed: {error}"),
            },
        }
    }

    /// Applies a closed group while the caller holds the registry lock through final publication.
    fn execute_closed_group(
        &self,
        registry: &DocumentRegistry,
        items: &[&ReplacePlanItem],
    ) -> ReplaceItemOutcome {
        let path = &items[0].path;
        let mut buffer = match TextBuffer::open(path) {
            Ok(buffer) => buffer,
            Err(error) => {
                return ReplaceItemOutcome::Failed {
                    error: format!("failed to open closed file: {error}"),
                };
            }
        };
        // Re-resolve after opening so a path swap cannot pair old bytes with a new target.
        for item in items {
            if let Err(reason) =
                verify_registry_item(registry, self.guard.workspace_generation(), item)
            {
                return ReplaceItemOutcome::Stale { reason };
            }
            if let Err(reason) = verify_expected_text(&buffer, item) {
                return ReplaceItemOutcome::Stale { reason };
            }
        }
        let transaction = replacement_transaction(&buffer, items);
        if let Err(error) = buffer.apply_transaction(&transaction) {
            return ReplaceItemOutcome::Failed {
                error: format!("closed file transaction failed: {error}"),
            };
        }
        // Final owner and content-identity check occurs immediately before the durable publish.
        for item in items {
            if let Err(reason) =
                verify_registry_item(registry, self.guard.workspace_generation(), item)
            {
                return ReplaceItemOutcome::Stale { reason };
            }
        }
        match buffer.save() {
            Ok(outcome) => map_save_outcome(outcome, items.len()),
            Err(BufferError::ExternalConflict) => ReplaceItemOutcome::Stale {
                reason: StaleReason::FingerprintMismatch,
            },
            Err(error) => ReplaceItemOutcome::Failed {
                error: format!("closed file save failed: {error}"),
            },
        }
    }
}

/// Builds one descending-offset transaction after the caller has verified every source range.
fn replacement_transaction(buffer: &TextBuffer, items: &[&ReplacePlanItem]) -> EditTransaction {
    let mut sorted: Vec<&ReplacePlanItem> = items.to_vec();
    sorted.sort_by_key(|item| std::cmp::Reverse(item.utf8_range.start));
    let edits: Vec<Edit> = sorted
        .into_iter()
        .map(|item| {
            Edit::new(
                ByteOffset(item.utf8_range.start),
                ByteOffset(item.utf8_range.end),
                item.replacement_text.as_str(),
            )
        })
        .collect();
    EditTransaction::new(buffer.revision(), edits, None, None)
}

/// Preserves every durable, aborted, and recovery save state as an explicit replacement outcome.
fn map_save_outcome(outcome: SaveOutcome, applied: usize) -> ReplaceItemOutcome {
    match outcome {
        SaveOutcome::Committed { .. } => ReplaceItemOutcome::Replaced,
        SaveOutcome::CommittedRemapPending { revision, path } => ReplaceItemOutcome::Partial {
            applied,
            error: format!(
                "replacement committed at revision {} but remap is pending for {}",
                revision.raw(),
                path.display()
            ),
        },
        SaveOutcome::CommittedDurabilityUncertain {
            saved_revision,
            current_revision,
            dirty,
        } => ReplaceItemOutcome::Partial {
            applied,
            error: format!(
                "replacement durability is uncertain at revision {} (current {}); dirty={dirty}",
                saved_revision.raw(),
                current_revision.raw()
            ),
        },
        SaveOutcome::Aborted { phase, error } => {
            if error == BufferError::ExternalConflict {
                ReplaceItemOutcome::Stale {
                    reason: StaleReason::FingerprintMismatch,
                }
            } else {
                ReplaceItemOutcome::Failed {
                    error: format!("closed file save aborted during {phase:?}: {error}"),
                }
            }
        }
        SaveOutcome::RecoveryRequired { revision, path } => ReplaceItemOutcome::Failed {
            error: format!(
                "closed file save requires recovery at revision {} for {}",
                revision.raw(),
                path.display()
            ),
        },
    }
}

#[cfg(test)]
mod tests;
