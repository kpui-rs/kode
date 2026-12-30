// @author kongweiguang
#![deny(unsafe_code)]

//! Pending navigation feedback, caret notices, hover scrolling, and saved scroll marks.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use kode_lsp::{HoverBlock, HoverCardModel, HoverDwellTrigger, NavLocation};

use super::{ActiveHoverPopup, HoverAnchor, LspBridge, PointerHover, intelligence};
use crate::workbench_app::lsp::real_ops::async_navigation::NavigationKind;

/// Delay before a pending navigation request reveals its loading indicator.
pub(crate) const NAVIGATION_LOADING_DELAY: Duration = Duration::from_millis(300);
/// Lifetime of a transient near-caret navigation notice.
const NAVIGATION_NOTICE_TTL: Duration = Duration::from_millis(1600);

/// Identifies which transient overlay currently occupies the feedback slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FeedbackOverlayKind {
    Loading,
    Notice,
}

/// In-flight navigation request metadata used for non-flickering feedback.
#[derive(Clone, Debug)]
struct PendingNavigation {
    _kind: NavigationKind,
    started_at: Instant,
    loading_visible: bool,
}

/// Transient navigation UI state owned by [`LspBridge`].
#[derive(Clone, Debug, Default)]
pub(crate) struct NavigationFeedback {
    pending: Option<PendingNavigation>,
    overlay: Option<ActiveHoverPopup>,
    overlay_kind: Option<FeedbackOverlayKind>,
    notice_expires_at: Option<Instant>,
    hover_scroll: usize,
    hover_scroll_px: f32,
    hover_revision: u64,
    stream_active: bool,
    saved_scrolls: HashMap<NavLocation, u64>,
}

impl NavigationFeedback {
    /// Returns the transient overlay, if one is active.
    pub(super) const fn overlay(&self) -> Option<&ActiveHoverPopup> {
        self.overlay.as_ref()
    }

    /// Resets the hover content scroll offset and bumps overlay revision for redraw.
    pub(super) fn reset_hover_scroll(&mut self) {
        self.hover_scroll = 0;
        self.hover_scroll_px = 0.0;
        self.bump_hover_revision();
    }

    /// Advances the hover overlay revision so content or scroll swaps always re-emit.
    pub(super) fn bump_hover_revision(&mut self) {
        self.hover_revision = self.hover_revision.wrapping_add(1);
    }
}

impl LspBridge {
    /// Records a navigation request immediately without showing the loading indicator yet.
    pub(crate) fn begin_navigation_feedback(
        &mut self,
        kind: NavigationKind,
        anchor: Option<(i32, i32)>,
        now: Instant,
    ) {
        self.feedback.pending = Some(PendingNavigation {
            _kind: kind,
            started_at: now,
            loading_visible: false,
        });
        self.feedback.notice_expires_at = None;
        self.feedback.overlay_kind = Some(FeedbackOverlayKind::Loading);
        self.feedback.overlay = Some(ActiveHoverPopup {
            card: HoverCardModel {
                blocks: Vec::new(),
                range: None,
            },
            anchor: anchor.map_or(HoverAnchor::Caret, |(x, y)| HoverAnchor::Pixel(x, y)),
            anchor_x: anchor.map_or(0, |value| value.0),
            anchor_y: anchor.map_or(0, |value| value.1),
            generation: u64::MAX,
        });
        self.feedback.bump_hover_revision();
    }

    /// Clears pending navigation feedback once the request settles.
    pub(crate) fn finish_navigation_feedback(&mut self) {
        self.feedback.pending = None;
        if self.feedback.overlay_kind == Some(FeedbackOverlayKind::Loading) {
            self.feedback.overlay = None;
            self.feedback.overlay_kind = None;
            self.feedback.notice_expires_at = None;
            self.feedback.bump_hover_revision();
        }
    }

    /// Clears all navigation feedback state after cancellation or workspace changes.
    pub(crate) fn cancel_navigation_feedback(&mut self) {
        self.feedback.pending = None;
        self.feedback.overlay = None;
        self.feedback.overlay_kind = None;
        self.feedback.notice_expires_at = None;
        self.feedback.hover_scroll = 0;
        self.feedback.hover_scroll_px = 0.0;
        self.feedback.bump_hover_revision();
        self.feedback.stream_active = false;
    }

    /// Marks whether a streamed reference result is actively filling the picker.
    pub(crate) fn set_navigation_stream_active(&mut self, active: bool) {
        self.feedback.stream_active = active;
    }

    /// Returns whether a streamed reference result is active.
    pub(crate) const fn navigation_stream_active(&self) -> bool {
        self.feedback.stream_active
    }

    /// Advances delayed loading and notice expiry, returning true when the UI changed.
    pub(crate) fn poll_navigation_feedback(&mut self, now: Instant) -> bool {
        let mut changed = false;
        if let Some(pending) = self.feedback.pending.as_mut()
            && !pending.loading_visible
            && now.saturating_duration_since(pending.started_at) >= NAVIGATION_LOADING_DELAY
        {
            pending.loading_visible = true;
            if let Some(overlay) = self.feedback.overlay.as_mut() {
                overlay.card.blocks = vec![HoverBlock::TextLine(crate::workbench_app::i18n::tr(
                    "common-loading",
                ))];
            }
            self.feedback.bump_hover_revision();
            changed = true;
        }
        if let Some(deadline) = self.feedback.notice_expires_at
            && now >= deadline
        {
            self.feedback.notice_expires_at = None;
            if self.feedback.overlay_kind == Some(FeedbackOverlayKind::Notice) {
                self.feedback.overlay = None;
                self.feedback.overlay_kind = None;
            }
            self.feedback.bump_hover_revision();
            changed = true;
        }
        changed
    }

    /// Shows a brief near-caret notice after a zero-target navigation lookup.
    pub(crate) fn show_navigation_notice(
        &mut self,
        text: String,
        anchor: Option<(i32, i32)>,
        now: Instant,
    ) {
        self.feedback.pending = None;
        self.feedback.overlay_kind = Some(FeedbackOverlayKind::Notice);
        self.feedback.notice_expires_at = Some(now + NAVIGATION_NOTICE_TTL);
        self.feedback.overlay = Some(ActiveHoverPopup {
            card: HoverCardModel {
                blocks: vec![HoverBlock::TextLine(text)],
                range: None,
            },
            anchor: anchor.map_or(HoverAnchor::Caret, |(x, y)| HoverAnchor::Pixel(x, y)),
            anchor_x: anchor.map_or(0, |value| value.0),
            anchor_y: anchor.map_or(0, |value| value.1),
            generation: u64::MAX,
        });
    }

    /// Returns whether a navigation request is still pending.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Exercised by E6 feedback regression tests")
    )]
    pub(crate) fn navigation_feedback_pending(&self) -> bool {
        self.feedback.pending.is_some()
    }

    /// Returns whether the delayed loading indicator is currently visible.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Exercised by E6 feedback regression tests")
    )]
    pub(crate) fn navigation_loading_visible(&self) -> bool {
        self.feedback
            .pending
            .as_ref()
            .is_some_and(|pending| pending.loading_visible)
    }

    /// Returns the persisted scroll line for a navigation destination, if any.
    pub(crate) fn saved_scroll_for(&self, location: &NavLocation) -> Option<u64> {
        self.feedback.saved_scrolls.get(location).copied()
    }

    /// Remembers the scroll line captured before leaving a navigation location.
    pub(crate) fn remember_origin_scroll(&mut self, location: NavLocation, scroll_line: u64) {
        self.feedback.saved_scrolls.insert(location, scroll_line);
    }

    /// Captures scroll marks so an unsuccessful back/forward open can roll back fully.
    pub(crate) fn scroll_marks_snapshot(&self) -> HashMap<NavLocation, u64> {
        self.feedback.saved_scrolls.clone()
    }

    /// Restores scroll marks after a failed back/forward open.
    pub(crate) fn restore_scroll_marks(&mut self, marks: HashMap<NavLocation, u64>) {
        self.feedback.saved_scrolls = marks;
    }

    /// Clears saved scroll marks when navigation history is discarded.
    pub(crate) fn clear_scroll_marks(&mut self) {
        self.feedback.saved_scrolls.clear();
    }

    /// Returns whether a pointer or dwell hover visual currently exists.
    pub(crate) fn has_hover_visual(&self) -> bool {
        self.pointer_hover.is_some() || self.dwell_hover.is_some() || self.active_hover.is_some()
    }

    /// Returns whether the visible hover card should render without a modal scrim.
    pub(crate) fn hover_card_is_passive(&self) -> bool {
        if self.feedback.overlay_kind.is_some() {
            return true;
        }
        (self.pointer_hover.is_some() || self.dwell_hover.is_some())
            && self
                .active_hover
                .as_ref()
                .is_some_and(|hover| hover.generation == self.pointer_hover_gen)
    }

    /// Clears the hover link/card while preserving an in-flight navigation request.
    pub(crate) fn clear_pointer_hover_keep_navigation(&mut self) -> bool {
        self.cancel_hover_request();
        let had_pointer = self.pointer_hover.take().is_some();
        let had_dwell = self.dwell_hover.take().is_some();
        let had_card = self.active_hover.take().is_some();
        let changed = had_pointer || had_dwell || had_card;
        self.pointer_hover_gen = self.pointer_hover_gen.saturating_add(1);
        let _ = self.dwell.cancel();
        self.feedback.hover_scroll = 0;
        self.feedback.hover_scroll_px = 0.0;
        if had_card {
            self.feedback.bump_hover_revision();
        }
        changed
    }

    /// Returns a monotonic revision bumped on every hover card content, visibility, or scroll update.
    pub(crate) const fn active_hover_revision(&self) -> u64 {
        self.feedback.hover_revision
    }

    /// Returns the generation associated with the current pointer hover slot.
    pub(crate) const fn pointer_hover_gen(&self) -> u64 {
        self.pointer_hover_gen
    }

    /// Returns the hovered symbol range used for paint and result validation.
    pub(crate) const fn pointer_hover(&self) -> Option<&PointerHover> {
        self.pointer_hover.as_ref()
    }

    /// Replaces the hovered symbol and invalidates any older pointer response.
    pub(crate) fn set_pointer_hover(&mut self, hover: PointerHover) -> bool {
        if self
            .pointer_hover
            .as_ref()
            .is_some_and(|old| old.start == hover.start && old.end == hover.end)
        {
            return false;
        }
        self.clear_pointer_hover();
        self.pointer_hover = Some(hover);
        true
    }

    /// Removes the pointer link and tooltip immediately, advancing its generation.
    ///
    /// A keyboard/command navigation pending with no pointer link also cancels on this path,
    /// which lets Esc dismiss the invisible feedback overlay and abort in-flight work.
    pub(crate) fn clear_pointer_hover(&mut self) -> bool {
        let had_pointer = self.pointer_hover.is_some();
        let changed = self.clear_pointer_hover_keep_navigation();
        if !had_pointer {
            self.cancel_navigation_request();
            self.cancel_navigation_feedback();
        }
        changed
    }

    /// Publishes structured hover blocks only while its pointer generation remains current.
    pub(crate) fn apply_pointer_hover_card(
        &mut self,
        generation: u64,
        card: HoverCardModel,
    ) -> bool {
        if generation != self.pointer_hover_gen || card.blocks.is_empty() {
            return false;
        }
        let Some(hover) = self.pointer_hover.as_ref().or(self.dwell_hover.as_ref()) else {
            return false;
        };
        let (anchor_x, anchor_y) = (hover.anchor_x, hover.anchor_y);
        self.feedback.reset_hover_scroll();
        self.active_hover = Some(ActiveHoverPopup {
            card,
            anchor: HoverAnchor::Pixel(anchor_x, anchor_y),
            anchor_x,
            anchor_y,
            generation,
        });
        true
    }

    /// Publishes raw Markdown documentation only while its pointer generation remains current.
    #[cfg(test)]
    pub(crate) fn apply_pointer_hover(&mut self, generation: u64, summary: &str) -> bool {
        let card = HoverCardModel {
            blocks: intelligence::parse_hover_markdown_blocks(summary),
            range: None,
        };
        self.apply_pointer_hover_card(generation, card)
    }

    /// Schedules a pointer hover dwell probe at the given document target.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Called by editor pointer hover tracker")
    )]
    pub(crate) fn schedule_hover_probe(&mut self, key: kode_lsp::HoverDwellKey, now: Instant) {
        self.dwell.pointer_moved(key, now);
    }

    /// Returns a due hover probe; callers must supply real server content before displaying a card.
    pub(crate) fn poll_hover_due(&mut self, now: Instant) -> Option<HoverDwellTrigger> {
        self.dwell.poll_due(now)
    }

    /// Immediately displays the Quick Documentation (`Ctrl+Q`) hover card with explicit anchor.
    ///
    /// Uses [`HoverAnchor::Caret`] so line numbers `>= 100` never get misread as pixel coordinates.
    pub(crate) fn trigger_quick_doc(&mut self, summary: String, anchor_x: i32, anchor_y: i32) {
        self.feedback.reset_hover_scroll();
        self.active_hover = Some(ActiveHoverPopup {
            card: HoverCardModel {
                blocks: intelligence::parse_hover_markdown_blocks(&summary),
                range: None,
            },
            anchor: HoverAnchor::Caret,
            anchor_x,
            anchor_y,
            generation: self.completion_requests_sent.saturating_add(1),
        });
    }

    /// Displays a pre-formatted `kode_lsp::HoverCardModel` (diagnostics stacked with hover docs).
    pub(crate) fn trigger_quick_doc_card(&mut self, card: HoverCardModel, anchor: HoverAnchor) {
        self.feedback.reset_hover_scroll();
        let (anchor_x, anchor_y) = match anchor {
            HoverAnchor::Pixel(x, y) => (x, y),
            HoverAnchor::Caret => (0, 0),
        };
        self.active_hover = Some(ActiveHoverPopup {
            card,
            anchor,
            anchor_x,
            anchor_y,
            generation: self.feedback.hover_revision,
        });
    }

    /// Publishes an immediate pixel-anchored diagnostic card while pointer dwells on a squiggle.
    pub(crate) fn show_diagnostic_hover_card(
        &mut self,
        card: HoverCardModel,
        anchor_x: i32,
        anchor_y: i32,
    ) {
        if card.blocks.is_empty() {
            return;
        }
        self.feedback.reset_hover_scroll();
        self.active_hover = Some(ActiveHoverPopup {
            card,
            anchor: HoverAnchor::Pixel(anchor_x, anchor_y),
            anchor_x,
            anchor_y,
            generation: self.pointer_hover_gen,
        });
    }

    /// Returns the stored non-link dwell hover target for validation.
    pub(crate) const fn dwell_hover(&self) -> Option<&PointerHover> {
        self.dwell_hover.as_ref()
    }

    /// Schedules a delayed hover request for a link or plain pointer target.
    pub(crate) fn schedule_hover_target(
        &mut self,
        hover: PointerHover,
        key: kode_lsp::HoverDwellKey,
        now: Instant,
        with_link: bool,
    ) -> bool {
        let before_key = self.dwell.active_key();
        let before_gen = self.dwell.generation();
        if with_link {
            self.set_pointer_hover(hover);
            self.dwell_hover = None;
        } else {
            let changed = self
                .dwell_hover
                .as_ref()
                .is_none_or(|old| old.start != hover.start || old.end != hover.end);
            if changed {
                self.dwell_hover = Some(hover);
            }
        }
        self.dwell.pointer_moved(key, now);
        before_key != self.dwell.active_key() || before_gen != self.dwell.generation()
    }

    /// Scrolls the hover card smoothly by wheel pixel delta without skipping whole blocks.
    pub(crate) fn scroll_hover_blocks(&mut self, delta_y: f32) -> bool {
        if !delta_y.is_finite() || delta_y == 0.0 {
            return false;
        }
        let Some(overlay) = self
            .active_hover
            .as_ref()
            .or(self.feedback.overlay.as_ref())
        else {
            return false;
        };
        let total_lines = count_hover_lines(&overlay.card.blocks);
        let max_px = (total_lines.saturating_sub(1) as f32) * 18.0;
        let before_px = self.feedback.hover_scroll_px;
        let step = if delta_y.abs() >= 100.0 || delta_y.abs() < 12.0 {
            delta_y.signum() * 18.0
        } else {
            delta_y
        };
        let next_px = (before_px + step).clamp(0.0, max_px);
        let before_line = self.feedback.hover_scroll;
        let next_line = (next_px / 18.0).floor() as usize;
        if (next_px - before_px).abs() < f32::EPSILON && next_line == before_line {
            return false;
        }
        self.feedback.hover_scroll_px = next_px;
        self.feedback.hover_scroll = next_line;
        self.feedback.bump_hover_revision();
        true
    }

    /// Returns the hover card content scroll offset in lines.
    pub(crate) const fn hover_scroll_offset(&self) -> usize {
        self.feedback.hover_scroll
    }

    /// Returns the hover card smooth scroll offset in logical pixels.
    #[allow(dead_code, reason = "Gate 3 wiring: pixel-smooth hover card viewport")]
    pub(crate) const fn hover_scroll_px(&self) -> f32 {
        self.feedback.hover_scroll_px
    }
}

/// Counts displayable lines inside a hover card for smooth scroll bounds.
fn count_hover_lines(blocks: &[HoverBlock]) -> usize {
    let mut lines = 0_usize;
    for block in blocks {
        match block {
            HoverBlock::CodeBlock { code, .. } => {
                lines = lines.saturating_add(code.lines().count().max(1));
            }
            HoverBlock::DiagnosticBanner { .. } | HoverBlock::TextLine(_) => {
                lines = lines.saturating_add(1);
            }
            _ => {}
        }
    }
    lines
}
