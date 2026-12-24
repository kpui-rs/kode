// @author kongweiguang

//! Regression coverage for the Wave 3 search and replace rework.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use kode_buffer::{ByteOffset, EditTransaction, LineEnding, TextEncoding, UndoTree};

use crate::search::{
    DiskFingerprint, EncodingMeta, RegistryReplaceGuard, ReplaceAllExecutor, ReplaceItemOutcome,
    ReplaceOwnerGuard, ReplacePlanItem, SourceKind, StaleReason,
};
use crate::services::document::{DocumentRegistry, ResourceId};
use crate::services::identity::DocumentId;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

/// Owns a unique temporary directory and removes it after all registry owners are dropped.
struct TestDir(PathBuf);

impl TestDir {
    /// Creates an isolated fixture directory without relying on wall-clock uniqueness.
    fn new(label: &str) -> Self {
        let serial = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-c4rw-{label}-{}-{serial}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|error| panic!("temp dir failed: {error}"));
        Self(path)
    }

    /// Returns the fixture root.
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    /// Removes only this test's uniquely owned directory.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Locks a registry with a test-specific panic instead of production unwrap usage.
fn registry_lock(registry: &Arc<Mutex<DocumentRegistry>>) -> MutexGuard<'_, DocumentRegistry> {
    registry
        .lock()
        .unwrap_or_else(|_| panic!("document registry lock poisoned"))
}

/// Builds UTF-8 encoding metadata shared by the fixtures.
fn utf8_meta() -> EncodingMeta {
    EncodingMeta {
        encoding: TextEncoding::Utf8,
        has_bom: false,
        line_ending: LineEnding::Lf,
    }
}

/// Builds a closed-file plan item with a captured content-strengthened fingerprint.
fn closed_item(
    path: &Path,
    fingerprint: DiskFingerprint,
    range: Range<u64>,
    expected: &str,
    replacement: &str,
) -> ReplacePlanItem {
    ReplacePlanItem {
        workspace_generation: 1,
        resource_id: ResourceId::new(42),
        source_kind: SourceKind::ClosedFile,
        document_id: None,
        document_revision: None,
        source_generation: None,
        disk_fingerprint: Some(fingerprint),
        encoding_meta: utf8_meta(),
        utf8_range: range,
        expected_text: String::from(expected),
        replacement_text: String::from(replacement),
        path: path.to_path_buf(),
        relative_path: String::from("fixture.txt"),
    }
}

/// Builds an open-document plan item tied to the current registry revision.
fn open_item(
    document_id: DocumentId,
    resource_id: ResourceId,
    revision: u64,
    source_generation: u64,
    range: Range<u64>,
) -> ReplacePlanItem {
    ReplacePlanItem {
        workspace_generation: 1,
        resource_id,
        source_kind: SourceKind::OpenDocument,
        document_id: Some(document_id),
        document_revision: Some(revision),
        source_generation: Some(source_generation),
        disk_fingerprint: None,
        encoding_meta: utf8_meta(),
        utf8_range: range,
        expected_text: String::from("needle"),
        replacement_text: String::from("replaced"),
        path: PathBuf::new(),
        relative_path: String::from("open.txt"),
    }
}

/// Creates an open document with one recorded typing transaction.
fn open_history_fixture() -> (
    Arc<Mutex<DocumentRegistry>>,
    DocumentId,
    ResourceId,
    UndoTree,
) {
    let registry = Arc::new(Mutex::new(DocumentRegistry::new()));
    let (document_id, resource_id) = {
        let mut registry = registry_lock(&registry);
        let open = registry
            .open_untitled(1, "original needle")
            .unwrap_or_else(|error| panic!("open fixture failed: {error}"));
        (open.document_id(), open.resource_id())
    };
    let mut history = UndoTree::new();
    {
        let mut registry = registry_lock(&registry);
        let entry = registry
            .document_mut(document_id)
            .unwrap_or_else(|| panic!("missing open fixture"));
        let transaction = EditTransaction::single(
            entry.buffer().revision(),
            ByteOffset(0),
            ByteOffset(0),
            "typed ",
        );
        history
            .apply(entry.buffer_mut(), transaction)
            .unwrap_or_else(|error| panic!("typing failed: {error}"));
    }
    (registry, document_id, resource_id, history)
}

#[test]
fn open_replace_all_preserves_prior_undo_history() {
    let (registry, document_id, resource_id, mut history) = open_history_fixture();
    let (revision, source_generation, text) = {
        let registry = registry_lock(&registry);
        let entry = registry
            .document(document_id)
            .unwrap_or_else(|| panic!("missing open fixture"));
        (
            entry.buffer().revision().raw(),
            entry.buffer().source_generation().raw(),
            entry
                .buffer()
                .read_text()
                .unwrap_or_else(|error| panic!("read fixture failed: {error}")),
        )
    };
    let start = text
        .find("needle")
        .unwrap_or_else(|| panic!("needle missing from fixture"));
    let start = u64::try_from(start).unwrap_or(u64::MAX);
    let item = open_item(
        document_id,
        resource_id,
        revision,
        source_generation,
        start..start + 6,
    );
    let guard = RegistryReplaceGuard::new(Arc::clone(&registry), 1);
    let executor = ReplaceAllExecutor::new(&guard, Arc::clone(&registry));
    let report = executor.execute_with_history(&[item], &mut history);
    assert_eq!(
        report.replaced_count(),
        1,
        "open replacement failed: {:?}",
        report.outcomes
    );

    let mut registry = registry_lock(&registry);
    let entry = registry
        .document_mut(document_id)
        .unwrap_or_else(|| panic!("missing open fixture"));
    assert_eq!(
        entry
            .buffer()
            .read_text()
            .unwrap_or_else(|error| panic!("read replaced text failed: {error}")),
        "typed original replaced"
    );
    assert!(
        history
            .undo(entry.buffer_mut())
            .unwrap_or_else(|error| panic!("replace undo failed: {error}")),
        "replace-all must create an undo entry"
    );
    assert_eq!(
        entry
            .buffer()
            .read_text()
            .unwrap_or_else(|error| panic!("read pre-replace text failed: {error}")),
        "typed original needle"
    );
    assert!(
        history
            .undo(entry.buffer_mut())
            .unwrap_or_else(|error| panic!("typing undo failed: {error}")),
        "prior typing history must remain usable"
    );
    assert_eq!(
        entry
            .buffer()
            .read_text()
            .unwrap_or_else(|error| panic!("read original text failed: {error}")),
        "original needle"
    );
}

#[test]
fn same_size_replacement_file_is_stale_and_untouched() {
    let dir = TestDir::new("fingerprint");
    let path = dir.path().join("fixture.txt");
    let original = b"alpha needle omega\n";
    let replacement = b"alpha needle OMEGA\n";
    assert_eq!(original.len(), replacement.len());
    std::fs::write(&path, original).unwrap_or_else(|error| panic!("fixture write failed: {error}"));
    let fingerprint = DiskFingerprint::capture(&path)
        .unwrap_or_else(|error| panic!("fingerprint capture failed: {error}"));
    std::fs::write(&path, replacement)
        .unwrap_or_else(|error| panic!("replacement write failed: {error}"));

    let registry = Arc::new(Mutex::new(DocumentRegistry::new()));
    let guard = RegistryReplaceGuard::new(Arc::clone(&registry), 1);
    let executor = ReplaceAllExecutor::new(&guard, Arc::clone(&registry));
    let item = closed_item(&path, fingerprint, 6..12, "needle", "coded");
    let report = executor.execute(&[item]);
    assert!(
        matches!(
            report.outcomes[0].1,
            ReplaceItemOutcome::Stale {
                reason: StaleReason::FingerprintMismatch
            }
        ),
        "same-size content replacement must be stale: {:?}",
        report.outcomes
    );
    assert_eq!(
        std::fs::read(&path).unwrap_or_else(|error| panic!("fixture read failed: {error}")),
        replacement
    );
}

/// Simulates an owner transition between the executor's preflight and locked validation.
struct RacingGuard {
    registry: Arc<Mutex<DocumentRegistry>>,
    path: PathBuf,
    triggered: AtomicBool,
}

impl ReplaceOwnerGuard for RacingGuard {
    /// Opens and dirties the target once, then deliberately reports the old preflight as valid.
    fn verify_item(&self, _item: &ReplacePlanItem) -> Result<(), StaleReason> {
        if !self.triggered.swap(true, Ordering::AcqRel) {
            let mut registry = registry_lock(&self.registry);
            let open = registry
                .open_file(&self.path, "fixture.txt")
                .unwrap_or_else(|error| panic!("race open failed: {error}"));
            let entry = registry
                .document_mut(open.document_id())
                .unwrap_or_else(|| panic!("race document missing"));
            entry
                .buffer_mut()
                .apply_edit(ByteOffset(0), ByteOffset(0), "dirty ")
                .unwrap_or_else(|error| panic!("race edit failed: {error}"));
        }
        Ok(())
    }

    /// Returns the generation shared by the fixture plan.
    fn workspace_generation(&self) -> u64 {
        1
    }
}

#[test]
fn closed_to_open_dirty_during_verification_is_stale() {
    let dir = TestDir::new("race");
    let path = dir.path().join("fixture.txt");
    let original = b"alpha needle omega\n";
    std::fs::write(&path, original).unwrap_or_else(|error| panic!("fixture write failed: {error}"));
    let fingerprint = DiskFingerprint::capture(&path)
        .unwrap_or_else(|error| panic!("fingerprint capture failed: {error}"));
    let registry = Arc::new(Mutex::new(DocumentRegistry::new()));
    let guard = RacingGuard {
        registry: Arc::clone(&registry),
        path: path.clone(),
        triggered: AtomicBool::new(false),
    };
    let executor = ReplaceAllExecutor::new(&guard, Arc::clone(&registry));
    let item = closed_item(&path, fingerprint, 6..12, "needle", "coded");

    let report = executor.execute(&[item]);
    assert!(
        matches!(
            report.outcomes[0].1,
            ReplaceItemOutcome::Stale {
                reason: StaleReason::ClosedToOpenDirty | StaleReason::OwnerUnresolved
            }
        ),
        "owner transition must invalidate the plan: {:?}",
        report.outcomes
    );
    assert_eq!(
        std::fs::read(&path).unwrap_or_else(|error| panic!("fixture read failed: {error}")),
        original
    );
}
