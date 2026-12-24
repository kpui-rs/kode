// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded session state and explicit crash or external-change recovery prompts.

use std::sync::{Arc, Mutex, MutexGuard};

use super::dock::is_session_panel;

/// Versioned session JSONC codec and v1-to-v2 panel migration.
pub mod migrate;

/// Maximum open tabs stored in one session snapshot.
pub const MAX_SESSION_TABS: usize = 4096;
/// Maximum split entries stored in one session snapshot.
pub const MAX_SESSION_SPLITS: usize = 64;
/// Maximum unsaved or externally changed recovery records.
pub const MAX_RECOVERY_ENTRIES: usize = 256;

/// Reason a dirty document needs user attention during session recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RecoveryReason {
    /// The previous process ended before the document was saved.
    Crash,
    /// The file changed outside the workbench after its base revision was read.
    ExternalChange,
}

/// A dirty document snapshot with enough revision data to avoid false clean state.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RecoveryEntry {
    document_id: String,
    path: String,
    saved_revision: u64,
    current_revision: u64,
    reason: RecoveryReason,
}

impl RecoveryEntry {
    /// Creates a dirty recovery entry with monotonic revision values.
    pub fn new(
        document_id: impl Into<String>,
        path: impl Into<String>,
        saved_revision: u64,
        current_revision: u64,
        reason: RecoveryReason,
    ) -> Result<Self, SessionError> {
        let document_id = document_id.into();
        let path = path.into();
        if document_id.is_empty() || path.is_empty() || saved_revision >= current_revision {
            return Err(SessionError::InvalidRecoveryEntry);
        }
        Ok(Self {
            document_id,
            path,
            saved_revision,
            current_revision,
            reason,
        })
    }

    /// Returns the stable document identifier.
    #[must_use]
    pub fn document_id(&self) -> &str {
        &self.document_id
    }

    /// Returns the persisted path spelling.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Returns the revision last known to be saved.
    #[must_use]
    pub const fn saved_revision(&self) -> u64 {
        self.saved_revision
    }

    /// Returns the latest dirty revision captured by the session.
    #[must_use]
    pub const fn current_revision(&self) -> u64 {
        self.current_revision
    }

    /// Returns the reason for asking the user to recover or reconcile this document.
    #[must_use]
    pub const fn reason(&self) -> RecoveryReason {
        self.reason
    }
}

/// A persisted dock split share used when rebuilding the workbench layout.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SessionSplit {
    panel_id: String,
    ratio: f64,
}

impl SessionSplit {
    /// Creates a split entry with a known or migratable panel id and a finite positive ratio.
    pub fn new(panel_id: impl Into<String>, ratio: f64) -> Result<Self, SessionError> {
        let panel_id = panel_id.into();
        if panel_id.is_empty() || !is_session_panel(&panel_id) || !valid_ratio(ratio) {
            return Err(SessionError::InvalidSplit);
        }
        Ok(Self { panel_id, ratio })
    }

    /// Returns the persistent panel id.
    #[must_use]
    pub fn panel_id(&self) -> &str {
        &self.panel_id
    }

    /// Returns the split ratio.
    #[must_use]
    pub const fn ratio(&self) -> f64 {
        self.ratio
    }

    /// Returns whether this slot is an explicit or unavailable-panel placeholder.
    #[must_use]
    pub fn is_placeholder_panel(&self) -> bool {
        super::dock::is_placeholder_panel(&self.panel_id)
            || !super::dock::is_known_panel(&self.panel_id)
    }
}

/// Versioned session state; fields are validated before serialization or publication.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct SessionSnapshot {
    open_tabs: Vec<String>,
    active_panel: Option<String>,
    split_layout: Vec<SessionSplit>,
    dirty_recovery: Vec<RecoveryEntry>,
}

impl SessionSnapshot {
    /// Creates a complete snapshot and validates collection bounds and stable identities.
    pub fn new(
        open_tabs: Vec<String>,
        active_panel: Option<String>,
        split_layout: Vec<SessionSplit>,
        dirty_recovery: Vec<RecoveryEntry>,
    ) -> Result<Self, SessionError> {
        Self::validate_parts(&open_tabs, &split_layout, &dirty_recovery)?;
        if open_tabs.iter().any(String::is_empty) {
            return Err(SessionError::InvalidIdentity);
        }
        let (active_panel, split_layout) = migrate::normalize_layout(active_panel, split_layout)?;
        Ok(Self {
            open_tabs,
            active_panel,
            split_layout,
            dirty_recovery,
        })
    }

    /// Returns tab paths in their persisted order.
    #[must_use]
    pub fn open_tabs(&self) -> &[String] {
        &self.open_tabs
    }

    /// Returns the active panel id, when one was selected.
    #[must_use]
    pub fn active_panel(&self) -> Option<&str> {
        self.active_panel.as_deref()
    }

    /// Returns split layout data in serialization order.
    #[must_use]
    pub fn split_layout(&self) -> &[SessionSplit] {
        &self.split_layout
    }

    /// Returns captured dirty document recovery entries.
    #[must_use]
    pub fn dirty_recovery(&self) -> &[RecoveryEntry] {
        &self.dirty_recovery
    }

    /// Shares collection bounds across constructor and serializer paths.
    pub(super) fn validate_parts(
        tabs: &[String],
        splits: &[SessionSplit],
        recovery: &[RecoveryEntry],
    ) -> Result<(), SessionError> {
        if tabs.len() > MAX_SESSION_TABS {
            return Err(SessionError::TabCountExceeded);
        }
        if splits.len() > MAX_SESSION_SPLITS {
            return Err(SessionError::SplitCountExceeded);
        }
        if recovery.len() > MAX_RECOVERY_ENTRIES {
            return Err(SessionError::RecoveryCountExceeded);
        }
        Ok(())
    }
}

/// Thread-safe in-memory session store with parse-before-replace loading semantics.
#[derive(Clone, Debug, Default)]
pub struct SessionStore {
    snapshot: Arc<Mutex<SessionSnapshot>>,
}

impl SessionStore {
    /// Returns an owned immutable copy of the current session.
    #[must_use]
    pub fn snapshot(&self) -> SessionSnapshot {
        lock(&self.snapshot).clone()
    }

    /// Serializes the currently committed session snapshot.
    pub fn save_text(&self) -> Result<String, SessionError> {
        lock(&self.snapshot).to_jsonc()
    }

    /// Parses the complete candidate before replacing the stored session.
    pub fn load_text(&self, source: &str) -> Result<(), SessionError> {
        let candidate = SessionSnapshot::from_jsonc(source)?;
        *lock(&self.snapshot) = candidate;
        Ok(())
    }

    /// Replaces the live snapshot after validating its collection budgets.
    pub fn replace(&self, snapshot: SessionSnapshot) -> Result<(), SessionError> {
        SessionSnapshot::validate_parts(
            &snapshot.open_tabs,
            &snapshot.split_layout,
            &snapshot.dirty_recovery,
        )?;
        *lock(&self.snapshot) = snapshot;
        Ok(())
    }
}

/// User-facing recovery prompt data derived from a validated session snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RecoveryPrompt {
    document_id: String,
    path: String,
    reason: RecoveryReason,
}

impl RecoveryPrompt {
    /// Returns the document id requiring user attention.
    #[must_use]
    pub fn document_id(&self) -> &str {
        &self.document_id
    }

    /// Returns the path displayed in the prompt.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Returns whether the prompt concerns a crash or an external edit.
    #[must_use]
    pub const fn reason(&self) -> RecoveryReason {
        self.reason
    }
}

/// Builds explicit, non-destructive prompts for crash and external-change recovery.
#[derive(Clone, Copy, Debug, Default)]
pub struct RecoveryManager;

impl RecoveryManager {
    /// Produces one prompt per dirty recovery entry and never marks an entry as saved.
    #[must_use]
    pub fn prompts(&self, snapshot: &SessionSnapshot) -> Vec<RecoveryPrompt> {
        snapshot
            .dirty_recovery()
            .iter()
            .map(|entry| RecoveryPrompt {
                document_id: entry.document_id.clone(),
                path: entry.path.clone(),
                reason: entry.reason,
            })
            .collect()
    }
}

/// Invalid or oversized persisted session data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionError {
    /// JSONC syntax failed before any state replacement.
    Parse(super::jsonc::JsoncError),
    /// The JSON value does not have the required session shape.
    InvalidShape,
    /// The data uses an unsupported session version.
    UnsupportedVersion,
    /// A required string, integer, or object field has the wrong type.
    InvalidField,
    /// A stable tab or active panel identity is empty or runtime-scoped.
    InvalidIdentity,
    /// A recovery record has empty ids or reversed revision numbers.
    InvalidRecoveryEntry,
    /// A split has an empty panel id or invalid ratio.
    InvalidSplit,
    /// Too many tabs were stored.
    TabCountExceeded,
    /// Too many split entries were stored.
    SplitCountExceeded,
    /// Too many recovery records were stored.
    RecoveryCountExceeded,
}

impl std::fmt::Display for SessionError {
    /// Formats session failures without including persisted document content.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "invalid session data: {self:?}")
    }
}

impl std::error::Error for SessionError {}

/// Checks the finite normalized share invariant shared by public and migrated splits.
pub(super) const fn valid_ratio(ratio: f64) -> bool {
    ratio.is_finite() && ratio > 0.0 && ratio <= 1.0
}

/// Recovers a poisoned local mutex while keeping the last valid snapshot available.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
#[path = "session/tests.rs"]
mod tests;
