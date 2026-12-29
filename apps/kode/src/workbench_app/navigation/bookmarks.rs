// @author kongweiguang
#![cfg_attr(
    not(test),
    allow(dead_code, reason = "B/E bookmark store API exercised by unit tests; UI surface not yet connected.")
)]
#![deny(unsafe_code)]

//! File-line bookmark store supporting anonymous (`F11`) and mnemonic (`Ctrl+F11`) flags.

use std::collections::BTreeMap;

/// Gutter bookmark flag edge size in logical pixels.
pub(crate) use crate::workbench_app::chrome::tokens::BOOKMARK_GUTTER_ICON_PX;

/// One persisted editor bookmark entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BookmarkEntry {
    pub(crate) path: String,
    pub(crate) line: u64,
    pub(crate) mnemonic: Option<char>,
    pub(crate) label: String,
}

impl BookmarkEntry {
    /// Constructs a normalized bookmark with 1-based line number.
    #[must_use]
    pub(crate) fn new(
        path: impl Into<String>,
        line: u64,
        mnemonic: Option<char>,
        label: impl Into<String>,
    ) -> Self {
        Self {
            path: path.into(),
            line: line.max(1),
            mnemonic,
            label: label.into(),
        }
    }
}

/// Session-persisted collection of anonymous and mnemonic bookmarks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BookmarkStore {
    entries: Vec<BookmarkEntry>,
}

impl BookmarkStore {
    /// Creates an empty bookmark store.
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Reconstructs a store from persisted entries, normalizing ordering and deduplicating lines.
    #[must_use]
    pub(crate) fn from_entries(entries: Vec<BookmarkEntry>) -> Self {
        let mut store = Self::new();
        for entry in entries {
            let line = entry.line.max(1);
            if let Some(ch) = entry.mnemonic {
                let _ = store.toggle_mnemonic(&entry.path, line, ch, entry.label);
            } else if !store.has_bookmark(&entry.path, line) {
                store.entries.push(BookmarkEntry { line, ..entry });
            }
        }
        store.sort();
        store
    }

    /// Toggles an anonymous bookmark at `(path, line)`. Returns `true` if added.
    pub(crate) fn toggle(&mut self, path: &str, line: u64, label: impl Into<String>) -> bool {
        let line = line.max(1);
        if let Some(pos) = self
            .entries
            .iter()
            .position(|e| e.path == path && e.line == line)
        {
            self.entries.remove(pos);
            return false;
        }
        self.entries
            .push(BookmarkEntry::new(path, line, None, label));
        self.sort();
        true
    }

    /// Assigns `mnemonic` to `(path, line)`, clearing any previous holder of the same mnemonic.
    pub(crate) fn toggle_mnemonic(
        &mut self,
        path: &str,
        line: u64,
        mnemonic: char,
        label: impl Into<String>,
    ) -> bool {
        let line = line.max(1);
        if let Some(pos) = self
            .entries
            .iter()
            .position(|e| e.path == path && e.line == line && e.mnemonic == Some(mnemonic))
        {
            self.entries.remove(pos);
            return false;
        }
        // Keep mnemonics globally unique so jumping by character is unambiguous.
        for existing in &mut self.entries {
            if existing.mnemonic == Some(mnemonic) {
                existing.mnemonic = None;
            }
        }
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|e| e.path == path && e.line == line)
        {
            existing.mnemonic = Some(mnemonic);
            existing.label = label.into();
        } else {
            self.entries
                .push(BookmarkEntry::new(path, line, Some(mnemonic), label));
        }
        self.sort();
        true
    }

    /// Returns whether `(path, line)` holds a bookmark for gutter flag rendering.
    #[must_use]
    pub(crate) fn has_bookmark(&self, path: &str, line: u64) -> bool {
        self.entries
            .iter()
            .any(|e| e.path == path && e.line == line)
    }

    /// Looks up a bookmark assigned to `mnemonic`.
    #[must_use]
    pub(crate) fn find_by_mnemonic(&self, mnemonic: char) -> Option<&BookmarkEntry> {
        self.entries.iter().find(|e| e.mnemonic == Some(mnemonic))
    }

    /// Returns the next bookmark after `(path, line)`, wrapping around to the first entry.
    #[must_use]
    pub(crate) fn next_after(&self, path: &str, line: u64) -> Option<&BookmarkEntry> {
        if self.entries.is_empty() {
            return None;
        }
        self.entries
            .iter()
            .find(|e| (e.path.as_str(), e.line) > (path, line))
            .or_else(|| self.entries.first())
    }

    /// Returns the previous bookmark before `(path, line)`, wrapping around to the last entry.
    #[must_use]
    pub(crate) fn prev_before(&self, path: &str, line: u64) -> Option<&BookmarkEntry> {
        if self.entries.is_empty() {
            return None;
        }
        self.entries
            .iter()
            .rev()
            .find(|e| (e.path.as_str(), e.line) < (path, line))
            .or_else(|| self.entries.last())
    }

    /// Groups bookmarks by file path for the Bookmarks list overlay.
    #[must_use]
    pub(crate) fn grouped_by_file(&self) -> BTreeMap<String, Vec<&BookmarkEntry>> {
        let mut grouped: BTreeMap<String, Vec<&BookmarkEntry>> = BTreeMap::new();
        for entry in &self.entries {
            grouped.entry(entry.path.clone()).or_default().push(entry);
        }
        grouped
    }

    /// Returns all bookmark entries in canonical `(path, line)` order.
    #[must_use]
    pub(crate) fn entries(&self) -> &[BookmarkEntry] {
        &self.entries
    }

    fn sort(&mut self) {
        self.entries
            .sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.line.cmp(&b.line)));
    }
}
