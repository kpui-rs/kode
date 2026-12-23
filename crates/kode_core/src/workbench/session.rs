// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded session persistence and explicit crash or external-change recovery prompts.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard};

use super::dock::is_known_panel;
use super::jsonc::{JsonValue, JsonValueKind, JsoncParser};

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
    /// Creates a split entry with a known panel id and a finite positive ratio.
    pub fn new(panel_id: impl Into<String>, ratio: f64) -> Result<Self, SessionError> {
        let panel_id = panel_id.into();
        if panel_id.is_empty()
            || !is_known_panel(&panel_id)
            || !ratio.is_finite()
            || ratio <= 0.0
            || ratio > 1.0
        {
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
}

/// Version-one session state; fields are validated before serialization or publication.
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
        if open_tabs.len() > MAX_SESSION_TABS {
            return Err(SessionError::TabCountExceeded);
        }
        if split_layout.len() > MAX_SESSION_SPLITS {
            return Err(SessionError::SplitCountExceeded);
        }
        if dirty_recovery.len() > MAX_RECOVERY_ENTRIES {
            return Err(SessionError::RecoveryCountExceeded);
        }
        if open_tabs.iter().any(String::is_empty)
            || active_panel.as_ref().is_some_and(String::is_empty)
        {
            return Err(SessionError::InvalidIdentity);
        }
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

    /// Serializes the snapshot as deterministic UTF-8 JSON accepted by the JSONC parser.
    pub fn to_jsonc(&self) -> Result<String, SessionError> {
        Self::validate_parts(&self.open_tabs, &self.split_layout, &self.dirty_recovery)?;
        let mut output = String::new();
        output.push_str("{\"version\":1,\"openTabs\":[");
        for (index, path) in self.open_tabs.iter().enumerate() {
            if index > 0 {
                output.push(',');
            }
            push_json_string(&mut output, path);
        }
        output.push_str("],\"activePanel\":");
        match &self.active_panel {
            Some(panel) => push_json_string(&mut output, panel),
            None => output.push_str("null"),
        }
        output.push_str(" ,\"splitLayout\":[");
        for (index, split) in self.split_layout.iter().enumerate() {
            if index > 0 {
                output.push(',');
            }
            output.push_str("{\"panelId\":");
            push_json_string(&mut output, split.panel_id());
            let _ = write!(output, ",\"ratio\":{}}}", split.ratio());
        }
        output.push_str("],\"dirtyRecovery\":[");
        for (index, entry) in self.dirty_recovery.iter().enumerate() {
            if index > 0 {
                output.push(',');
            }
            output.push_str("{\"documentId\":");
            push_json_string(&mut output, entry.document_id());
            output.push_str(",\"path\":");
            push_json_string(&mut output, entry.path());
            let reason = match entry.reason() {
                RecoveryReason::Crash => "crash",
                RecoveryReason::ExternalChange => "externalChange",
            };
            let _ = write!(
                output,
                ",\"savedRevision\":{},\"currentRevision\":{},\"reason\":\"{}\"}}",
                entry.saved_revision(),
                entry.current_revision(),
                reason
            );
        }
        output.push_str("]}");
        Ok(output)
    }

    /// Parses and validates a saved snapshot without modifying any live store.
    pub fn from_jsonc(source: &str) -> Result<Self, SessionError> {
        let root = JsoncParser.parse(source).map_err(SessionError::Parse)?;
        let object = root.as_object().ok_or(SessionError::InvalidShape)?;
        if object.len() != 5 || required_u64(&root, "version")? != 1 {
            return Err(SessionError::UnsupportedVersion);
        }
        let tabs = required_array(&root, "openTabs")?
            .iter()
            .map(required_string)
            .collect::<Result<Vec<_>, _>>()?;
        let active_panel = match root.get("activePanel") {
            Some(value) if matches!(value.kind(), JsonValueKind::Null) => None,
            Some(value) => Some(required_string(value)?),
            None => return Err(SessionError::InvalidShape),
        };
        let splits = required_array(&root, "splitLayout")?
            .iter()
            .map(parse_split)
            .collect::<Result<Vec<_>, _>>()?;
        let recovery = required_array(&root, "dirtyRecovery")?
            .iter()
            .map(parse_recovery)
            .collect::<Result<Vec<_>, _>>()?;
        Self::new(tabs, active_panel, splits, recovery)
    }

    /// Shares collection bounds across constructor and serializer paths.
    fn validate_parts(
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
    /// The JSON value does not have the required version-one shape.
    InvalidShape,
    /// The data uses a version other than one.
    UnsupportedVersion,
    /// A required string, integer, or object field has the wrong type.
    InvalidField,
    /// A stable tab or active panel identity is empty.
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

/// Parses a split record and rejects unknown panels before session restoration.
fn parse_split(value: &JsonValue) -> Result<SessionSplit, SessionError> {
    let object = value.as_object().ok_or(SessionError::InvalidField)?;
    if object.len() != 2 {
        return Err(SessionError::InvalidShape);
    }
    let panel_id = required_string(value.get("panelId").ok_or(SessionError::InvalidField)?)?;
    let ratio = value
        .get("ratio")
        .and_then(JsonValue::as_f64)
        .ok_or(SessionError::InvalidField)?;
    SessionSplit::new(panel_id, ratio)
}

/// Reconstructs dirty state only when saved and current revisions remain ordered.
fn parse_recovery(value: &JsonValue) -> Result<RecoveryEntry, SessionError> {
    let object = value.as_object().ok_or(SessionError::InvalidField)?;
    if object.len() != 5 {
        return Err(SessionError::InvalidShape);
    }
    let reason =
        match required_string(value.get("reason").ok_or(SessionError::InvalidField)?)?.as_str() {
            "crash" => RecoveryReason::Crash,
            "externalChange" => RecoveryReason::ExternalChange,
            _ => return Err(SessionError::InvalidField),
        };
    RecoveryEntry::new(
        required_string(value.get("documentId").ok_or(SessionError::InvalidField)?)?,
        required_string(value.get("path").ok_or(SessionError::InvalidField)?)?,
        required_u64(value, "savedRevision")?,
        required_u64(value, "currentRevision")?,
        reason,
    )
}

/// Reads only arrays so malformed persisted collections fail before store replacement.
fn required_array<'a>(value: &'a JsonValue, key: &str) -> Result<&'a [JsonValue], SessionError> {
    value
        .get(key)
        .and_then(JsonValue::as_array)
        .ok_or(SessionError::InvalidField)
}

/// Accepts the serialized string type without lossy coercion.
fn required_string(value: &JsonValue) -> Result<String, SessionError> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or(SessionError::InvalidField)
}

/// Reads an exact unsigned revision field for recovery consistency.
fn required_u64(value: &JsonValue, key: &str) -> Result<u64, SessionError> {
    value
        .get(key)
        .and_then(JsonValue::as_u64)
        .ok_or(SessionError::InvalidField)
}

/// Escapes control characters using JSON spellings without a serialization dependency.
fn push_json_string(output: &mut String, value: &str) {
    output.push('"');
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            character if character <= '\u{001f}' => {
                let _ = write!(output, "\\u{:04X}", u32::from(character));
            }
            character => output.push(character),
        }
    }
    output.push('"');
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
