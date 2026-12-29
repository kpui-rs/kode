// @author kongweiguang
#![deny(unsafe_code)]

//! Stable region identities, topic constants, bitmasks, and emit counters for D6.
//!
//! `WorkbenchApp` mounts seven independent child scopes under `REGION_ROOT` inside KPUI's
//! `LayoutForest`. All reducers and platform event hooks declare changes strictly using these
//! stable `RegionId` and `TopicId` constants so unrelated regions never re-emit.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::Invalidation;
use kpui::prelude::{RegionId, ScopeId, TopicId, Tx};

/// Root shell region owning the outer layout, splitters, stripes, and child scope mounts.
pub(crate) const REGION_ROOT: RegionId = RegionId::ROOT;
/// Compact topbar region.
pub(crate) const REGION_TOPBAR: RegionId = RegionId::from_raw(10);
/// Left dock region (Explorer, Commit, Search, or relocated tool).
pub(crate) const REGION_LEFT: RegionId = RegionId::from_raw(11);
/// Center editor area region (tabs, editor canvas, preview, diff, split).
pub(crate) const REGION_EDITOR: RegionId = RegionId::from_raw(12);
/// Bottom drawer region (Terminal, Git Log, Problems, Output, or relocated tool).
pub(crate) const REGION_BOTTOM: RegionId = RegionId::from_raw(13);
/// Right dock region (Outline, Notifications, or relocated tool).
pub(crate) const REGION_RIGHT: RegionId = RegionId::from_raw(14);
/// Compact bottom statusbar region.
pub(crate) const REGION_STATUS: RegionId = RegionId::from_raw(15);
/// Topmost overlay region (popups, menus, dialogs, tooltips, toasts, close veto).
pub(crate) const REGION_OVERLAY: RegionId = RegionId::from_raw(16);

/// Topic subscribed by `REGION_ROOT`.
pub(crate) const TOPIC_ROOT: TopicId = TopicId(1);
/// Topic subscribed by `REGION_TOPBAR`.
pub(crate) const TOPIC_TOPBAR: TopicId = TopicId(2);
/// Topic subscribed by `REGION_LEFT`.
pub(crate) const TOPIC_LEFT: TopicId = TopicId(3);
/// Topic subscribed by `REGION_EDITOR`.
pub(crate) const TOPIC_EDITOR: TopicId = TopicId(4);
/// Topic subscribed by `REGION_BOTTOM`.
pub(crate) const TOPIC_BOTTOM: TopicId = TopicId(5);
/// Topic subscribed by `REGION_RIGHT`.
pub(crate) const TOPIC_RIGHT: TopicId = TopicId(6);
/// Topic subscribed by `REGION_STATUS`.
pub(crate) const TOPIC_STATUS: TopicId = TopicId(7);
/// Topic subscribed by `REGION_OVERLAY`.
pub(crate) const TOPIC_OVERLAY: TopicId = TopicId(8);
/// Shared topic subscribed by all eight regions for theme, language, scale, or workspace changes.
pub(crate) const TOPIC_ALL: TopicId = TopicId(9);
/// Sentinel topic subscribed by no region so no-op mutations stay annotated without re-emitting.
pub(crate) const TOPIC_NONE: TopicId = TopicId(99);

/// All eight stable `(RegionId, TopicId)` pairs in canonical mount order.
pub(crate) const ALL_REGION_TOPICS: [(RegionId, TopicId); 8] = [
    (REGION_ROOT, TOPIC_ROOT),
    (REGION_TOPBAR, TOPIC_TOPBAR),
    (REGION_LEFT, TOPIC_LEFT),
    (REGION_EDITOR, TOPIC_EDITOR),
    (REGION_BOTTOM, TOPIC_BOTTOM),
    (REGION_RIGHT, TOPIC_RIGHT),
    (REGION_STATUS, TOPIC_STATUS),
    (REGION_OVERLAY, TOPIC_OVERLAY),
];

/// Holds the concrete `ScopeId` backing each of the eight mounted workbench regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RegionScopes {
    pub(crate) root: ScopeId,
    pub(crate) topbar: ScopeId,
    pub(crate) left: ScopeId,
    pub(crate) editor: ScopeId,
    pub(crate) bottom: ScopeId,
    pub(crate) right: ScopeId,
    pub(crate) status: ScopeId,
    pub(crate) overlay: ScopeId,
}

impl RegionScopes {
    /// Returns all eight mounted scopes in canonical order (`root` first).
    #[must_use]
    pub(crate) const fn all(&self) -> [ScopeId; 8] {
        [
            self.root,
            self.topbar,
            self.left,
            self.editor,
            self.bottom,
            self.right,
            self.status,
            self.overlay,
        ]
    }

    /// Maps a committed `ScopeId` back to its stable `RegionId`, if known.
    #[must_use]
    pub(crate) fn region_of(&self, scope: ScopeId) -> Option<RegionId> {
        if scope == self.root {
            Some(REGION_ROOT)
        } else if scope == self.topbar {
            Some(REGION_TOPBAR)
        } else if scope == self.left {
            Some(REGION_LEFT)
        } else if scope == self.editor {
            Some(REGION_EDITOR)
        } else if scope == self.bottom {
            Some(REGION_BOTTOM)
        } else if scope == self.right {
            Some(REGION_RIGHT)
        } else if scope == self.status {
            Some(REGION_STATUS)
        } else if scope == self.overlay {
            Some(REGION_OVERLAY)
        } else {
            None
        }
    }

    /// Maps a stable `RegionId` to its backing `ScopeId`, if known.
    #[allow(dead_code, reason = "Public internal lookup paired with region_of")]
    #[must_use]
    pub(crate) fn scope_for(&self, region: RegionId) -> Option<ScopeId> {
        match region {
            REGION_ROOT => Some(self.root),
            REGION_TOPBAR => Some(self.topbar),
            REGION_LEFT => Some(self.left),
            REGION_EDITOR => Some(self.editor),
            REGION_BOTTOM => Some(self.bottom),
            REGION_RIGHT => Some(self.right),
            REGION_STATUS => Some(self.status),
            REGION_OVERLAY => Some(self.overlay),
            _ => None,
        }
    }
}

/// Compact bitmask naming a subset of the eight workbench regions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RegionMask(u16);

impl RegionMask {
    pub(crate) const NONE: Self = Self(0);
    pub(crate) const ROOT: Self = Self(1 << 0);
    pub(crate) const TOPBAR: Self = Self(1 << 1);
    pub(crate) const LEFT: Self = Self(1 << 2);
    pub(crate) const EDITOR: Self = Self(1 << 3);
    pub(crate) const BOTTOM: Self = Self(1 << 4);
    pub(crate) const RIGHT: Self = Self(1 << 5);
    pub(crate) const STATUS: Self = Self(1 << 6);
    pub(crate) const OVERLAY: Self = Self(1 << 7);
    pub(crate) const ALL: Self = Self(0x00FF);

    /// Returns the union of two masks.
    #[must_use]
    pub(crate) const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Reports whether every bit in `other` is present in `self`.
    #[must_use]
    pub(crate) const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Reports whether no regions are marked.
    #[must_use]
    pub(crate) const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Reports whether all eight regions are marked.
    #[must_use]
    pub(crate) const fn is_all(self) -> bool {
        (self.0 & Self::ALL.0) == Self::ALL.0
    }

    /// Returns the mask containing the dock hosting the given area.
    #[must_use]
    pub(crate) const fn for_dock_area(
        area: crate::workbench_app::shell_state::DockArea,
    ) -> Self {
        match area {
            crate::workbench_app::shell_state::DockArea::Left => Self::LEFT,
            crate::workbench_app::shell_state::DockArea::Right => Self::RIGHT,
            crate::workbench_app::shell_state::DockArea::Bottom => Self::BOTTOM,
        }
    }

    /// Converts this mask into a scoped `kpui::Invalidation`.
    #[must_use]
    pub(crate) fn to_invalidation(self) -> Invalidation {
        if self.is_empty() {
            return Invalidation::none();
        }
        if self.is_all() {
            return Invalidation::all();
        }
        let mut regions = Vec::with_capacity(8);
        for (bit, region) in [
            (Self::ROOT, REGION_ROOT),
            (Self::TOPBAR, REGION_TOPBAR),
            (Self::LEFT, REGION_LEFT),
            (Self::EDITOR, REGION_EDITOR),
            (Self::BOTTOM, REGION_BOTTOM),
            (Self::RIGHT, REGION_RIGHT),
            (Self::STATUS, REGION_STATUS),
            (Self::OVERLAY, REGION_OVERLAY),
        ] {
            if self.contains(bit) {
                regions.push(region);
            }
        }
        Invalidation::regions(regions)
    }

    /// Records exact topic changes on a reducer transaction.
    ///
    /// Emits `TOPIC_NONE` when empty so KPUI never treats the mutation as unannotated and falls
    /// back to `emit_all_scopes`.
    pub(crate) fn record_topics(self, tx: &mut Tx) {
        if self.is_empty() {
            tx.changed(TOPIC_NONE);
            return;
        }
        if self.is_all() {
            tx.changed(TOPIC_ALL);
            return;
        }
        for (bit, topic) in [
            (Self::ROOT, TOPIC_ROOT),
            (Self::TOPBAR, TOPIC_TOPBAR),
            (Self::LEFT, TOPIC_LEFT),
            (Self::EDITOR, TOPIC_EDITOR),
            (Self::BOTTOM, TOPIC_BOTTOM),
            (Self::RIGHT, TOPIC_RIGHT),
            (Self::STATUS, TOPIC_STATUS),
            (Self::OVERLAY, TOPIC_OVERLAY),
        ] {
            if self.contains(bit) {
                tx.changed(topic);
            }
        }
    }
}

/// Immutable snapshot of per-region emit invocations.
#[cfg_attr(not(test), allow(dead_code, reason = "Read by tests and frame-timing diagnostics"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RegionEmitCounts {
    pub(crate) root: u64,
    pub(crate) topbar: u64,
    pub(crate) left: u64,
    pub(crate) editor: u64,
    pub(crate) bottom: u64,
    pub(crate) right: u64,
    pub(crate) status: u64,
    pub(crate) overlay: u64,
}

impl RegionEmitCounts {
    /// Returns the total emit count across all eight regions.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn total(&self) -> u64 {
        self.root
            + self.topbar
            + self.left
            + self.editor
            + self.bottom
            + self.right
            + self.status
            + self.overlay
    }
}

/// Lock-free emit counter bundle active only in tests or when `KPUI_FRAME_TIMING` is set.
#[derive(Debug, Default)]
pub(crate) struct RegionEmitCounters {
    root: AtomicU64,
    topbar: AtomicU64,
    left: AtomicU64,
    editor: AtomicU64,
    bottom: AtomicU64,
    right: AtomicU64,
    status: AtomicU64,
    overlay: AtomicU64,
}

impl RegionEmitCounters {
    /// Returns whether per-region emit counting is enabled for this process.
    #[inline]
    pub(crate) fn enabled() -> bool {
        if cfg!(test) {
            return true;
        }
        static TIMING_ENABLED: OnceLock<bool> = OnceLock::new();
        *TIMING_ENABLED.get_or_init(|| std::env::var_os("KPUI_FRAME_TIMING").is_some())
    }

    /// Increments the counter for `region` when emit counting is enabled.
    #[inline]
    pub(crate) fn record(&self, region: RegionId) {
        if !Self::enabled() {
            return;
        }
        let slot = match region {
            REGION_ROOT => &self.root,
            REGION_TOPBAR => &self.topbar,
            REGION_LEFT => &self.left,
            REGION_EDITOR => &self.editor,
            REGION_BOTTOM => &self.bottom,
            REGION_RIGHT => &self.right,
            REGION_STATUS => &self.status,
            REGION_OVERLAY => &self.overlay,
            _ => return,
        };
        slot.fetch_add(1, Ordering::Relaxed);
    }

    /// Returns a relaxed point-in-time snapshot of all eight region counters.
    #[cfg_attr(not(test), allow(dead_code, reason = "Read by tests and frame-timing diagnostics"))]
    #[must_use]
    pub(crate) fn snapshot(&self) -> RegionEmitCounts {
        RegionEmitCounts {
            root: self.root.load(Ordering::Relaxed),
            topbar: self.topbar.load(Ordering::Relaxed),
            left: self.left.load(Ordering::Relaxed),
            editor: self.editor.load(Ordering::Relaxed),
            bottom: self.bottom.load(Ordering::Relaxed),
            right: self.right.load(Ordering::Relaxed),
            status: self.status.load(Ordering::Relaxed),
            overlay: self.overlay.load(Ordering::Relaxed),
        }
    }

    /// Resets every region counter back to zero.
    pub(crate) fn reset(&self) {
        self.root.store(0, Ordering::Relaxed);
        self.topbar.store(0, Ordering::Relaxed);
        self.left.store(0, Ordering::Relaxed);
        self.editor.store(0, Ordering::Relaxed);
        self.bottom.store(0, Ordering::Relaxed);
        self.right.store(0, Ordering::Relaxed);
        self.status.store(0, Ordering::Relaxed);
        self.overlay.store(0, Ordering::Relaxed);
    }
}
