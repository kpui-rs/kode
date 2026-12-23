// @author kongweiguang
#![deny(unsafe_code)]

//! Versioned contribution snapshots with validate-before-publish replacement.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard};

use super::identity::OwnerId;

/// A frozen kind of contribution accepted by the workbench host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContributionKind {
    /// A declarative theme definition.
    Theme,
    /// A declarative key binding set.
    Keymap,
    /// A mode-aware input mapping.
    ModalMapping,
    /// A syntax or language definition.
    LanguageDefinition,
    /// A code snippet collection.
    Snippet,
    /// A language server descriptor.
    LspDescriptor,
    /// A formatter descriptor.
    Formatter,
    /// A runnable task descriptor.
    Task,
    /// A validated docking layout preset.
    DockPreset,
}

/// Trust state attached to executable contributions at publication time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContributionTrust {
    /// The workspace was explicitly trusted by the user.
    Trusted,
    /// Executable behavior remains blocked until the workspace is trusted.
    Untrusted,
}

/// One contribution payload and the trust state captured at publication time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contribution<T> {
    key: String,
    owner: OwnerId,
    kind: ContributionKind,
    executable: bool,
    trust: ContributionTrust,
    payload: T,
}

impl<T> Contribution<T> {
    /// Creates a contribution with explicit executable and workspace-trust facts.
    #[must_use]
    pub fn new(
        key: impl Into<String>,
        owner: OwnerId,
        kind: ContributionKind,
        executable: bool,
        trust: ContributionTrust,
        payload: T,
    ) -> Self {
        Self {
            key: key.into(),
            owner,
            kind,
            executable,
            trust,
            payload,
        }
    }

    /// Returns the stable contribution key.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Returns the registering owner.
    #[must_use]
    pub const fn owner(&self) -> OwnerId {
        self.owner
    }

    /// Returns the contribution family.
    #[must_use]
    pub const fn kind(&self) -> ContributionKind {
        self.kind
    }

    /// Returns whether activation can execute external code.
    #[must_use]
    pub const fn is_executable(&self) -> bool {
        self.executable
    }

    /// Returns the workspace trust snapshot associated with this candidate.
    #[must_use]
    pub const fn workspace_is_trusted(&self) -> bool {
        matches!(self.trust, ContributionTrust::Trusted)
    }

    /// Returns the contribution payload.
    #[must_use]
    pub const fn payload(&self) -> &T {
        &self.payload
    }
}

/// An immutable, versioned set of active contributions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContributionSnapshot<T> {
    generation: u64,
    contributions: Arc<[Contribution<T>]>,
}

impl<T> ContributionSnapshot<T> {
    /// Returns the generation number of this published set.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns contributions in deterministic publication order.
    #[must_use]
    pub fn contributions(&self) -> &[Contribution<T>] {
        &self.contributions
    }
}

/// Failure while preparing or publishing a contribution generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContributionError {
    /// The candidate was based on an already replaced generation.
    StaleGeneration,
    /// Two candidate records use the same stable contribution key.
    DuplicateKey,
    /// Candidate validation rejected the proposed generation.
    InvalidCandidate(String),
    /// The monotonic generation counter cannot advance.
    GenerationExhausted,
}

/// Atomic contribution registry; failed candidates leave the current snapshot intact.
#[derive(Debug)]
pub struct ContributionRegistry<T> {
    current: Mutex<Arc<ContributionSnapshot<T>>>,
}

impl<T> Default for ContributionRegistry<T> {
    /// Creates an empty generation-zero registry.
    fn default() -> Self {
        Self {
            current: Mutex::new(Arc::new(ContributionSnapshot {
                generation: 0,
                contributions: Arc::from([]),
            })),
        }
    }
}

impl<T> ContributionRegistry<T> {
    /// Returns an owned handle to the current immutable generation.
    #[must_use]
    pub fn snapshot(&self) -> Arc<ContributionSnapshot<T>> {
        Arc::clone(&lock(&self.current))
    }

    /// Validates and atomically publishes a complete candidate based on `expected_generation`.
    pub fn publish_candidate(
        &self,
        expected_generation: u64,
        candidate: Vec<Contribution<T>>,
        validate: impl FnOnce(&[Contribution<T>]) -> Result<(), String>,
    ) -> Result<u64, ContributionError> {
        let mut current = lock(&self.current);
        if current.generation != expected_generation {
            return Err(ContributionError::StaleGeneration);
        }
        let mut keys = BTreeSet::new();
        if candidate.iter().any(|item| !keys.insert(item.key.clone())) {
            return Err(ContributionError::DuplicateKey);
        }
        validate(&candidate).map_err(ContributionError::InvalidCandidate)?;
        let generation = current
            .generation
            .checked_add(1)
            .ok_or(ContributionError::GenerationExhausted)?;
        *current = Arc::new(ContributionSnapshot {
            generation,
            contributions: Arc::from(candidate),
        });
        Ok(generation)
    }
}

/// Recovers a poisoned mutex while preserving the last published generation.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirms a failed validation cannot replace the last valid generation.
    #[test]
    fn failed_candidate_preserves_previous_generation() {
        let registry = ContributionRegistry::default();
        let valid = Contribution::new(
            "theme.dark",
            OwnerId::new(1),
            ContributionKind::Theme,
            false,
            ContributionTrust::Trusted,
            "dark",
        );
        assert_eq!(
            registry.publish_candidate(0, vec![valid], |_| Ok(())),
            Ok(1)
        );
        let previous = registry.snapshot();
        let invalid = Contribution::new(
            "task.build",
            OwnerId::new(2),
            ContributionKind::Task,
            true,
            ContributionTrust::Untrusted,
            "cargo build",
        );
        assert!(invalid.is_executable());
        assert!(!invalid.workspace_is_trusted());
        assert_eq!(
            registry.publish_candidate(1, vec![invalid], |_| Err("schema rejected".to_owned())),
            Err(ContributionError::InvalidCandidate(
                "schema rejected".to_owned()
            ))
        );
        let current = registry.snapshot();
        assert_eq!(current.generation(), 1);
        assert_eq!(current.contributions(), previous.contributions());
        assert!(!current.contributions()[0].is_executable());
    }
}
