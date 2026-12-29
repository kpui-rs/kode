// @author kongweiguang
#![cfg_attr(
    not(test),
    allow(dead_code, reason = "B/E navigation history stack API exercised by unit tests; UI surface not yet connected.")
)]
#![deny(unsafe_code)]

//! Unified navigation history stack (`128` entries, same-file `+/-2` line dedup) and Recent Locations.

use std::path::PathBuf;

/// Maximum retained back/forward frames and Recent Locations entries.
pub(crate) const MAX_NAV_HISTORY_ENTRIES: usize = 128;
/// Vertical proximity within which consecutive same-file jumps coalesce into one frame.
pub(crate) const NAV_DEDUP_LINE_TOLERANCE: u64 = 2;

/// Semantic origin recorded for each navigation jump frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum NavReason {
    #[default]
    Edit,
    Definition,
    Symbol,
    Search,
    Diagnostic,
    Bookmark,
}

/// One navigation location paired with an optional 3-line Recent Locations snippet cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NavEntry {
    pub(crate) path: PathBuf,
    pub(crate) line: u64,
    pub(crate) col: u64,
    pub(crate) reason: NavReason,
    pub(crate) snippet: Vec<String>,
}

impl NavEntry {
    /// Constructs a navigation entry with a bounded 3-line snippet preview.
    #[must_use]
    pub(crate) fn new(path: impl Into<PathBuf>, line: u64, col: u64, reason: NavReason) -> Self {
        Self {
            path: path.into(),
            line: line.max(1),
            col: col.max(1),
            reason,
            snippet: Vec::new(),
        }
    }

    /// Attaches up to three preview lines for the Recent Locations picker.
    #[must_use]
    pub(crate) fn with_snippet(mut self, snippet: Vec<String>) -> Self {
        self.snippet = snippet.into_iter().take(3).collect();
        self
    }

    /// Returns whether two entries target the same file within `NAV_DEDUP_LINE_TOLERANCE`.
    #[must_use]
    pub(crate) fn is_near(&self, other: &Self) -> bool {
        self.path == other.path && self.line.abs_diff(other.line) <= NAV_DEDUP_LINE_TOLERANCE
    }
}

/// Unified `Ctrl+Alt+Left`/`Right` stack shared across edits, definitions, symbols, and searches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct NavHistory {
    back: Vec<NavEntry>,
    forward: Vec<NavEntry>,
    recent_locations: Vec<NavEntry>,
    last_edit: Option<NavEntry>,
}

impl NavHistory {
    /// Creates an empty navigation history.
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            back: Vec::new(),
            forward: Vec::new(),
            recent_locations: Vec::new(),
            last_edit: None,
        }
    }

    /// Records the most recent edit location for quick jump-back navigation.
    pub(crate) fn record_edit(&mut self, entry: NavEntry) {
        self.last_edit = Some(entry);
    }

    /// Returns the most recently recorded edit location, if any.
    #[must_use]
    pub(crate) fn last_edit_location(&self) -> Option<&NavEntry> {
        self.last_edit.as_ref()
    }

    /// Records a jump origin, coalescing consecutive same-file entries within `+/-2` lines.
    pub(crate) fn push(&mut self, entry: NavEntry) {
        if let Some(last) = self.back.last_mut()
            && last.is_near(&entry)
        {
            *last = entry.clone();
        } else {
            self.back.push(entry.clone());
            if self.back.len() > MAX_NAV_HISTORY_ENTRIES {
                let overflow = self.back.len() - MAX_NAV_HISTORY_ENTRIES;
                self.back.drain(0..overflow);
            }
        }
        self.forward.clear();
        self.record_recent(entry);
    }

    /// Steps backward one frame, pushing `current` onto the forward stack when provided.
    pub(crate) fn go_back(&mut self, current: Option<NavEntry>) -> Option<NavEntry> {
        let target = self.back.pop()?;
        if let Some(cur) = current {
            let duplicate = self.forward.last().is_some_and(|last| last.is_near(&cur));
            if !duplicate {
                self.forward.push(cur);
                if self.forward.len() > MAX_NAV_HISTORY_ENTRIES {
                    let overflow = self.forward.len() - MAX_NAV_HISTORY_ENTRIES;
                    self.forward.drain(0..overflow);
                }
            }
        }
        Some(target)
    }

    /// Steps forward one frame, pushing `current` back onto the backward stack when provided.
    pub(crate) fn go_forward(&mut self, current: Option<NavEntry>) -> Option<NavEntry> {
        let target = self.forward.pop()?;
        if let Some(cur) = current {
            let duplicate = self.back.last().is_some_and(|last| last.is_near(&cur));
            if !duplicate {
                self.back.push(cur);
                if self.back.len() > MAX_NAV_HISTORY_ENTRIES {
                    let overflow = self.back.len() - MAX_NAV_HISTORY_ENTRIES;
                    self.back.drain(0..overflow);
                }
            }
        }
        Some(target)
    }

    /// Returns whether backward navigation is available.
    #[must_use]
    pub(crate) fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    /// Returns whether forward navigation is available.
    #[must_use]
    pub(crate) fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Returns the number of stored backward frames.
    #[must_use]
    pub(crate) fn back_len(&self) -> usize {
        self.back.len()
    }

    /// Returns Recent Locations ordered newest-first, deduplicated within `+/-2` lines.
    #[must_use]
    pub(crate) fn recent_locations(&self) -> &[NavEntry] {
        &self.recent_locations
    }

    fn record_recent(&mut self, entry: NavEntry) {
        self.recent_locations.retain(|existing| !existing.is_near(&entry));
        self.recent_locations.insert(0, entry);
        self.recent_locations.truncate(MAX_NAV_HISTORY_ENTRIES);
    }
}

/// Captures up to three lines centered around a 1-based line number for Recent Locations previews.
#[must_use]
pub(crate) fn extract_three_line_snippet(lines: &[&str], target_line_1based: u64) -> Vec<String> {
    if lines.is_empty() {
        return Vec::new();
    }
    let idx = target_line_1based
        .saturating_sub(1)
        .min((lines.len() - 1) as u64) as usize;
    let start = idx.saturating_sub(1);
    let end = (start + 3).min(lines.len());
    lines[start..end].iter().map(|s| (*s).to_owned()).collect()
}
