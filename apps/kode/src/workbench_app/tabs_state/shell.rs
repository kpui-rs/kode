// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "Live WP-C3 tab shell state consumed by tabbar, overlays, input, and tests"
)]

//! Consolidated live tab interaction state attached to `Wave6ShellState`.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    ClosedTabRecord, ClosedTabStack, MruOrder, NavigationHistory, PreviewMode,
    TabBarScrollState, TabDragReorderState, TabRenameState,
};

/// Single-field WP-C3 tab UI state keeping `shell_state/overlays.rs` changes minimal.
#[derive(Clone, Debug, Default)]
pub(crate) struct TabShellState {
    pub(crate) pinned_views: BTreeSet<u64>,
    pub(crate) preview_views: BTreeSet<u64>,
    pub(crate) preview_modes: BTreeMap<u64, PreviewMode>,
    pub(crate) closed_tabs: ClosedTabStack,
    pub(crate) nav_history: NavigationHistory,
    pub(crate) mru: MruOrder,
    pub(crate) rename: Option<TabRenameState>,
    pub(crate) drag: Option<TabDragReorderState>,
    pub(crate) scroll: TabBarScrollState,
    pub(crate) hovered_tab: Option<u64>,
    pub(crate) mru_overlay_open: bool,
    pub(crate) mru_ctrl_held: bool,
    pub(crate) tab_order_override: Vec<u64>,
    pub(crate) scroll_offset: usize,
    pub(crate) last_active_view: Option<u64>,
    pub(crate) dragging_view: Option<u64>,
}

impl TabShellState {
    /// Returns the active preview mode for a tab, defaulting Markdown files to `Split`.
    pub(crate) fn preview_mode_for(&self, view_raw: u64, path: &str) -> Option<PreviewMode> {
        if let Some(&mode) = self.preview_modes.get(&view_raw) {
            return Some(mode);
        }
        PreviewMode::default_for_path(path)
    }

    /// Stores the chosen preview mode for `view_raw`.
    pub(crate) fn set_preview_mode(&mut self, view_raw: u64, mode: PreviewMode) {
        self.preview_modes.insert(view_raw, mode);
    }

    /// Returns whether `view_raw` is pinned.
    pub(crate) fn is_pinned(&self, view_raw: u64) -> bool {
        self.pinned_views.contains(&view_raw)
    }

    /// Toggles pinned state for `view_raw` and promotes it out of preview mode when pinned.
    pub(crate) fn toggle_pin(&mut self, view_raw: u64) -> bool {
        if self.pinned_views.remove(&view_raw) {
            false
        } else {
            self.preview_views.remove(&view_raw);
            self.pinned_views.insert(view_raw);
            true
        }
    }

    /// Toggles pin state while keeping pinned tabs grouped as a contiguous left prefix.
    ///
    /// Pinning moves `view_raw` to the end of the pinned prefix; unpinning moves it immediately
    /// after the remaining pinned prefix so the visual transition is deterministic.
    pub(crate) fn toggle_pin_in_order(&mut self, view_raw: u64, live: &[u64]) -> bool {
        self.sync_tab_order(live);
        self.enforce_pinned_prefix();
        let now_pinned = self.toggle_pin(view_raw);
        if let Some(pos) = self.tab_order_override.iter().position(|&id| id == view_raw) {
            let moved = self.tab_order_override.remove(pos);
            let insert_at = self
                .tab_order_override
                .iter()
                .take_while(|id| self.pinned_views.contains(id))
                .count();
            self.tab_order_override.insert(insert_at, moved);
        }
        now_pinned
    }

    /// Stably partitions pinned tabs ahead of unpinned tabs inside `tab_order_override`.
    fn enforce_pinned_prefix(&mut self) {
        let pinned = &self.pinned_views;
        self.tab_order_override.sort_by_key(|id| !pinned.contains(id));
    }

    /// Returns the authoritative visual tab order with pinned tabs stably grouped on the left.
    #[must_use]
    pub(crate) fn visual_tab_order(&self, live: &[u64]) -> Vec<u64> {
        let mut order: Vec<u64> = self
            .tab_order_override
            .iter()
            .copied()
            .filter(|id| live.contains(id))
            .collect();
        for &id in live {
            if !order.contains(&id) {
                order.push(id);
            }
        }
        order.sort_by_key(|id| !self.pinned_views.contains(id));
        order
    }

    /// Computes a lightweight hash of pin flags and tab order for scoped editor invalidation.
    #[must_use]
    pub(crate) fn pinning_signature(&self) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for &id in &self.pinned_views {
            hash ^= id.rotate_left(13);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3_u64);
        }
        hash ^= 0x9e37_79b9_7f4a_7c15_u64;
        for &id in &self.tab_order_override {
            hash ^= id;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3_u64);
        }
        hash
    }

    /// Returns whether `view_raw` is currently a temporary italic preview tab.
    pub(crate) fn is_preview(&self, view_raw: u64) -> bool {
        self.preview_views.contains(&view_raw) && !self.pinned_views.contains(&view_raw)
    }

    /// Opens `view_raw` as a temporary preview tab unless it is already pinned.
    pub(crate) fn mark_preview(&mut self, view_raw: u64) {
        if !self.pinned_views.contains(&view_raw) {
            self.preview_views.insert(view_raw);
        }
    }

    /// Promotes a preview tab into a persistent normal tab.
    pub(crate) fn promote_preview(&mut self, view_raw: u64) {
        self.preview_views.remove(&view_raw);
    }

    /// Records a closed tab onto the bounded 20-entry LIFO stack and clears per-view flags.
    pub(crate) fn record_closed(&mut self, view_raw: u64, record: ClosedTabRecord) {
        self.pinned_views.remove(&view_raw);
        self.preview_views.remove(&view_raw);
        self.preview_modes.remove(&view_raw);
        self.tab_order_override.retain(|&id| id != view_raw);
        self.closed_tabs.push(record);
    }

    /// Opens or advances the `Ctrl+Tab` MRU switcher without mutating MRU order while held.
    pub(crate) fn step_mru_overlay(&mut self, live_views: &[u64], reverse: bool) -> Option<u64> {
        use kpui::types::ScopeId;
        for &vid in live_views {
            self.mru.register(ScopeId::from_raw(vid + 1));
        }
        let target = self.mru.step_cycle(reverse)?;
        self.mru_overlay_open = true;
        self.mru_ctrl_held = true;
        Some(target.raw().saturating_sub(1))
    }

    /// Commits the highlighted MRU tab selection when `Ctrl` is released or `Enter` is pressed.
    pub(crate) fn commit_mru_overlay(&mut self) -> Option<u64> {
        self.mru_overlay_open = false;
        self.mru_ctrl_held = false;
        self.mru
            .commit_cycle()
            .map(|scope| scope.raw().saturating_sub(1))
    }

    /// Cancels the MRU switcher overlay without changing MRU order.
    pub(crate) fn cancel_mru_overlay(&mut self) {
        self.mru_overlay_open = false;
        self.mru_ctrl_held = false;
        self.mru.cancel_cycle();
    }

    /// Synchronizes `tab_order_override` with live view IDs (preserving custom order and pinned prefix).
    pub(crate) fn sync_tab_order(&mut self, live: &[u64]) {
        self.tab_order_override.retain(|id| live.contains(id));
        for &id in live {
            if !self.tab_order_override.contains(&id) {
                self.tab_order_override.push(id);
            }
        }
        self.enforce_pinned_prefix();
    }

    /// Reorders `from_view` into `to_view`'s slot within its pinned/unpinned group without unmount.
    pub(crate) fn reorder_tab(&mut self, from_view: u64, to_view: u64, live: &[u64]) -> bool {
        if from_view == to_view {
            return false;
        }
        self.sync_tab_order(live);
        let Some(from_idx) = self.tab_order_override.iter().position(|&id| id == from_view) else {
            return false;
        };
        let Some(raw_to_idx) = self.tab_order_override.iter().position(|&id| id == to_view) else {
            return false;
        };
        let pinned_count = self
            .tab_order_override
            .iter()
            .take_while(|id| self.pinned_views.contains(id))
            .count();
        let to_idx = if self.is_pinned(from_view) {
            raw_to_idx.min(pinned_count.saturating_sub(1))
        } else {
            raw_to_idx.max(pinned_count)
        };
        if from_idx == to_idx {
            return false;
        }
        let moved = self.tab_order_override.remove(from_idx);
        self.tab_order_override.insert(to_idx, moved);
        true
    }

    /// Shifts horizontal tab-rail scroll offset clamped safely to `0..total.saturating_sub(1)`.
    pub(crate) fn scroll_tabs_by(&mut self, delta: isize, total: usize) {
        let max_offset = total.saturating_sub(1);
        self.scroll_offset = if delta < 0 {
            self.scroll_offset.saturating_sub(delta.unsigned_abs())
        } else {
            self.scroll_offset.saturating_add(delta as usize)
        }
        .min(max_offset);
    }

    /// Resets manual scroll offset when switching active tabs so the new tab is always revealed.
    pub(crate) fn reveal_active_tab(&mut self, active_raw: Option<u64>) {
        if active_raw != self.last_active_view {
            self.last_active_view = active_raw;
            self.scroll_offset = 0;
        }
    }
}
