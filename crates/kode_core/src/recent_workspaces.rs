// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded, deduplicated recent-workspace history with versioned JSON persistence.

use std::collections::BTreeSet;
use std::fmt::{self, Write as _};
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::workbench::jsonc::{JsonValue, JsoncError, JsoncParser};

/// Maximum number of recent workspaces retained in MRU order.
pub const MAX_RECENT_WORKSPACES: usize = 12;

/// Current serialized schema version for recent-workspace persistence.
pub const RECENT_WORKSPACES_VERSION: u32 = 1;

static NEXT_TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// One recently opened workspace persisted in MRU order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentWorkspaceEntry {
    /// Stored workspace root path.
    pub path: String,
    /// Human-readable folder label derived from the terminal path component.
    pub display_name: String,
    /// Unix epoch timestamp in seconds when the workspace was last opened.
    pub last_opened_epoch_secs: u64,
    /// Whether this workspace stays pinned at the top of the recent list.
    pub pinned: bool,
}

/// Errors produced while parsing, validating, loading, or saving recent-workspace history.
#[non_exhaustive]
#[derive(Debug)]
pub enum RecentWorkspacesError {
    /// Input JSON failed syntax or size/depth checks.
    Parse(JsoncError),
    /// Parsed JSON did not match the expected schema structure or field types.
    InvalidShape(&'static str),
    /// Schema `version` field is not supported by this build.
    UnsupportedVersion(u64),
    /// Filesystem read, create, sync, or atomic rename failed.
    Io(io::Error),
}

impl fmt::Display for RecentWorkspacesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(error) => write!(f, "failed to parse recent workspaces JSON: {error}"),
            Self::InvalidShape(reason) => write!(f, "invalid recent workspaces schema: {reason}"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported recent workspaces schema version: {version}")
            }
            Self::Io(error) => write!(f, "recent workspaces I/O error: {error}"),
        }
    }
}

impl std::error::Error for RecentWorkspacesError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Parse(error) => Some(error),
            Self::Io(error) => Some(error),
            Self::InvalidShape(_) | Self::UnsupportedVersion(_) => None,
        }
    }
}

impl From<JsoncError> for RecentWorkspacesError {
    fn from(error: JsoncError) -> Self {
        Self::Parse(error)
    }
}

impl From<io::Error> for RecentWorkspacesError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Bounded MRU list of recently opened workspaces with canonical deduplication.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecentWorkspaces {
    entries: Vec<RecentWorkspaceEntry>,
}

impl RecentWorkspaces {
    /// Creates an empty recent-workspaces history.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Returns stored entries ordered from most recently opened to oldest.
    #[must_use]
    pub fn entries(&self) -> &[RecentWorkspaceEntry] {
        &self.entries
    }

    /// Returns the number of tracked workspaces.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no recent workspaces are recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Records `path` as the most recently opened workspace, deduplicating canonically,
    /// preserving any existing `pinned` flag, and enforcing [`MAX_RECENT_WORKSPACES`].
    pub fn record_open(&mut self, path: impl Into<String>, now_secs: u64) {
        let cleaned = normalize_stored_path(&path.into());
        if cleaned.is_empty() {
            return;
        }
        let target_key = canonical_key(&cleaned);
        let was_pinned = self
            .entries
            .iter()
            .find(|entry| canonical_key(&entry.path) == target_key)
            .is_some_and(|entry| entry.pinned);
        self.entries
            .retain(|entry| canonical_key(&entry.path) != target_key);
        let display_name = derive_display_name(&cleaned);
        self.entries.insert(
            0,
            RecentWorkspaceEntry {
                path: cleaned,
                display_name,
                last_opened_epoch_secs: now_secs,
                pinned: was_pinned,
            },
        );
        self.entries.sort_by_key(|entry| !entry.pinned);
        self.entries.truncate(MAX_RECENT_WORKSPACES);
    }

    /// Toggles the pinned state of `path` and stably keeps pinned entries at the top.
    pub fn toggle_pin(&mut self, path: &str) -> bool {
        let target_key = canonical_key(&normalize_stored_path(path));
        if target_key.is_empty() {
            return false;
        }
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| canonical_key(&entry.path) == target_key)
        else {
            return false;
        };
        entry.pinned = !entry.pinned;
        let now_pinned = entry.pinned;
        self.entries.sort_by_key(|item| !item.pinned);
        now_pinned
    }

    /// Removes any entry matching `path` canonically and returns whether one was removed.
    pub fn remove(&mut self, path: &str) -> bool {
        let target_key = canonical_key(&normalize_stored_path(path));
        if target_key.is_empty() {
            return false;
        }
        let before = self.entries.len();
        self.entries
            .retain(|entry| canonical_key(&entry.path) != target_key);
        self.entries.len() != before
    }

    /// Removes entries whose directory no longer exists on disk and returns the removed paths
    /// in their prior order so the UI can report stale entries explicitly.
    pub fn prune_missing(&mut self) -> Vec<String> {
        let mut removed = Vec::new();
        let mut kept = Vec::with_capacity(self.entries.len());
        for entry in self.entries.drain(..) {
            if Path::new(&entry.path).is_dir() {
                kept.push(entry);
            } else {
                removed.push(entry.path);
            }
        }
        self.entries = kept;
        removed
    }

    /// Serializes the history as deterministic versioned JSON without external crates.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        let _ = write!(
            out,
            "{{\"version\":{RECENT_WORKSPACES_VERSION},\"entries\":["
        );
        for (index, entry) in self.entries.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str("{\"path\":");
            push_json_string(&mut out, &entry.path);
            out.push_str(",\"displayName\":");
            push_json_string(&mut out, &entry.display_name);
            let _ = write!(
                out,
                ",\"lastOpenedEpochSecs\":{},\"pinned\":{}}}",
                entry.last_opened_epoch_secs, entry.pinned
            );
        }
        out.push_str("]}");
        out
    }

    /// Parses and validates a versioned JSON payload, deduplicating and capping entries.
    ///
    /// Reuses [`JsoncParser`] for spec-compliant string unescaping, duplicate-key rejection,
    /// and bounded input guards.
    pub fn from_json(source: &str) -> Result<Self, RecentWorkspacesError> {
        let root = JsoncParser.parse(source)?;
        let root_obj = root.as_object().ok_or(RecentWorkspacesError::InvalidShape(
            "root must be an object",
        ))?;
        for key in root_obj.keys() {
            if !matches!(key.as_str(), "version" | "entries") {
                return Err(RecentWorkspacesError::InvalidShape("unknown root key"));
            }
        }
        let version = root_obj.get("version").and_then(JsonValue::as_u64).ok_or(
            RecentWorkspacesError::InvalidShape("missing or invalid version"),
        )?;
        if version != u64::from(RECENT_WORKSPACES_VERSION) {
            return Err(RecentWorkspacesError::UnsupportedVersion(version));
        }
        let raw_entries = root_obj
            .get("entries")
            .and_then(JsonValue::as_array)
            .ok_or(RecentWorkspacesError::InvalidShape(
                "missing or invalid entries array",
            ))?;

        let mut seen = BTreeSet::new();
        let mut entries = Vec::with_capacity(raw_entries.len().min(MAX_RECENT_WORKSPACES));
        for item in raw_entries {
            let entry = parse_entry(item)?;
            let key = canonical_key(&entry.path);
            if seen.insert(key) && entries.len() < MAX_RECENT_WORKSPACES {
                entries.push(entry);
            }
        }
        Ok(Self { entries })
    }

    /// Reads and validates recent-workspace history from `path`.
    pub fn load_from_path(path: &Path) -> Result<Self, RecentWorkspacesError> {
        let contents = fs::read_to_string(path)?;
        Self::from_json(&contents)
    }

    /// Persists the history atomically via a sibling temporary file, `sync_all`, and `rename`.
    pub fn save_to_path(&self, path: &Path) -> Result<(), RecentWorkspacesError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let payload = self.to_json();
        let temp_path = unique_temp_path(path);
        let write_result = write_and_sync(&temp_path, payload.as_bytes());
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temp_path);
            return Err(RecentWorkspacesError::Io(error));
        }
        if let Err(error) = fs::rename(&temp_path, path) {
            let _ = fs::remove_file(&temp_path);
            return Err(RecentWorkspacesError::Io(error));
        }
        Ok(())
    }
}

/// Validates and decodes one entry object.
fn parse_entry(value: &JsonValue) -> Result<RecentWorkspaceEntry, RecentWorkspacesError> {
    let obj = value
        .as_object()
        .ok_or(RecentWorkspacesError::InvalidShape(
            "entry must be an object",
        ))?;
    for key in obj.keys() {
        if !matches!(
            key.as_str(),
            "path" | "displayName" | "lastOpenedEpochSecs" | "pinned"
        ) {
            return Err(RecentWorkspacesError::InvalidShape("unknown entry key"));
        }
    }
    let raw_path =
        obj.get("path")
            .and_then(JsonValue::as_str)
            .ok_or(RecentWorkspacesError::InvalidShape(
                "entry path must be a string",
            ))?;
    let path = normalize_stored_path(raw_path);
    if path.is_empty() {
        return Err(RecentWorkspacesError::InvalidShape(
            "entry path must not be empty",
        ));
    }
    let display_name = obj.get("displayName").and_then(JsonValue::as_str).ok_or(
        RecentWorkspacesError::InvalidShape("entry displayName must be a string"),
    )?;
    let last_opened_epoch_secs = obj
        .get("lastOpenedEpochSecs")
        .and_then(JsonValue::as_u64)
        .ok_or(RecentWorkspacesError::InvalidShape(
            "entry lastOpenedEpochSecs must be an unsigned integer",
        ))?;
    let pinned = match obj.get("pinned") {
        None => false,
        Some(value) => value.as_bool().ok_or(RecentWorkspacesError::InvalidShape(
            "entry pinned must be a boolean",
        ))?,
    };
    Ok(RecentWorkspaceEntry {
        display_name: if display_name.is_empty() {
            derive_display_name(&path)
        } else {
            display_name.to_owned()
        },
        path,
        last_opened_epoch_secs,
        pinned,
    })
}

/// Normalizes stored separators and strips Windows verbatim prefixes while preserving roots.
fn normalize_stored_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let stripped = crate::strip_verbatim_prefix(trimmed);
    let mut normalized = stripped.replace('\\', "/");
    while normalized.len() > 1 && normalized.ends_with('/') {
        let bytes = normalized.as_bytes();
        // Preserve Windows drive roots such as `C:/`.
        if bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            break;
        }
        normalized.pop();
    }
    normalized
}

/// Computes the host-appropriate canonical deduplication key (case-insensitive on Windows).
fn canonical_key(normalized_path: &str) -> String {
    canonical_key_with_case(normalized_path, cfg!(windows))
}

/// Computes a deduplication key with explicit case-folding policy for cross-platform tests.
fn canonical_key_with_case(normalized_path: &str, case_insensitive: bool) -> String {
    if case_insensitive {
        normalized_path.to_lowercase()
    } else {
        normalized_path.to_owned()
    }
}

/// Extracts the last path component as a display label, falling back to the path for roots.
fn derive_display_name(normalized_path: &str) -> String {
    let trimmed = normalized_path.trim_end_matches('/');
    if trimmed.is_empty() {
        return normalized_path.to_owned();
    }
    trimmed
        .rsplit_once('/')
        .map_or(trimmed, |(_, leaf)| leaf)
        .to_owned()
}

/// Escapes JSON string content without depending on external serialization crates.
fn push_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch <= '\u{001f}' => {
                let _ = write!(out, "\\u{:04X}", u32::from(ch));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}

/// Allocates a unique sibling temporary path in the same directory as `target`.
fn unique_temp_path(target: &Path) -> PathBuf {
    let seq = NEXT_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("recent-workspaces.json");
    let temp_name = format!(".{file_name}.tmp.{}.{seq}", std::process::id());
    match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(temp_name),
        _ => PathBuf::from(temp_name),
    }
}

/// Creates a new temporary file, writes all bytes, and flushes durability metadata to disk.
fn write_and_sync(temp_path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp_path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
#[path = "recent_workspaces/tests.rs"]
mod tests;
