// @author kongweiguang
#![deny(unsafe_code)]

//! State model, filtering, MRU snapshot ordering, and action codec for the `Ctrl+E` Recent Files popup.

use crate::icons::KodeIcon;
use crate::workbench_app::shell_state::PanelId;

/// High-bit route prefix multiplexing Recent Files clicks onto `quick_open_accept`.
pub(crate) const RECENT_FILES_ACTION_TAG: u64 = 0x5246_0000_0000_0000;
const RECENT_FILES_ACTION_MASK: u64 = 0xFFFF_0000_0000_0000;

/// Logical width and height of the centered two-column Recent Files dialog.
pub(crate) const RECENT_FILES_WIDTH_PX: f32 = 600.0;
pub(crate) const RECENT_FILES_HEIGHT_PX: f32 = 380.0;
/// Fixed width of the left Tool Windows navigation column.
pub(crate) const TOOL_WINDOWS_COL_WIDTH_PX: f32 = 185.0;
/// Maximum visible rows rendered inside the scrollable right Files list.
pub(crate) const MAX_VISIBLE_FILE_ROWS: usize = 7;

/// Active keyboard-focused column inside the two-column Recent Files popup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RecentFilesColumn {
    ToolWindows,
    #[default]
    Files,
}

/// Static descriptor for one tool window entry in the left column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ToolWindowEntry {
    pub(crate) panel: PanelId,
    pub(crate) label: &'static str,
    pub(crate) shortcut: &'static str,
    pub(crate) icon: KodeIcon,
}

/// Six canonical tool windows displayed in the left column in exact daily-driver order.
pub(crate) const TOOL_WINDOWS: [ToolWindowEntry; 6] = [
    ToolWindowEntry {
        panel: PanelId::Project,
        label: "Project",
        shortcut: "Alt+1",
        icon: KodeIcon::Project,
    },
    ToolWindowEntry {
        panel: PanelId::Commit,
        label: "Commit",
        shortcut: "Alt+0",
        icon: KodeIcon::GitCommit,
    },
    ToolWindowEntry {
        panel: PanelId::Search,
        label: "Search",
        shortcut: "Ctrl+Shift+F",
        icon: KodeIcon::Search,
    },
    ToolWindowEntry {
        panel: PanelId::Git,
        label: "Git",
        shortcut: "Alt+9",
        icon: KodeIcon::GitLog,
    },
    ToolWindowEntry {
        panel: PanelId::Terminal,
        label: "Terminal",
        shortcut: "Alt+F12",
        icon: KodeIcon::Terminal,
    },
    ToolWindowEntry {
        panel: PanelId::Problems,
        label: "Problems",
        shortcut: "Alt+6",
        icon: KodeIcon::Problems,
    },
];

/// One MRU file row rendered inside the right column of the Recent Files popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecentFileEntry {
    pub(crate) path: String,
    pub(crate) file_name: String,
    pub(crate) parent_dir: String,
    pub(crate) dirty: bool,
    pub(crate) is_active: bool,
}

impl RecentFileEntry {
    /// Splits a normalized path into filename and muted relative parent directory.
    #[must_use]
    pub(crate) fn from_path(raw_path: &str, flags: [bool; 2]) -> Self {
        let [dirty, is_active] = flags;
        let normalized = kode_core::strip_verbatim_prefix(raw_path).replace('\\', "/");
        let (parent_dir, file_name) = match normalized.rsplit_once('/') {
            Some((dir, name)) => (dir.to_owned(), name.to_owned()),
            None => (String::new(), normalized.clone()),
        };
        Self {
            path: normalized,
            file_name,
            parent_dir,
            dirty,
            is_active,
        }
    }
}

/// Click actions encoded onto the existing `quick_open_accept` route using `RECENT_FILES_ACTION_TAG`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecentFilesAction {
    Dismiss,
    ToggleEditedOnly,
    ClearQuery,
    SelectTool(usize),
    SelectFile(usize),
}

impl RecentFilesAction {
    /// Encodes this action into a tagged `u64` payload disjoint from regular Quick Open row indices.
    #[must_use]
    pub(crate) const fn encode(self) -> u64 {
        let body = match self {
            Self::Dismiss => 0x0001,
            Self::ToggleEditedOnly => 0x0002,
            Self::ClearQuery => 0x0003,
            Self::SelectTool(idx) => 0x0100_0000 | (idx as u64 & 0x00FF_FFFF),
            Self::SelectFile(idx) => 0x0200_0000 | (idx as u64 & 0x00FF_FFFF),
        };
        RECENT_FILES_ACTION_TAG | body
    }

    /// Decodes a route payload if it carries `RECENT_FILES_ACTION_TAG`.
    #[must_use]
    pub(crate) const fn decode(raw: u64) -> Option<Self> {
        if raw & RECENT_FILES_ACTION_MASK != RECENT_FILES_ACTION_TAG {
            return None;
        }
        let body = raw & !RECENT_FILES_ACTION_MASK;
        match body {
            0x0001 => Some(Self::Dismiss),
            0x0002 => Some(Self::ToggleEditedOnly),
            0x0003 => Some(Self::ClearQuery),
            b if b & 0xFF00_0000 == 0x0100_0000 => Some(Self::SelectTool((b & 0x00FF_FFFF) as usize)),
            b if b & 0xFF00_0000 == 0x0200_0000 => Some(Self::SelectFile((b & 0x00FF_FFFF) as usize)),
            _ => None,
        }
    }
}

/// Interactive state for the `Ctrl+E` two-column Recent Files dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RecentFilesState {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) edited_only: bool,
    pub(crate) active_column: RecentFilesColumn,
    pub(crate) selected_tool: usize,
    pub(crate) selected_file: usize,
    pub(crate) file_scroll: usize,
    pub(crate) entries: Vec<RecentFileEntry>,
}

impl RecentFilesState {
    /// Opens the dialog with a fresh MRU snapshot, preselecting the previous file for quick ping-pong.
    pub(crate) fn open_with_entries(&mut self, entries: Vec<RecentFileEntry>) {
        self.open = true;
        self.query.clear();
        self.edited_only = false;
        self.entries = entries;
        self.selected_tool = 0;
        self.file_scroll = 0;
        if self.entries.is_empty() {
            self.active_column = RecentFilesColumn::ToolWindows;
            self.selected_file = 0;
        } else {
            self.active_column = RecentFilesColumn::Files;
            // Preselect index 1 when >=2 entries exist so Ctrl+E -> Enter jumps to the previous file.
            self.selected_file = usize::from(self.entries.len() >= 2);
        }
    }

    /// Closes the dialog and resets transient filter text.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.file_scroll = 0;
    }

    /// Replaces the instant filter query and reconciles column focus and selection indices.
    pub(crate) fn set_query(&mut self, query: String) {
        self.query = query;
        self.selected_tool = 0;
        self.selected_file = 0;
        self.file_scroll = 0;
        self.reconcile_column_focus();
    }

    /// Appends printable characters to the live type-to-filter query.
    pub(crate) fn push_text(&mut self, text: &str) -> bool {
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if filtered.is_empty() {
            return false;
        }
        let mut next = std::mem::take(&mut self.query);
        next.push_str(&filtered);
        self.set_query(next);
        true
    }

    /// Pops the trailing character from the live filter query.
    pub(crate) fn pop_char(&mut self) -> bool {
        if self.query.pop().is_none() {
            return false;
        }
        self.selected_tool = 0;
        self.selected_file = 0;
        self.file_scroll = 0;
        self.reconcile_column_focus();
        true
    }

    /// Toggles `Show edited files only` and resets the right-column selection to the first match.
    pub(crate) fn toggle_edited_only(&mut self) {
        self.edited_only = !self.edited_only;
        self.selected_file = 0;
        self.file_scroll = 0;
        self.reconcile_column_focus();
    }

    /// Switches keyboard focus cleanly between Tool Windows and Files columns.
    pub(crate) fn set_column(&mut self, col: RecentFilesColumn) -> bool {
        let target_has_items = match col {
            RecentFilesColumn::ToolWindows => !self.filtered_tools().is_empty(),
            RecentFilesColumn::Files => !self.filtered_files().is_empty(),
        };
        if !target_has_items {
            return false;
        }
        let changed = self.active_column != col;
        self.active_column = col;
        changed
    }

    /// Returns filtered tool windows preserving their canonical indices.
    #[must_use]
    pub(crate) fn filtered_tools(&self) -> Vec<(usize, &'static ToolWindowEntry)> {
        let needle = self.query.trim().to_ascii_lowercase();
        TOOL_WINDOWS
            .iter()
            .enumerate()
            .filter(|(_, tool)| {
                needle.is_empty()
                    || tool.label.to_ascii_lowercase().contains(&needle)
                    || tool.shortcut.to_ascii_lowercase().contains(&needle)
            })
            .collect()
    }

    /// Returns filtered MRU files honoring `edited_only` and the instant type-to-filter query.
    #[must_use]
    pub(crate) fn filtered_files(&self) -> Vec<(usize, &RecentFileEntry)> {
        let needle = self.query.trim().to_ascii_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                if self.edited_only && !entry.dirty {
                    return false;
                }
                needle.is_empty()
                    || entry.file_name.to_ascii_lowercase().contains(&needle)
                    || entry.path.to_ascii_lowercase().contains(&needle)
            })
            .collect()
    }

    /// Moves selection up or down in the currently focused column and keeps the viewport scrolled.
    pub(crate) fn move_selection(&mut self, delta: isize) -> bool {
        match self.active_column {
            RecentFilesColumn::ToolWindows => {
                let len = self.filtered_tools().len();
                if len == 0 {
                    return false;
                }
                let next = apply_delta(self.selected_tool.min(len - 1), delta, len);
                let changed = next != self.selected_tool;
                self.selected_tool = next;
                changed
            }
            RecentFilesColumn::Files => {
                let len = self.filtered_files().len();
                if len == 0 {
                    return false;
                }
                let next = apply_delta(self.selected_file.min(len - 1), delta, len);
                let changed = next != self.selected_file;
                self.selected_file = next;
                self.ensure_file_visible(len);
                changed
            }
        }
    }

    /// Jumps to the first (`end == false`) or last (`end == true`) row in the focused column.
    pub(crate) fn select_edge(&mut self, end: bool) -> bool {
        match self.active_column {
            RecentFilesColumn::ToolWindows => {
                let len = self.filtered_tools().len();
                if len == 0 {
                    return false;
                }
                let next = if end { len - 1 } else { 0 };
                let changed = next != self.selected_tool;
                self.selected_tool = next;
                changed
            }
            RecentFilesColumn::Files => {
                let len = self.filtered_files().len();
                if len == 0 {
                    return false;
                }
                let next = if end { len - 1 } else { 0 };
                let changed = next != self.selected_file;
                self.selected_file = next;
                self.ensure_file_visible(len);
                changed
            }
        }
    }

    /// Scrolls the right Files list by `step` rows without changing focus out of the dialog.
    pub(crate) fn scroll_files(&mut self, step: i64) -> bool {
        let len = self.filtered_files().len();
        if len == 0 {
            return false;
        }
        let max_offset = len.saturating_sub(MAX_VISIBLE_FILE_ROWS);
        let next = if step < 0 {
            self.file_scroll
                .saturating_sub(step.unsigned_abs() as usize)
                .min(max_offset)
        } else {
            self.file_scroll
                .saturating_add(step as usize)
                .min(max_offset)
        };
        let changed = next != self.file_scroll;
        self.file_scroll = next;
        changed
    }

    /// Returns the currently selected tool window when the left column holds focus.
    #[must_use]
    pub(crate) fn selected_tool_entry(&self) -> Option<&'static ToolWindowEntry> {
        let tools = self.filtered_tools();
        tools
            .get(self.selected_tool.min(tools.len().saturating_sub(1)))
            .map(|(_, entry)| *entry)
    }

    /// Returns the currently selected file path when the right column holds focus.
    #[must_use]
    pub(crate) fn selected_file_path(&self) -> Option<String> {
        let files = self.filtered_files();
        files
            .get(self.selected_file.min(files.len().saturating_sub(1)))
            .map(|(_, entry)| entry.path.clone())
    }

    /// Removes the currently selected MRU file entry and returns its path for upstream cleanup.
    pub(crate) fn remove_selected_file(&mut self) -> Option<String> {
        let (raw_idx, path) = {
            let files = self.filtered_files();
            if files.is_empty() {
                return None;
            }
            let pos = self.selected_file.min(files.len() - 1);
            (files[pos].0, files[pos].1.path.clone())
        };
        self.entries.remove(raw_idx);
        let remaining = self.filtered_files().len();
        self.selected_file = if remaining == 0 {
            0
        } else {
            self.selected_file.min(remaining - 1)
        };
        self.ensure_file_visible(remaining);
        self.reconcile_column_focus();
        Some(path)
    }

    /// Computes a lightweight hash for `REGION_OVERLAY` invalidation in `messages/impact.rs`.
    #[must_use]
    pub(crate) fn impact_hash(&self) -> u64 {
        if !self.open {
            return 0;
        }
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        h ^= 1;
        h ^= u64::from(self.edited_only) << 1;
        h ^= u64::from(self.active_column == RecentFilesColumn::Files) << 2;
        h = h.rotate_left(7) ^ (self.selected_tool as u64);
        h = h.rotate_left(7) ^ (self.selected_file as u64);
        h = h.rotate_left(7) ^ (self.file_scroll as u64);
        h = h.rotate_left(7) ^ (self.entries.len() as u64);
        for &b in self.query.as_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3_u64);
        }
        if h == 0 { 1 } else { h }
    }

    fn ensure_file_visible(&mut self, len: usize) {
        if len == 0 {
            self.file_scroll = 0;
            return;
        }
        let max_offset = len.saturating_sub(MAX_VISIBLE_FILE_ROWS);
        if self.selected_file < self.file_scroll {
            self.file_scroll = self.selected_file;
        } else if self.selected_file >= self.file_scroll.saturating_add(MAX_VISIBLE_FILE_ROWS) {
            self.file_scroll = self
                .selected_file
                .saturating_add(1)
                .saturating_sub(MAX_VISIBLE_FILE_ROWS);
        }
        self.file_scroll = self.file_scroll.min(max_offset);
    }

    fn reconcile_column_focus(&mut self) {
        let tools_empty = self.filtered_tools().is_empty();
        let files_empty = self.filtered_files().is_empty();
        if self.active_column == RecentFilesColumn::Files && files_empty && !tools_empty {
            self.active_column = RecentFilesColumn::ToolWindows;
        } else if self.active_column == RecentFilesColumn::ToolWindows
            && tools_empty
            && !files_empty
        {
            self.active_column = RecentFilesColumn::Files;
        }
    }
}

/// Applies a signed step clamped to `[0, len - 1]`.
fn apply_delta(current: usize, delta: isize, len: usize) -> usize {
    if delta < 0 {
        current.saturating_sub(delta.unsigned_abs())
    } else {
        current.saturating_add(delta as usize).min(len - 1)
    }
}

/// Builds deduplicated MRU entries from tracked paths plus live tabs, keeping active tab at index 0.
#[must_use]
pub(crate) fn assemble_recent_entries(
    mru_paths: &[String],
    live_tabs: &[(String, bool, bool)],
) -> Vec<RecentFileEntry> {
    let mut entries = Vec::with_capacity(mru_paths.len() + live_tabs.len());
    let mut push_unique = |raw: &str| {
        let norm = kode_core::strip_verbatim_prefix(raw).replace('\\', "/");
        if norm.is_empty() || entries.iter().any(|e: &RecentFileEntry| path_eq(&e.path, &norm)) {
            return;
        }
        let (dirty, is_active) = live_tabs
            .iter()
            .find(|(p, _, _)| path_eq(p, &norm))
            .map_or((false, false), |(_, d, a)| (*d, *a));
        entries.push(RecentFileEntry::from_path(&norm, [dirty, is_active]));
    };

    // Place the currently active file first so Ctrl+E -> Enter always targets index 1 (previous file).
    for (path, _, is_active) in live_tabs {
        if *is_active {
            push_unique(path);
        }
    }
    for path in mru_paths {
        push_unique(path);
    }
    for (path, _, _) in live_tabs {
        push_unique(path);
    }
    entries
}

/// Compares normalized paths case-insensitively on Windows and exactly elsewhere.
fn path_eq(a: &str, b: &str) -> bool {
    let an = kode_core::strip_verbatim_prefix(a).replace('\\', "/");
    let bn = kode_core::strip_verbatim_prefix(b).replace('\\', "/");
    if cfg!(windows) {
        an.eq_ignore_ascii_case(&bn)
    } else {
        an == bn
    }
}
