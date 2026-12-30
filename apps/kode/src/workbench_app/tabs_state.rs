// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "Full WP-C3 tab metadata, MRU, drag, and history model shared across UI, input, and tests"
)]

//! Authoritative tab metadata, bounded closed-tab/nav stacks, MRU cycling, and drag state.

pub(crate) mod dock_panes;
pub(crate) mod drag_scroll;
pub(crate) mod reopen;
#[cfg(test)]
mod pin_tests;
#[cfg(test)]
mod reopen_tests;
pub(crate) mod shell;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use crate::workbench_app::chrome::tokens::TAB_UNDERLINE as TAB_UNDERLINE_PX;
#[cfg(test)]
pub(crate) use self::drag_scroll::{disambiguate_tab_titles, sort_pinned_first};
pub(crate) use self::drag_scroll::{
    TabBarScrollState, TabDragReorderState, TabRenameState, clamped_tab_width,
};
pub(crate) use self::shell::TabShellState;

use std::collections::VecDeque;
use std::path::PathBuf;

use kode_core::workspace::GitFileStatus;
use kpui::dock::{DockNodeId, PanelId};
use kpui::types::ScopeId;

pub(crate) const MAX_CLOSED_TABS: usize = 20;
pub(crate) const MAX_NAV_HISTORY: usize = 100;
pub(crate) use crate::workbench_app::chrome::tokens::{
    MIN_SPLIT_PREVIEW_EDITOR_W, TAB_DETACH_OUTSIDE_WINDOW_PX, TAB_DIRTY_DOT_PX,
    TAB_DIVIDER_HEIGHT_PX, TAB_DRAG_DETACH_VERTICAL_PX, TAB_DRAG_REORDER_THRESHOLD_PX,
    TAB_FADE as TAB_EDGE_FADE_PX, TAB_HEIGHT, TAB_ICON_SLOT_PX, TAB_MAX_WIDTH_PX,
    TAB_MIN_W as TAB_MIN_WIDTH_PX,
};
pub(crate) const TAB_REORDER_SLIDE_MS: u64 = 150;
pub(crate) const TAB_SCROLL_FOLLOW_MS: u64 = 125;

/// Three-state view mode for Markdown and other previewable files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum PreviewMode {
    Source = 0,
    #[default]
    Split = 1,
    Preview = 2,
}

impl PreviewMode {
    /// Ordered segmented control entries matching `[Source | Split | Preview]`.
    pub(crate) const ALL: [Self; 3] = [Self::Source, Self::Split, Self::Preview];

    /// Encodes this mode into a compact route payload.
    pub(crate) const fn raw(self) -> u64 {
        self as u64
    }

    /// Decodes a compact route payload into a `PreviewMode`.
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Source),
            1 => Some(Self::Split),
            2 => Some(Self::Preview),
            _ => None,
        }
    }

    /// Returns whether side-by-side `Split` mode is allowed at `editor_w` logical pixels.
    pub(crate) fn is_split_allowed(editor_w: f32) -> bool {
        editor_w.is_finite() && editor_w >= MIN_SPLIT_PREVIEW_EDITOR_W
    }

    /// Disables `Split` automatically when `editor_w < 484.0` so panes never collapse too narrow.
    pub(crate) fn effective_for_width(self, editor_w: f32) -> Self {
        if self == Self::Split && !Self::is_split_allowed(editor_w) {
            Self::Source
        } else {
            self
        }
    }

    /// Tooltip label shown on hover for this pure-icon toggle segment.
    pub(crate) fn tooltip(self) -> String {
        match self {
            Self::Source => crate::workbench_app::i18n::tr("editor-md-mode-source"),
            Self::Split => crate::workbench_app::i18n::tr("editor-md-mode-split"),
            Self::Preview => crate::workbench_app::i18n::tr("editor-md-mode-preview"),
        }
    }

    /// Returns the default preview mode for `path` (`.md`/`.markdown` default to `Split`).
    pub(crate) fn default_for_path(path: &str) -> Option<Self> {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".md") || lower.ends_with(".markdown") {
            Some(Self::Split)
        } else if lower.ends_with(".svg") || lower.ends_with(".csv") {
            Some(Self::Source)
        } else {
            None
        }
    }
}

/// Visual content rendered inside the reusable `16x16` right-hand status slot of one tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabSlotVisual {
    /// Unsaved `6x6` accent dot (shown at rest for dirty normal or dirty pinned tabs).
    DirtyDot,
    /// `16x16` pin icon (shown on pinned tabs when clean or hovered).
    PinIcon,
    /// `16x16` close `x` icon (shown on unpinned tabs when clean or hovered).
    CloseIcon,
}

/// Presentation metadata owned by `kode` for one mounted editor tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabMeta {
    pub(crate) scope_id: ScopeId,
    pub(crate) panel_id: PanelId,
    pub(crate) path: Option<PathBuf>,
    pub(crate) title: String,
    pub(crate) dirty: bool,
    pub(crate) pinned: bool,
    pub(crate) is_preview: bool,
    pub(crate) preview_mode: Option<PreviewMode>,
    pub(crate) git_status: GitFileStatus,
}

impl TabMeta {
    /// Promotes a temporary italic preview tab into a persistent normal tab.
    pub(crate) fn promote_preview(&mut self) {
        self.is_preview = false;
    }

    /// Marks the tab modified and automatically promotes a preview tab so edits are never evicted.
    pub(crate) fn mark_dirty(&mut self, dirty: bool) {
        self.dirty = dirty;
        if dirty {
            self.is_preview = false;
        }
    }

    /// Pins this tab (promoting it out of preview mode).
    pub(crate) fn set_pinned(&mut self, pinned: bool) {
        self.pinned = pinned;
        if pinned {
            self.is_preview = false;
        }
    }

    /// Resolves the `16x16` right-slot visual enforcing the pinned+dirty dot rule.
    pub(crate) const fn slot_visual(&self, hovered: bool) -> TabSlotVisual {
        if self.pinned {
            if self.dirty && !hovered {
                TabSlotVisual::DirtyDot
            } else {
                TabSlotVisual::PinIcon
            }
        } else if self.dirty && !hovered {
            TabSlotVisual::DirtyDot
        } else {
            TabSlotVisual::CloseIcon
        }
    }

    /// Returns whether this tab is eligible for middle-click close (pinned tabs ignore it).
    pub(crate) const fn accepts_middle_click_close(&self) -> bool {
        !self.pinned
    }
}

/// Snapshot of a closed tab retained for LIFO reopen (`MAX_CLOSED_TABS = 20`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClosedTabRecord {
    pub(crate) path: PathBuf,
    pub(crate) cursor: (u32, u32),
    pub(crate) scroll_y: f32,
    pub(crate) pane_id: DockNodeId,
    pub(crate) tab_index: usize,
}

/// Bounded LIFO stack of recently closed tabs (`MAX_CLOSED_TABS = 20`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ClosedTabStack {
    items: VecDeque<ClosedTabRecord>,
}

impl ClosedTabStack {
    /// Creates an empty bounded closed-tab stack.
    pub(crate) const fn new() -> Self {
        Self {
            items: VecDeque::new(),
        }
    }

    /// Pushes a closed tab record, evicting the oldest entry once length reaches `20`.
    pub(crate) fn push(&mut self, record: ClosedTabRecord) {
        if self.items.len() >= MAX_CLOSED_TABS {
            self.items.pop_front();
        }
        self.items.push_back(record);
    }

    /// Pops the most recently closed tab record in LIFO order.
    pub(crate) fn pop(&mut self) -> Option<ClosedTabRecord> {
        self.items.pop_back()
    }

    /// Returns the number of retained closed tab records (always `<= 20`).
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns whether no closed tabs are retained.
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Iterates retained records from oldest to newest.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &ClosedTabRecord> {
        self.items.iter()
    }
}

/// Same-file line proximity within which consecutive navigation stops coalesce into one frame.
pub(crate) const NAV_DEDUP_LINE_DISTANCE: u32 = 5;

/// Global back/forward navigation stack bounded to `100` entries per direction.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct NavigationHistory {
    back: Vec<(PathBuf, u32, u32)>,
    forward: Vec<(PathBuf, u32, u32)>,
    last_edit: Option<(PathBuf, u32, u32)>,
}

impl NavigationHistory {
    /// Creates an empty navigation history.
    pub(crate) const fn new() -> Self {
        Self {
            back: Vec::new(),
            forward: Vec::new(),
            last_edit: None,
        }
    }

    /// Returns whether two entries point at the same normalized file within `< 5` lines.
    pub(crate) fn is_near(a: &(PathBuf, u32, u32), b: &(PathBuf, u32, u32)) -> bool {
        let pa = a.0.to_string_lossy().replace('\\', "/");
        let pb = b.0.to_string_lossy().replace('\\', "/");
        pa == pb && a.1.abs_diff(b.1) < NAV_DEDUP_LINE_DISTANCE
    }

    /// Records the most recent edit coordinate for quick jump-back navigation.
    pub(crate) fn record_edit(&mut self, path: PathBuf, cursor: (u32, u32)) {
        self.last_edit = Some((path, cursor.0, cursor.1));
    }

    /// Returns the most recently recorded edit location, if any.
    pub(crate) fn last_edit_location(&self) -> Option<&(PathBuf, u32, u32)> {
        self.last_edit.as_ref()
    }

    /// Records a location jump and clears the forward stack, deduplicating same-file entries
    /// within `< NAV_DEDUP_LINE_DISTANCE` lines and bounding capacity to `MAX_NAV_HISTORY`.
    pub(crate) fn record(&mut self, path: PathBuf, cursor: (u32, u32)) {
        let entry = (path, cursor.0, cursor.1);
        if let Some(last) = self.back.last_mut()
            && Self::is_near(last, &entry)
        {
            *last = entry;
            self.forward.clear();
            return;
        }
        if self.back.len() >= MAX_NAV_HISTORY {
            self.back.remove(0);
        }
        self.back.push(entry);
        self.forward.clear();
    }

    /// Pops one raw entry from the back stack without mutating the forward stack.
    pub(crate) fn pop_back_raw(&mut self) -> Option<(PathBuf, u32, u32)> {
        self.back.pop()
    }

    /// Pops one raw entry from the forward stack without mutating the back stack.
    pub(crate) fn pop_forward_raw(&mut self) -> Option<(PathBuf, u32, u32)> {
        self.forward.pop()
    }

    /// Pushes an entry onto the back stack, deduplicating adjacent entries within `< 5` lines.
    pub(crate) fn push_back_dedup(&mut self, entry: (PathBuf, u32, u32)) {
        if let Some(last) = self.back.last_mut()
            && Self::is_near(last, &entry)
        {
            *last = entry;
            return;
        }
        if self.back.len() >= MAX_NAV_HISTORY {
            self.back.remove(0);
        }
        self.back.push(entry);
    }

    /// Pushes an entry onto the forward stack, deduplicating adjacent entries within `< 5` lines.
    pub(crate) fn push_forward_dedup(&mut self, entry: (PathBuf, u32, u32)) {
        if let Some(last) = self.forward.last_mut()
            && Self::is_near(last, &entry)
        {
            *last = entry;
            return;
        }
        if self.forward.len() >= MAX_NAV_HISTORY {
            self.forward.remove(0);
        }
        self.forward.push(entry);
    }

    /// Steps backward from `current`, skipping adjacent duplicates and pushing `current` forward.
    pub(crate) fn go_back(
        &mut self,
        current: Option<(PathBuf, u32, u32)>,
    ) -> Option<(PathBuf, u32, u32)> {
        let target = loop {
            let candidate = self.back.pop()?;
            if current.as_ref().is_some_and(|cur| Self::is_near(&candidate, cur)) {
                continue;
            }
            break candidate;
        };
        if let Some(cur) = current {
            self.push_forward_dedup(cur);
        }
        Some(target)
    }

    /// Steps forward from `current`, skipping adjacent duplicates and pushing `current` back.
    pub(crate) fn go_forward(
        &mut self,
        current: Option<(PathBuf, u32, u32)>,
    ) -> Option<(PathBuf, u32, u32)> {
        let target = loop {
            let candidate = self.forward.pop()?;
            if current.as_ref().is_some_and(|cur| Self::is_near(&candidate, cur)) {
                continue;
            }
            break candidate;
        };
        if let Some(cur) = current {
            self.push_back_dedup(cur);
        }
        Some(target)
    }

    /// Returns whether backward navigation is available.
    pub(crate) fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    /// Returns whether forward navigation is available.
    pub(crate) fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Returns the number of retained backward history entries.
    pub(crate) fn back_len(&self) -> usize {
        self.back.len()
    }

    /// Returns the number of retained forward history entries.
    pub(crate) fn forward_len(&self) -> usize {
        self.forward.len()
    }
}

/// Per-pane MRU order that stays frozen while `Ctrl+Tab` cycling is in progress.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MruOrder {
    order: Vec<ScopeId>,
    cycling_index: Option<usize>,
}

impl MruOrder {
    /// Creates an empty MRU order tracker.
    pub(crate) const fn new() -> Self {
        Self {
            order: Vec::new(),
            cycling_index: None,
        }
    }

    /// Ensures `scope` is tracked (appended at the tail if missing) without disturbing head.
    pub(crate) fn register(&mut self, scope: ScopeId) {
        if !self.order.contains(&scope) {
            self.order.push(scope);
        }
    }

    /// Removes `scope` from the MRU list and clamps any active cycle cursor.
    pub(crate) fn remove(&mut self, scope: ScopeId) {
        self.order.retain(|&s| s != scope);
        if self.order.is_empty() {
            self.cycling_index = None;
        } else if let Some(idx) = self.cycling_index {
            self.cycling_index = Some(idx.min(self.order.len() - 1));
        }
    }

    /// Moves `scope` immediately to `mru[0]` outside of a `Ctrl+Tab` cycling gesture.
    pub(crate) fn commit_active(&mut self, scope: ScopeId) {
        self.order.retain(|&s| s != scope);
        self.order.insert(0, scope);
        self.cycling_index = None;
    }

    /// Returns the current immutable MRU slice (head is most recently used).
    pub(crate) fn ordered(&self) -> &[ScopeId] {
        &self.order
    }

    /// Returns whether the `Ctrl+Tab` MRU switcher overlay is currently cycling.
    pub(crate) const fn is_cycling(&self) -> bool {
        self.cycling_index.is_some()
    }

    /// Returns the currently highlighted index inside `ordered()` while cycling.
    pub(crate) const fn cycling_index(&self) -> Option<usize> {
        self.cycling_index
    }

    /// Returns the currently highlighted `ScopeId` while cycling.
    pub(crate) fn selected_scope(&self) -> Option<ScopeId> {
        let idx = self.cycling_index?;
        self.order.get(idx).copied()
    }

    /// Advances the cycle cursor without mutating `order` until `commit_cycle()`.
    pub(crate) fn step_cycle(&mut self, reverse: bool) -> Option<ScopeId> {
        let len = self.order.len();
        if len == 0 {
            return None;
        }
        let next = match self.cycling_index {
            None => {
                if len == 1 {
                    0
                } else if reverse {
                    len - 1
                } else {
                    1
                }
            }
            Some(cur) => {
                if reverse {
                    (cur + len - 1) % len
                } else {
                    (cur + 1) % len
                }
            }
        };
        self.cycling_index = Some(next);
        self.order.get(next).copied()
    }

    /// Commits the highlighted tab to `mru[0]` when `Ctrl` is released or `Enter` is pressed.
    pub(crate) fn commit_cycle(&mut self) -> Option<ScopeId> {
        let selected = self.selected_scope()?;
        self.commit_active(selected);
        Some(selected)
    }

    /// Cancels `Ctrl+Tab` cycling without altering the underlying MRU order.
    pub(crate) fn cancel_cycle(&mut self) {
        self.cycling_index = None;
    }
}
