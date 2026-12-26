// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-workspace registry, versioned session snapshot model, and crash-safe
//! hot-exit draft recovery backed by `JsoncParser` (zero `serde_json` / `SQLite`).

mod codec;

pub use codec::{
    SessionCodecError, decode_snapshot, encode_snapshot, load_hot_exit_drafts, load_snapshot,
    remove_hot_exit_draft, save_snapshot_atomic, write_hot_exit_draft_atomic,
};

/// Current serialized schema version for workspace session snapshots.
pub const SESSION_SCHEMA_VERSION: u32 = 1;
/// Maximum simultaneously tracked open workspaces in one window registry.
pub const MAX_OPEN_WORKSPACES: usize = 16;
/// Maximum MRU recent workspace paths retained by `MultiWorkspaceRegistry`.
pub const MAX_RECENT_PATHS: usize = 24;
/// Maximum tabs serialized inside a single workspace session snapshot.
pub const MAX_SNAPSHOT_TABS: usize = 256;
/// Maximum hot-exit drafts stored per workspace session snapshot.
pub const MAX_HOT_EXIT_DRAFTS: usize = 64;

/// Persisted state for one open editor tab inside a workspace session.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionTabSnapshot {
    /// Relative or canonical file path (empty when `is_untitled == true`).
    pub path: String,
    /// `true` when this tab represents an unsaved untitled buffer.
    pub is_untitled: bool,
    /// Human-readable display title (required for untitled tabs).
    pub title: String,
    /// One-based caret line restored on reopen.
    pub cursor_line: u64,
    /// One-based caret column restored on reopen.
    pub cursor_col: u64,
    /// Vertical scroll offset in `f64` logical pixels.
    pub scroll_top_px: f64,
    /// Horizontal scroll offset in `f64` logical pixels.
    pub scroll_left_px: f64,
    /// Whether this tab is pinned.
    pub pinned: bool,
    /// One-based line numbers whose fold regions are collapsed in this tab.
    pub folded_lines: Vec<u64>,
}

impl SessionTabSnapshot {
    /// Creates a file-backed tab snapshot anchored at line `1`, column `1`.
    #[must_use]
    pub fn file(path: impl Into<String>) -> Self {
        let path = path.into();
        let title = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned();
        Self {
            path,
            is_untitled: false,
            title,
            cursor_line: 1,
            cursor_col: 1,
            scroll_top_px: 0.0,
            scroll_left_px: 0.0,
            pinned: false,
            folded_lines: Vec::new(),
        }
    }

    /// Creates an untitled draft tab snapshot.
    #[must_use]
    pub fn untitled(title: impl Into<String>) -> Self {
        Self {
            path: String::new(),
            is_untitled: true,
            title: title.into(),
            cursor_line: 1,
            cursor_col: 1,
            scroll_top_px: 0.0,
            scroll_left_px: 0.0,
            pinned: false,
            folded_lines: Vec::new(),
        }
    }
}

/// Optional split-pane layout snapshot restored alongside tabs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitLayoutSnapshot {
    /// Primary pane share strictly inside `(0.05, 0.95)`.
    pub split_ratio: f64,
    /// `true` for side-by-side vertical split; `false` for top-bottom split.
    pub vertical: bool,
    /// Optional index into `tabs` shown in the secondary pane.
    pub secondary_tab_index: Option<usize>,
}

/// Persisted visibility and dimensions for left, right, and bottom workbench docks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockLayoutSnapshot {
    pub left_open: bool,
    pub left_width_px: f64,
    pub right_open: bool,
    pub right_width_px: f64,
    pub bottom_open: bool,
    pub bottom_height_px: f64,
}

impl Default for DockLayoutSnapshot {
    fn default() -> Self {
        Self {
            left_open: true,
            left_width_px: 260.0,
            right_open: false,
            right_width_px: 260.0,
            bottom_open: false,
            bottom_height_px: 220.0,
        }
    }
}

/// Unsaved buffer draft captured atomically for crash-safe hot-exit recovery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotExitDraft {
    /// Safe filename-friendly identifier (no path separators or `..`).
    pub draft_id: String,
    /// Original disk path for dirty file-backed buffers, or `None` for untitled buffers.
    pub target_path: Option<String>,
    /// Display title displayed when restoring the draft tab.
    pub title: String,
    /// Full unsaved UTF-8 draft content.
    pub content: String,
    /// Last saved document revision (`0` for untitled).
    pub saved_revision: u64,
    /// Unsaved draft revision (`>= saved_revision`).
    pub current_revision: u64,
}

/// Complete versioned session snapshot for one workspace window.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceSessionSnapshot {
    pub version: u32,
    pub root_path: String,
    pub active_tab: Option<usize>,
    pub tabs: Vec<SessionTabSnapshot>,
    pub split: Option<SplitLayoutSnapshot>,
    pub docks: DockLayoutSnapshot,
    /// Stable identifier of the active tab inside the bottom drawer, if any.
    pub bottom_active_panel: Option<String>,
    pub hot_exit_drafts: Vec<HotExitDraft>,
}

impl WorkspaceSessionSnapshot {
    /// Creates an empty v1 snapshot for `root_path` (normalized canonically).
    #[must_use]
    pub fn new(root_path: impl Into<String>) -> Self {
        Self {
            version: SESSION_SCHEMA_VERSION,
            root_path: normalize_workspace_path(&root_path.into()),
            active_tab: None,
            tabs: Vec::new(),
            split: None,
            docks: DockLayoutSnapshot::default(),
            bottom_active_panel: None,
            hot_exit_drafts: Vec::new(),
        }
    }
}

/// Single-window multi-workspace registry modeled on Zed's `MultiWorkspace`
/// actions (`open`, `next`, `prev`, `move_up`, `move_down`, `close`, MRU recents).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MultiWorkspaceRegistry {
    open_paths: Vec<String>,
    active_index: Option<usize>,
    recent_paths: Vec<String>,
}

impl MultiWorkspaceRegistry {
    /// Creates an empty registry with no open or recent workspaces.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns all currently open normalized workspace paths in sidebar order.
    #[must_use]
    pub fn open_paths(&self) -> &[String] {
        &self.open_paths
    }

    /// Returns the MRU-ordered list of recently opened normalized workspace paths.
    #[must_use]
    pub fn recent_paths(&self) -> &[String] {
        &self.recent_paths
    }

    /// Returns the active workspace index, if any workspace is open.
    #[must_use]
    pub const fn active_index(&self) -> Option<usize> {
        self.active_index
    }

    /// Returns the currently active normalized workspace path, if any.
    #[must_use]
    pub fn active_path(&self) -> Option<&str> {
        let idx = self.active_index?;
        self.open_paths.get(idx).map(String::as_str)
    }

    /// Opens or focuses `raw_path`, deduplicating canonically and updating MRU recents.
    pub fn open_workspace(&mut self, raw_path: &str) -> Option<usize> {
        let normalized = normalize_workspace_path(raw_path);
        if normalized.is_empty() {
            return None;
        }
        let idx = if let Some(existing) = self.open_paths.iter().position(|p| p == &normalized) {
            existing
        } else {
            if self.open_paths.len() >= MAX_OPEN_WORKSPACES {
                return None;
            }
            self.open_paths.push(normalized.clone());
            self.open_paths.len() - 1
        };
        self.active_index = Some(idx);
        self.push_recent(&normalized);
        Some(idx)
    }

    /// Cycles activation forward to the next open workspace (wrapping around).
    pub fn switch_next(&mut self) -> Option<&str> {
        let len = self.open_paths.len();
        if len == 0 {
            return None;
        }
        let next = self.active_index.map_or(0, |i| (i + 1) % len);
        self.active_index = Some(next);
        self.active_path()
    }

    /// Cycles activation backward to the previous open workspace (wrapping around).
    pub fn switch_prev(&mut self) -> Option<&str> {
        let len = self.open_paths.len();
        if len == 0 {
            return None;
        }
        let prev = self.active_index.map_or(0, |i| (i + len - 1) % len);
        self.active_index = Some(prev);
        self.active_path()
    }

    /// Moves the active workspace one position earlier in sidebar order.
    pub fn move_active_up(&mut self) -> bool {
        let Some(idx) = self.active_index else {
            return false;
        };
        if idx == 0 {
            return false;
        }
        self.open_paths.swap(idx, idx - 1);
        self.active_index = Some(idx - 1);
        true
    }

    /// Moves the active workspace one position later in sidebar order.
    pub fn move_active_down(&mut self) -> bool {
        let Some(idx) = self.active_index else {
            return false;
        };
        if idx + 1 >= self.open_paths.len() {
            return false;
        }
        self.open_paths.swap(idx, idx + 1);
        self.active_index = Some(idx + 1);
        true
    }

    /// Closes `raw_path`, keeping `active_index` valid or clearing it when empty.
    pub fn close_workspace(&mut self, raw_path: &str) -> bool {
        let normalized = normalize_workspace_path(raw_path);
        let Some(pos) = self.open_paths.iter().position(|p| p == &normalized) else {
            return false;
        };
        self.open_paths.remove(pos);
        if self.open_paths.is_empty() {
            self.active_index = None;
        } else if let Some(active) = self.active_index {
            if active > pos {
                self.active_index = Some(active - 1);
            } else if active == pos {
                self.active_index = Some(pos.min(self.open_paths.len() - 1));
            }
        }
        true
    }

    fn push_recent(&mut self, normalized: &str) {
        self.recent_paths.retain(|p| p != normalized);
        self.recent_paths.insert(0, normalized.to_owned());
        self.recent_paths.truncate(MAX_RECENT_PATHS);
    }
}

/// Normalizes Windows/POSIX workspace paths into a canonical deduplication key.
///
/// Strips verbatim `\\?\` / `//?/` prefixes, converts backslashes to `/`,
/// lowercases Windows drive letters, and removes trailing slashes except on roots.
#[must_use]
pub fn normalize_workspace_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut s = trimmed.replace('\\', "/");
    if let Some(rest) = s.strip_prefix("//?/") {
        s = rest.to_owned();
    }
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let lower = bytes[0].to_ascii_lowercase() as char;
        s = format!("{lower}{}", &s[1..]);
    }
    while s.len() > 1 && s.ends_with('/') {
        let is_drive_root = s.len() == 3 && s.as_bytes()[1] == b':' && s.as_bytes()[2] == b'/';
        if is_drive_root {
            break;
        }
        s.pop();
    }
    s
}

#[cfg(test)]
mod tests;
