// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded viewport windowing, scrollbar thumb calculation, and per-pane scroll offsets.

/// Measured visible-row window shared by virtualized lists and scrollbar thumb indicators.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ListViewport {
    pub(crate) first_visible: usize,
    pub(crate) visible_count: usize,
    pub(crate) overscan: usize,
    pub(crate) total_count: usize,
}

impl ListViewport {
    /// Builds a clamped viewport window from `scroll_offset`, `visible_count`, and `total_count`.
    #[must_use]
    pub(crate) fn new(
        scroll_offset: usize,
        visible_count: usize,
        overscan: usize,
        total_count: usize,
    ) -> Self {
        let mut viewport = Self {
            first_visible: scroll_offset,
            visible_count: visible_count.max(1),
            overscan,
            total_count,
        };
        viewport.clamp_scroll();
        viewport
    }

    /// Maximum legal top-row offset so panes never scroll into mostly blank space.
    #[must_use]
    pub(crate) const fn max_offset(&self) -> usize {
        self.total_count.saturating_sub(self.visible_count)
    }

    /// Clamps `first_visible` into `0..=max_offset()`.
    pub(crate) fn clamp_scroll(&mut self) {
        self.first_visible = self.first_visible.min(self.max_offset());
    }

    /// Returns the bounded slice range `start..end` including optional overscan rows.
    #[must_use]
    pub(crate) fn visible_range(&self) -> std::ops::Range<usize> {
        let start = self.first_visible.min(self.total_count);
        let end = start
            .saturating_add(self.visible_count)
            .saturating_add(self.overscan)
            .min(self.total_count);
        start..end
    }

    /// Returns `(top_px, thumb_px)` for a slim vertical scrollbar, or `None` when no overflow exists.
    #[must_use]
    pub(crate) fn scrollbar_thumb(&self, track_px: f32) -> Option<(f32, f32)> {
        if self.total_count <= self.visible_count || !track_px.is_finite() || track_px <= 16.0 {
            return None;
        }
        let ratio = (self.visible_count as f32 / self.total_count as f32).clamp(0.0, 1.0);
        let thumb_px = (track_px * ratio).max(20.0).min(track_px);
        let max_scroll = self.max_offset().max(1) as f32;
        let progress = (self.first_visible as f32 / max_scroll).clamp(0.0, 1.0);
        let top_px = (track_px - thumb_px) * progress;
        Some((top_px, thumb_px))
    }
}

/// Logical scrollable region targeted by node-level wheel routing and committed `EventCtx` bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScrollRegion {
    Editor,
    Preview,
    Diff,
    LeftDock(super::PanelId),
    RightDock(super::PanelId),
    BottomTerminal,
    BottomGitRefs,
    BottomGitGraph,
    BottomGitDetails,
    BottomGitConsole,
    BottomOther(super::PanelId),
}

/// Independent scroll offsets persisted per virtualized workbench pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PaneScrollOffsets {
    pub(crate) explorer: usize,
    pub(crate) search: usize,
    pub(crate) commit: usize,
    pub(crate) outline: usize,
    pub(crate) problems: usize,
    pub(crate) git_refs: usize,
    pub(crate) git_console: usize,
}

impl PaneScrollOffsets {
    /// Applies a signed row delta to `current`, clamping against `total.saturating_sub(visible)`.
    pub(crate) fn step(current: &mut usize, delta: i64, total: usize, visible: usize) -> bool {
        let max_offset = total.saturating_sub(visible.max(1));
        let next = if delta < 0 {
            current.saturating_sub(delta.unsigned_abs() as usize)
        } else {
            current.saturating_add(delta as usize)
        }
        .min(max_offset);
        let changed = next != *current;
        *current = next;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_viewport_clamps_offset_and_computes_scrollbar_thumb() {
        let vp = ListViewport::new(999, 10, 2, 25);
        assert_eq!(vp.first_visible, 15);
        assert_eq!(vp.visible_range(), 15..25);
        let (top, thumb) = vp
            .scrollbar_thumb(200.0)
            .unwrap_or_else(|| panic!("expected thumb"));
        assert!((thumb - 80.0).abs() < 0.01);
        assert!((top - 120.0).abs() < 0.01);
        assert!(
            ListViewport::new(0, 20, 2, 10)
                .scrollbar_thumb(200.0)
                .is_none()
        );
    }
}
