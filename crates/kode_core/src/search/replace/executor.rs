// @author kongweiguang

//! Guarded replace-all execution with authoritative owner re-resolution.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use kode_buffer::{ByteOffset, Edit, EditTransaction, TextBuffer};

use crate::services::document::{DocumentRegistry, ResourceId};

use super::{ReplaceAllReport, ReplaceItemOutcome, ReplacePlanItem, SourceKind, StaleReason};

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
        if item.workspace_generation != self.workspace_generation {
            return Err(StaleReason::WorkspaceGenerationMismatch);
        }
        let registry = self
            .registry
            .lock()
            .map_err(|_| StaleReason::OwnerUnresolved)?;
        match item.source_kind {
            SourceKind::OpenDocument => {
                let Some(document_id) = item.document_id else {
                    return Err(StaleReason::OwnerUnresolved);
                };
                let Some(entry) = registry.document(document_id) else {
                    // Document was closed; if it was dirty, that is a discard transition.
                    return Err(StaleReason::DirtyToClosedDiscarded);
                };
                if entry.resource_id() != item.resource_id {
                    return Err(StaleReason::OwnerUnresolved);
                }
                let current_revision = entry.buffer().revision().raw();
                if item.document_revision != Some(current_revision) {
                    return Err(StaleReason::RevisionMismatch);
                }
                let current_source_gen = entry.buffer().source_generation().raw();
                if item.source_generation != Some(current_source_gen) {
                    return Err(StaleReason::RevisionMismatch);
                }
                verify_expected_text(entry.buffer(), item)
            }
            SourceKind::ClosedFile => {
                // If the file is now open in the registry, the owner changed.
                let key = crate::services::document::ResourceKey::File(
                    std::fs::canonicalize(&item.path).map_err(|_| StaleReason::OwnerUnresolved)?,
                );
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

    /// Returns the pinned workspace generation.
    fn workspace_generation(&self) -> u64 {
        self.workspace_generation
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

/// Verifies the on-disk fingerprint still matches the planned capture.
fn verify_disk_fingerprint(item: &ReplacePlanItem) -> Result<(), StaleReason> {
    let Some(expected) = item.disk_fingerprint else {
        return Ok(());
    };
    let metadata = std::fs::metadata(&item.path).map_err(|_| StaleReason::FingerprintMismatch)?;
    if metadata.len() != expected.file_size {
        return Err(StaleReason::FingerprintMismatch);
    }
    Ok(())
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

    /// Executes all plan items, returning explicit per-item outcomes.
    ///
    /// Items are grouped by resource so each document is mutated atomically in
    /// descending offset order. Every item is verified immediately before its
    /// resource group executes; stale items are reported without side effects.
    pub fn execute(&self, plan: &[ReplacePlanItem]) -> ReplaceAllReport {
        let mut report = ReplaceAllReport::default();
        let mut groups: BTreeMap<ResourceId, Vec<&ReplacePlanItem>> = BTreeMap::new();
        for item in plan {
            groups.entry(item.resource_id).or_default().push(item);
        }
        for (resource_id, items) in groups {
            let outcome = self.execute_group(resource_id, &items);
            report.outcomes.push((resource_id, outcome));
        }
        report
    }

    /// Executes one resource group atomically after verifying every item.
    fn execute_group(
        &self,
        resource_id: ResourceId,
        items: &[&ReplacePlanItem],
    ) -> ReplaceItemOutcome {
        // Verify all items in the group before any mutation.
        for item in items {
            if let Err(reason) = self.guard.verify_item(item) {
                return ReplaceItemOutcome::Stale { reason };
            }
        }
        let source_kind = items[0].source_kind;
        match source_kind {
            SourceKind::OpenDocument => self.execute_open_group(resource_id, items),
            SourceKind::ClosedFile => self.execute_closed_group(resource_id, items),
        }
    }

    /// Applies replacements to an open document through one undoable transaction.
    fn execute_open_group(
        &self,
        _resource_id: ResourceId,
        items: &[&ReplacePlanItem],
    ) -> ReplaceItemOutcome {
        let Some(document_id) = items[0].document_id else {
            return ReplaceItemOutcome::Failed {
                error: "open document item missing document identity".to_string(),
            };
        };
        let mut registry = match self.registry.lock() {
            Ok(guard) => guard,
            Err(_) => {
                return ReplaceItemOutcome::Failed {
                    error: "document registry lock poisoned".to_string(),
                };
            }
        };
        let Some(entry) = registry.document_mut(document_id) else {
            return ReplaceItemOutcome::Stale {
                reason: StaleReason::DirtyToClosedDiscarded,
            };
        };
        // Re-verify revision under the registry lock to close the check-act race.
        let current_revision = entry.buffer().revision().raw();
        if items[0].document_revision != Some(current_revision) {
            return ReplaceItemOutcome::Stale {
                reason: StaleReason::RevisionMismatch,
            };
        }
        let mut sorted: Vec<&&ReplacePlanItem> = items.iter().collect();
        sorted.sort_by_key(|item| std::cmp::Reverse(item.utf8_range.start));
        let revision = entry.buffer().revision();
        let edits: Vec<Edit> = sorted
            .iter()
            .map(|item| {
                Edit::new(
                    ByteOffset(item.utf8_range.start),
                    ByteOffset(item.utf8_range.end),
                    &item.replacement_text,
                )
            })
            .collect();
        let transaction = EditTransaction::new(revision, edits, None, None);
        match entry.buffer_mut().apply_transaction(&transaction) {
            Ok(_) => ReplaceItemOutcome::Replaced,
            Err(error) => ReplaceItemOutcome::Failed {
                error: format!("open document transaction failed: {error}"),
            },
        }
    }

    /// Applies replacements to a closed file via decode-transform-reencode atomic save.
    fn execute_closed_group(
        &self,
        _resource_id: ResourceId,
        items: &[&ReplacePlanItem],
    ) -> ReplaceItemOutcome {
        let path = &items[0].path;
        // Re-verify disk fingerprint immediately before opening.
        if let Err(reason) = verify_disk_fingerprint(items[0]) {
            return ReplaceItemOutcome::Stale { reason };
        }
        let mut buffer = match TextBuffer::open(path) {
            Ok(buffer) => buffer,
            Err(error) => {
                return ReplaceItemOutcome::Failed {
                    error: format!("failed to open closed file: {error}"),
                };
            }
        };
        // Verify expected text against the freshly decoded buffer.
        for item in items {
            if let Err(reason) = verify_expected_text(&buffer, item) {
                return ReplaceItemOutcome::Stale { reason };
            }
        }
        let mut sorted: Vec<&&ReplacePlanItem> = items.iter().collect();
        sorted.sort_by_key(|item| std::cmp::Reverse(item.utf8_range.start));
        let revision = buffer.revision();
        let edits: Vec<Edit> = sorted
            .iter()
            .map(|item| {
                Edit::new(
                    ByteOffset(item.utf8_range.start),
                    ByteOffset(item.utf8_range.end),
                    &item.replacement_text,
                )
            })
            .collect();
        let transaction = EditTransaction::new(revision, edits, None, None);
        if let Err(error) = buffer.apply_transaction(&transaction) {
            return ReplaceItemOutcome::Failed {
                error: format!("closed file transaction failed: {error}"),
            };
        }
        // Save re-encodes with the original encoding/BOM/EOL and publishes atomically.
        match buffer.save() {
            Ok(_) => ReplaceItemOutcome::Replaced,
            Err(error) => ReplaceItemOutcome::Failed {
                error: format!("closed file save failed: {error}"),
            },
        }
    }
}
