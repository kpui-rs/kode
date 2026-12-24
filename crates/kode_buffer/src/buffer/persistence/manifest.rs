// @author kongweiguang
#![deny(unsafe_code)]

//! Recovery stream manifests, durable intents, and per-user path resolution.

mod codec;
mod paths;
mod write;

use std::path::PathBuf;

use crate::buffer::mmap_paged::FileFingerprint;
use crate::{DocumentRevision, HistoryStateId};

pub(crate) use self::codec::{
    decode_discard_intent, decode_save_intent, encode_discard_intent, encode_save_intent,
    read_manifest,
};
#[cfg(test)]
pub(super) use self::codec::{decode_manifest, encode_manifest};
pub use self::paths::{RecoveryPaths, default_recovery_root, recovery_root_with, workspace_hash};
pub(crate) use self::write::{
    ManifestWriteError, ManifestWriteOptions, ManifestWritePhase, write_manifest,
    write_manifest_with_options,
};

use super::recovery_id::RecoveryId;

/// Bound on retained quarantined-generation identities.
pub(crate) const MAX_QUARANTINED_GENERATIONS: usize = 64;

/// Monotonic identity of one save attempt within a recovery stream.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SaveOperationId(u64);

impl SaveOperationId {
    /// Constructs an operation identity from its raw sequence number.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw operation sequence number.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns the next operation identity without wrapping.
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }
}

/// Monotonic generation number encoded in every generation journal filename.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WalGeneration(u64);

impl WalGeneration {
    /// First generation created for a new recovery stream.
    pub const FIRST: Self = Self(1);

    /// Constructs a generation from a nonzero raw number.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw generation number.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns the next generation without wrapping.
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }
}

/// Streaming content identity captured before and after file publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentDigest {
    hash: u64,
    length: u64,
}

impl ContentDigest {
    /// Constructs a digest from its streaming hash and exact byte length.
    #[must_use]
    pub const fn new(hash: u64, length: u64) -> Self {
        Self { hash, length }
    }

    /// Returns the streaming content hash.
    #[must_use]
    pub const fn hash(self) -> u64 {
        self.hash
    }

    /// Returns the exact content length.
    #[must_use]
    pub const fn length(self) -> u64 {
        self.length
    }
}

/// Durable description of a save that may cross the file replacement boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveIntent {
    recovery_id: RecoveryId,
    operation: SaveOperationId,
    old_baseline: Option<FileFingerprint>,
    saved_rev: DocumentRevision,
    saved_history_state: HistoryStateId,
    expected_digest: ContentDigest,
    expected_identity: Option<FileFingerprint>,
    old_generation: WalGeneration,
}

impl SaveIntent {
    /// Captures all identity and revision data required before file publication.
    #[must_use]
    pub const fn new(
        recovery_id: RecoveryId,
        operation: SaveOperationId,
        old_baseline: Option<FileFingerprint>,
        saved_rev: DocumentRevision,
        saved_history_state: HistoryStateId,
        expected_digest: ContentDigest,
        old_generation: WalGeneration,
    ) -> Self {
        Self {
            recovery_id,
            operation,
            old_baseline,
            saved_rev,
            saved_history_state,
            expected_digest,
            expected_identity: None,
            old_generation,
        }
    }

    /// Adds the revalidated post-publication file identity when it becomes known.
    #[must_use]
    pub const fn with_expected_identity(mut self, identity: FileFingerprint) -> Self {
        self.expected_identity = Some(identity);
        self
    }

    #[must_use]
    /// Returns the stream identity.
    pub const fn recovery_id(&self) -> RecoveryId {
        self.recovery_id
    }
    #[must_use]
    /// Returns the save operation identity.
    pub const fn save_operation_id(&self) -> SaveOperationId {
        self.operation
    }
    #[must_use]
    /// Returns the baseline against which the save started.
    pub const fn old_baseline(&self) -> Option<FileFingerprint> {
        self.old_baseline
    }
    #[must_use]
    /// Returns the revision contained in the published file.
    pub const fn saved_rev(&self) -> DocumentRevision {
        self.saved_rev
    }
    #[must_use]
    /// Alias for `saved_rev` using the buffer API terminology.
    pub const fn saved_revision(&self) -> DocumentRevision {
        self.saved_rev
    }
    #[must_use]
    /// Returns the exact history savepoint pinned by this save.
    pub const fn saved_history_state(&self) -> HistoryStateId {
        self.saved_history_state
    }
    #[must_use]
    /// Returns the expected published content digest.
    pub const fn expected_digest(&self) -> ContentDigest {
        self.expected_digest
    }
    #[must_use]
    /// Returns the revalidated published identity when available.
    pub const fn expected_identity(&self) -> Option<FileFingerprint> {
        self.expected_identity
    }
    #[must_use]
    /// Returns the generation that must remain until manifest rotation completes.
    pub const fn old_generation(&self) -> WalGeneration {
        self.old_generation
    }
}

/// Durable barrier preventing discarded edits from being resurrected by cleanup crashes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscardIntent {
    recovery_id: RecoveryId,
    operation: SaveOperationId,
    generation: WalGeneration,
    saved_rev: DocumentRevision,
    saved_history_state: HistoryStateId,
}

impl DiscardIntent {
    /// Captures the stream and clean baseline being restored by an explicit discard.
    #[must_use]
    pub const fn new(
        recovery_id: RecoveryId,
        operation: SaveOperationId,
        generation: WalGeneration,
        saved_rev: DocumentRevision,
        saved_history_state: HistoryStateId,
    ) -> Self {
        Self {
            recovery_id,
            operation,
            generation,
            saved_rev,
            saved_history_state,
        }
    }

    #[must_use]
    /// Returns the stream identity.
    pub const fn recovery_id(&self) -> RecoveryId {
        self.recovery_id
    }
    #[must_use]
    /// Returns the discard operation identity.
    pub const fn save_operation_id(&self) -> SaveOperationId {
        self.operation
    }
    #[must_use]
    /// Returns the generation covered by this discard barrier.
    pub const fn generation(&self) -> WalGeneration {
        self.generation
    }
    #[must_use]
    /// Returns the clean revision to retain.
    pub const fn saved_rev(&self) -> DocumentRevision {
        self.saved_rev
    }
    #[must_use]
    /// Returns the clean history savepoint to retain.
    pub const fn saved_history_state(&self) -> HistoryStateId {
        self.saved_history_state
    }
}

/// Atomically published description of the currently valid recovery generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryManifest {
    recovery_id: RecoveryId,
    active_generation: WalGeneration,
    baseline: Option<FileFingerprint>,
    saved_rev: DocumentRevision,
    saved_history_state: HistoryStateId,
    saved_digest: Option<ContentDigest>,
    pending_save: Option<SaveIntent>,
    previous_save: Option<SaveIntent>,
    quarantined_generations: Vec<u64>,
    discard: Option<DiscardIntent>,
    supersedes_recovery_id: Option<RecoveryId>,
}

impl RecoveryManifest {
    /// Creates the initial manifest for a newly locked stream.
    #[must_use]
    pub const fn new(recovery_id: RecoveryId, baseline: Option<FileFingerprint>) -> Self {
        Self {
            recovery_id,
            active_generation: WalGeneration::FIRST,
            baseline,
            saved_rev: DocumentRevision::INITIAL,
            saved_history_state: HistoryStateId::INITIAL,
            saved_digest: None,
            pending_save: None,
            previous_save: None,
            quarantined_generations: Vec::new(),
            discard: None,
            supersedes_recovery_id: None,
        }
    }

    /// Creates a manifest at an explicitly recovered revision and history savepoint.
    #[must_use]
    pub const fn at_savepoint(
        recovery_id: RecoveryId,
        baseline: Option<FileFingerprint>,
        active_generation: WalGeneration,
        saved_rev: DocumentRevision,
        saved_history_state: HistoryStateId,
    ) -> Self {
        Self {
            recovery_id,
            active_generation,
            baseline,
            saved_rev,
            saved_history_state,
            saved_digest: None,
            pending_save: None,
            previous_save: None,
            quarantined_generations: Vec::new(),
            discard: None,
            supersedes_recovery_id: None,
        }
    }

    #[must_use]
    /// Returns the exclusive stream identity.
    pub const fn recovery_id(&self) -> RecoveryId {
        self.recovery_id
    }
    #[must_use]
    /// Returns the only generation that cleanup may treat as active.
    pub const fn active_generation(&self) -> WalGeneration {
        self.active_generation
    }
    #[must_use]
    /// Returns the file identity against which the active generation replays.
    pub const fn baseline(&self) -> Option<FileFingerprint> {
        self.baseline
    }
    #[must_use]
    /// Returns the revision already confirmed in the baseline file.
    pub const fn saved_rev(&self) -> DocumentRevision {
        self.saved_rev
    }
    #[must_use]
    /// Returns the history identity already confirmed in the baseline file.
    pub const fn saved_history_state(&self) -> HistoryStateId {
        self.saved_history_state
    }
    #[must_use]
    /// Returns the confirmed baseline content digest when available.
    pub const fn saved_digest(&self) -> Option<ContentDigest> {
        self.saved_digest
    }
    #[must_use]
    /// Returns the save lineage used by the active generation.
    pub const fn previous_save(&self) -> Option<&SaveIntent> {
        self.previous_save.as_ref()
    }

    /// Returns the damaged generation preserved for diagnosis.
    pub fn quarantined_generation(&self) -> Option<WalGeneration> {
        self.quarantined_generations
            .last()
            .copied()
            .map(WalGeneration::new)
    }

    /// Returns all bounded, deduplicated generations retained as damaged artifacts.
    #[must_use]
    pub fn quarantined_generations(&self) -> &[u64] {
        &self.quarantined_generations
    }

    /// Returns a save intent whose publication or rotation may be incomplete.
    pub const fn pending_save(&self) -> Option<&SaveIntent> {
        self.pending_save.as_ref()
    }
    #[must_use]
    /// Returns the durable explicit-discard barrier when present.
    pub const fn discard(&self) -> Option<&DiscardIntent> {
        self.discard.as_ref()
    }
    #[must_use]
    /// Returns the predecessor lineage durably superseded by this manifest.
    pub const fn supersedes_recovery_id(&self) -> Option<RecoveryId> {
        self.supersedes_recovery_id
    }
    /// Returns a copy marking `predecessor` as durably superseded by this stream.
    #[must_use]
    pub const fn with_supersedes_recovery_id(mut self, predecessor: RecoveryId) -> Self {
        self.supersedes_recovery_id = Some(predecessor);
        self
    }

    /// Returns a copy with a durable pending save intent.
    #[must_use]
    pub fn with_pending_save(mut self, intent: SaveIntent) -> Self {
        self.pending_save = Some(intent);
        self
    }

    /// Returns a copy with the post-publication identity added to its pending intent.
    #[must_use]
    pub fn with_expected_identity(mut self, identity: FileFingerprint) -> Self {
        if let Some(intent) = self.pending_save.take() {
            self.pending_save = Some(intent.with_expected_identity(identity));
        }
        self
    }

    /// Returns a copy pointing to a fully written and verified new generation.
    #[must_use]
    pub fn with_rotation(
        mut self,
        generation: WalGeneration,
        baseline: Option<FileFingerprint>,
        saved_rev: DocumentRevision,
        saved_history_state: HistoryStateId,
        saved_digest: ContentDigest,
    ) -> Self {
        self.active_generation = generation;
        self.baseline = baseline;
        self.saved_rev = saved_rev;
        self.saved_history_state = saved_history_state;
        self.saved_digest = Some(saved_digest);
        self.previous_save = self.pending_save.take();
        self
    }

    /// Returns a copy pointing to a rebuilt generation and quarantines the damaged one.
    #[must_use]
    pub fn with_rebuilt_generation(
        mut self,
        generation: WalGeneration,
        quarantined: WalGeneration,
        saved_digest: ContentDigest,
    ) -> Self {
        self.active_generation = generation;
        self.saved_digest = Some(saved_digest);
        self.pending_save = None;
        self.previous_save = None;
        let raw = quarantined.raw();
        if !self.quarantined_generations.contains(&raw) {
            self.quarantined_generations.push(raw);
        }
        let excess = self
            .quarantined_generations
            .len()
            .saturating_sub(MAX_QUARANTINED_GENERATIONS);
        if excess > 0 {
            self.quarantined_generations.drain(..excess);
        }
        self
    }

    /// Returns a copy with a durable explicit-discard barrier.
    #[must_use]
    pub fn with_discard(mut self, intent: DiscardIntent) -> Self {
        self.discard = Some(intent);
        self.pending_save = None;
        self
    }
}

/// Structured result of inspecting recovery state without modifying it.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecoveryStatus {
    /// No recovery replay is required.
    Clean,
    /// A valid generation can be replayed.
    RecoveryAvailable {
        /// Selected generation.
        generation: WalGeneration,
        /// Newest revision in that generation.
        revision: DocumentRevision,
    },
    /// A legacy journal requires an explicit user migration decision.
    LegacyV2ConfirmationRequired {
        /// Preserved legacy journal path.
        path: PathBuf,
    },
    /// Another live process owns the stream lock.
    StreamLocked {
        /// Contended lock path.
        path: PathBuf,
    },
    /// An explicit discard barrier suppresses all older journal records.
    Discarded {
        /// Generation covered by the discard.
        generation: WalGeneration,
    },
}

/// Returns the manifest path for callers that already resolved recovery paths.
#[must_use]
pub fn manifest_path(paths: &RecoveryPaths) -> PathBuf {
    paths.manifest_path()
}
