// @author kongweiguang
#![deny(unsafe_code)]

//! State model, filtering, sorting, and route codec for the `Ctrl+F12` File Structure popup.

use crate::workbench_app::emit::project::outline::matches_initialism_fuzzy;
use crate::workbench_app::quick_open::OutlineSymbol;

/// High-bit route prefix multiplexing File Structure clicks onto `quick_open_accept`.
pub(crate) const FILE_STRUCTURE_ACTION_TAG: u64 = 0x4653_0000_0000_0000;
const FILE_STRUCTURE_ACTION_MASK: u64 = 0xFFFF_0000_0000_0000;

/// Logical dimensions of the centered `Ctrl+F12` File Structure dialog.
pub(crate) const FILE_STRUCTURE_WIDTH_PX: f32 = 480.0;
pub(crate) const FILE_STRUCTURE_HEIGHT_PX: f32 = 360.0;
/// Maximum visible symbol rows rendered inside the scrollable vertical list body.
pub(crate) const MAX_VISIBLE_SYMBOL_ROWS: usize = 9;

/// One flattened symbol entry rendered in the File Structure popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileStructureEntry {
    pub(crate) name: String,
    pub(crate) kind: String,
    /// 1-based source line number.
    pub(crate) line: u64,
    /// 1-based source column number.
    pub(crate) col: u64,
    /// Nesting depth inside the document symbol tree.
    pub(crate) depth: usize,
}

/// Click actions encoded onto `quick_open_accept` using `FILE_STRUCTURE_ACTION_TAG`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileStructureAction {
    Dismiss,
    ClearQuery,
    ToggleSort,
    SelectRow(usize),
}

impl FileStructureAction {
    /// Encodes this action into a tagged `u64` payload disjoint from regular row indices.
    #[must_use]
    pub(crate) const fn encode(self) -> u64 {
        let body = match self {
            Self::Dismiss => 0x0001,
            Self::ClearQuery => 0x0002,
            Self::ToggleSort => 0x0003,
            Self::SelectRow(idx) => 0x0100_0000 | (idx as u64 & 0x00FF_FFFF),
        };
        FILE_STRUCTURE_ACTION_TAG | body
    }

    /// Decodes a route payload if it carries `FILE_STRUCTURE_ACTION_TAG`.
    #[must_use]
    pub(crate) const fn decode(raw: u64) -> Option<Self> {
        if raw & FILE_STRUCTURE_ACTION_MASK != FILE_STRUCTURE_ACTION_TAG {
            return None;
        }
        let body = raw & !FILE_STRUCTURE_ACTION_MASK;
        match body {
            0x0001 => Some(Self::Dismiss),
            0x0002 => Some(Self::ClearQuery),
            0x0003 => Some(Self::ToggleSort),
            b if b & 0xFF00_0000 == 0x0100_0000 => Some(Self::SelectRow((b & 0x00FF_FFFF) as usize)),
            _ => None,
        }
    }
}

/// Interactive state for the centered `Ctrl+F12` Quick File Structure popup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileStructureState {
    pub(crate) open: bool,
    pub(crate) file_name: String,
    pub(crate) source_badge: &'static str,
    pub(crate) query: String,
    pub(crate) sort_alpha: bool,
    pub(crate) selected: usize,
    pub(crate) scroll: usize,
    pub(crate) entries: Vec<FileStructureEntry>,
}

impl FileStructureState {
    /// Opens the popup with fresh document symbols and preselects the enclosing symbol.
    pub(crate) fn open_with_symbols(
        &mut self,
        file_name: String,
        source_badge: &'static str,
        entries: Vec<FileStructureEntry>,
        cursor_line: u64,
        sort_alpha: bool,
    ) {
        self.open = true;
        self.file_name = if file_name.is_empty() {
            "Untitled".to_owned()
        } else {
            file_name
        };
        self.source_badge = source_badge;
        self.query.clear();
        self.sort_alpha = sort_alpha;
        self.entries = entries;
        self.scroll = 0;
        let (selected, len) = {
            let filtered = self.filtered_entries();
            let sel = filtered
                .iter()
                .enumerate()
                .filter(|(_, e)| e.line <= cursor_line)
                .max_by_key(|(_, e)| (e.line, e.depth))
                .map_or(0, |(idx, _)| idx);
            (sel, filtered.len())
        };
        self.selected = selected;
        self.ensure_visible(len);
    }

    /// Closes the popup and clears its transient filter query.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.scroll = 0;
    }

    /// Replaces the live filter query and resets selection to the first match.
    pub(crate) fn set_query(&mut self, query: String) {
        self.query = query;
        self.selected = 0;
        self.scroll = 0;
    }

    /// Appends printable characters to the live type-to-filter box.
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

    /// Removes the last character from the live filter query.
    pub(crate) fn pop_char(&mut self) -> bool {
        if self.query.pop().is_none() {
            return false;
        }
        self.selected = 0;
        self.scroll = 0;
        true
    }

    /// Toggles alphabetical sorting and preserves visibility of the selected row.
    pub(crate) fn toggle_sort(&mut self) {
        self.sort_alpha = !self.sort_alpha;
        self.selected = 0;
        self.scroll = 0;
    }

    /// Returns filtered entries honoring case-insensitive substring/initialism match and sort mode.
    #[must_use]
    pub(crate) fn filtered_entries(&self) -> Vec<&FileStructureEntry> {
        let q = self.query.trim();
        let mut out: Vec<&FileStructureEntry> = self
            .entries
            .iter()
            .filter(|entry| q.is_empty() || matches_initialism_fuzzy(&entry.name, q))
            .collect();
        if self.sort_alpha {
            out.sort_by(|a, b| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
                    .then_with(|| a.line.cmp(&b.line))
                    .then_with(|| a.col.cmp(&b.col))
            });
        }
        out
    }

    /// Moves selection up or down by `delta` and scrolls the viewport to keep it visible.
    pub(crate) fn move_selection(&mut self, delta: isize) -> bool {
        let len = self.filtered_entries().len();
        if len == 0 {
            return false;
        }
        let cur = self.selected.min(len - 1);
        let next = if delta < 0 {
            cur.saturating_sub(delta.unsigned_abs())
        } else {
            cur.saturating_add(delta as usize).min(len - 1)
        };
        let changed = next != self.selected;
        self.selected = next;
        self.ensure_visible(len);
        changed
    }

    /// Jumps selection to the first (`end == false`) or last (`end == true`) matching symbol.
    pub(crate) fn select_edge(&mut self, end: bool) -> bool {
        let len = self.filtered_entries().len();
        if len == 0 {
            return false;
        }
        let next = if end { len - 1 } else { 0 };
        let changed = next != self.selected;
        self.selected = next;
        self.ensure_visible(len);
        changed
    }

    /// Scrolls the visible list window without leaking wheel events to the editor beneath.
    pub(crate) fn scroll_by(&mut self, step: i64) -> bool {
        let len = self.filtered_entries().len();
        if len == 0 {
            return false;
        }
        let max_offset = len.saturating_sub(MAX_VISIBLE_SYMBOL_ROWS);
        let next = if step < 0 {
            self.scroll
                .saturating_sub(step.unsigned_abs() as usize)
                .min(max_offset)
        } else {
            self.scroll.saturating_add(step as usize).min(max_offset)
        };
        let changed = next != self.scroll;
        self.scroll = next;
        changed
    }

    /// Returns the currently selected symbol entry, if any.
    #[must_use]
    pub(crate) fn selected_entry(&self) -> Option<FileStructureEntry> {
        let filtered = self.filtered_entries();
        if filtered.is_empty() {
            return None;
        }
        Some(filtered[self.selected.min(filtered.len() - 1)].clone())
    }

    /// Computes a lightweight hash for `REGION_OVERLAY` invalidation in `messages/impact.rs`.
    #[must_use]
    pub(crate) fn impact_hash(&self) -> u64 {
        if !self.open {
            return 0;
        }
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        h ^= 1;
        h ^= u64::from(self.sort_alpha) << 1;
        h = h.rotate_left(7) ^ (self.selected as u64);
        h = h.rotate_left(7) ^ (self.scroll as u64);
        h = h.rotate_left(7) ^ (self.entries.len() as u64);
        for &b in self.file_name.as_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3_u64);
        }
        for &b in self.query.as_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3_u64);
        }
        if h == 0 { 1 } else { h }
    }

    fn ensure_visible(&mut self, len: usize) {
        if len == 0 {
            self.scroll = 0;
            return;
        }
        let max_offset = len.saturating_sub(MAX_VISIBLE_SYMBOL_ROWS);
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll.saturating_add(MAX_VISIBLE_SYMBOL_ROWS) {
            self.scroll = self
                .selected
                .saturating_add(1)
                .saturating_sub(MAX_VISIBLE_SYMBOL_ROWS);
        }
        self.scroll = self.scroll.min(max_offset);
    }
}

/// Flattens hierarchical LSP `DocumentSymbol` trees preserving depth for indentation.
#[must_use]
pub(crate) fn flatten_lsp_entries(symbols: &[kode_lsp::LspDocumentSymbol]) -> Vec<FileStructureEntry> {
    let mut out = Vec::new();
    flatten_lsp_recursive(symbols, 0, &mut out);
    out
}

fn flatten_lsp_recursive(
    symbols: &[kode_lsp::LspDocumentSymbol],
    depth: usize,
    out: &mut Vec<FileStructureEntry>,
) {
    for sym in symbols {
        out.push(FileStructureEntry {
            name: sym.name.clone(),
            kind: sym.kind.clone(),
            line: sym.line,
            col: sym.col,
            depth,
        });
        if !sym.children.is_empty() {
            flatten_lsp_recursive(&sym.children, depth + 1, out);
        }
    }
}

/// Converts local extracted `OutlineSymbol` entries into popup rows.
#[must_use]
pub(crate) fn entries_from_outline_symbols(symbols: &[OutlineSymbol]) -> Vec<FileStructureEntry> {
    symbols
        .iter()
        .map(|sym| FileStructureEntry {
            name: sym.name.clone(),
            kind: sym.kind.badge(),
            line: sym.line,
            col: sym.col,
            depth: 0,
        })
        .collect()
}
