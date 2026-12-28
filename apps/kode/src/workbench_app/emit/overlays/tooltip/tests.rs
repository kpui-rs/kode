// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for tooltip dwell timing, generation fencing, and catalog coverage.

use std::time::{Duration, Instant};

use kpui::prelude::{Point, Px, Rect, Size};

use super::{
    TOOLTIP_DWELL_DURATION, TOOLTIP_TRANSFER_DWELL_DURATION, TooltipTargetId, TooltipTracker,
    format_tooltip_label, tooltip_spec,
};
use crate::workbench_app::shell_state::PanelId;

fn sample_rect() -> Rect<Px> {
    Rect {
        origin: Point::new(Px(10.0), Px(44.0)),
        size: Size::new(Px(28.0), Px(28.0)),
    }
}

#[test]
fn dwell_timer_requires_full_configured_delay_before_showing() {
    let mut tracker = TooltipTracker::new();
    let t0 = Instant::now();
    let generation = tracker.on_hover_enter(TooltipTargetId::ExplorerNewFile, sample_rect(), t0);
    assert_eq!(generation, 1);
    assert!(
        tracker
            .poll_due(t0 + TOOLTIP_DWELL_DURATION - Duration::from_millis(1))
            .is_none()
    );
    assert!(tracker.active().is_none());

    let shown = tracker.poll_due(t0 + TOOLTIP_DWELL_DURATION);
    let active =
        shown.unwrap_or_else(|| panic!("tooltip should materialize at the dwell deadline"));
    assert_eq!(active.target(), TooltipTargetId::ExplorerNewFile);
    assert_eq!(active.shown_gen(), generation);
    let expected_new = format!(
        "{} · Ctrl+N",
        crate::workbench_app::i18n::tr("common-tooltip-explorer-new-file")
    );
    assert_eq!(active.formatted_label(), expected_new);
    assert!(
        tracker
            .poll_due(t0 + TOOLTIP_DWELL_DURATION + Duration::from_millis(100))
            .is_none()
    );
    assert!(tracker.active().is_some());
}

#[test]
fn keyboard_focus_shows_immediately_and_adjacent_hover_uses_fast_transfer() {
    let mut tracker = TooltipTracker::new();
    let t0 = Instant::now();
    let _ = tracker.on_hover_enter(TooltipTargetId::TopbarMenu, sample_rect(), t0);
    assert!(tracker.poll_due(t0 + TOOLTIP_DWELL_DURATION).is_some());
    assert_eq!(
        tracker.active().map(|a| a.target()),
        Some(TooltipTargetId::TopbarMenu)
    );

    // Gliding to an adjacent icon must keep the current card until the short transfer fires.
    let t1 = t0 + TOOLTIP_DWELL_DURATION + Duration::from_millis(5);
    let generation = tracker.on_hover_enter(TooltipTargetId::TopbarSettings, sample_rect(), t1);
    assert_eq!(
        tracker.active().map(|a| a.target()),
        Some(TooltipTargetId::TopbarMenu)
    );
    assert!(
        tracker
            .poll_due(t1 + TOOLTIP_TRANSFER_DWELL_DURATION - Duration::from_millis(1))
            .is_none()
    );
    let shown = tracker
        .poll_due(t1 + TOOLTIP_TRANSFER_DWELL_DURATION)
        .unwrap_or_else(|| panic!("adjacent tooltip should transfer after the short delay"));
    assert_eq!(shown.target(), TooltipTargetId::TopbarSettings);
    assert_eq!(shown.shown_gen(), generation);

    // Keyboard focus reveals the label immediately with no dwell.
    let focus_gen = tracker.on_keyboard_focus(TooltipTargetId::ExplorerRefresh, sample_rect());
    let active = tracker
        .active()
        .unwrap_or_else(|| panic!("keyboard focus must show a tooltip"));
    assert_eq!(active.target(), TooltipTargetId::ExplorerRefresh);
    assert_eq!(active.shown_gen(), focus_gen);
}

#[test]
fn topbar_search_and_settings_tooltips_expose_real_shortcuts() {
    assert_eq!(
        format_tooltip_label(TooltipTargetId::TopbarSearch),
        format!(
            "{} · Ctrl+Shift+N",
            crate::workbench_app::i18n::tr("topbar-a11y-search")
        )
    );
    assert_eq!(
        format_tooltip_label(TooltipTargetId::TopbarSettings),
        format!(
            "{} · Ctrl+Alt+S",
            crate::workbench_app::i18n::tr("topbar-a11y-settings")
        )
    );
    assert!(
        !tooltip_spec(TooltipTargetId::TopbarSearch)
            .1
            .is_some_and(|chord| chord.contains("Ctrl+Shift+F"))
    );
    assert_eq!(
        format_tooltip_label(TooltipTargetId::WindowMaximize),
        crate::workbench_app::i18n::tr("common-tooltip-window-maximize")
    );
}

#[test]
fn stale_hover_leave_is_fenced_by_tooltip_gen() {
    let mut tracker = TooltipTracker::new();
    let t0 = Instant::now();
    let gen1 = tracker.on_hover_enter(TooltipTargetId::TopbarMenu, sample_rect(), t0);
    let gen2 = tracker.on_hover_enter(
        TooltipTargetId::TopbarSettings,
        sample_rect(),
        t0 + Duration::from_millis(100),
    );
    assert_ne!(gen1, gen2);

    tracker.on_hover_leave(gen1);
    let active = tracker
        .poll_due(
            t0 + Duration::from_millis(100) + TOOLTIP_DWELL_DURATION + Duration::from_millis(1),
        )
        .unwrap_or_else(|| panic!("second hover should still fire"));
    assert_eq!(active.target(), TooltipTargetId::TopbarSettings);

    tracker.on_hover_leave(gen1);
    assert!(tracker.active().is_some());
    tracker.on_hover_leave(gen2);
    assert!(tracker.active().is_none());
}

#[test]
fn dismiss_fences_pending_dwell_and_catalog_has_non_empty_labels() {
    let mut tracker = TooltipTracker::new();
    let t0 = Instant::now();
    let generation = tracker.on_hover_enter(TooltipTargetId::DiffClose, sample_rect(), t0);
    tracker.dismiss();
    assert!(tracker.current_gen() > generation);
    assert!(tracker.poll_due(t0 + Duration::from_secs(1)).is_none());

    for panel in PanelId::ALL {
        let (label, _) = tooltip_spec(TooltipTargetId::StripePanel(panel));
        assert!(!label.is_empty());
    }
    assert_eq!(
        format_tooltip_label(TooltipTargetId::DiffJumpToSource),
        format!(
            "{} · F4",
            crate::workbench_app::i18n::tr("common-tooltip-diff-jump-source")
        )
    );
    assert_eq!(
        format_tooltip_label(TooltipTargetId::TerminalNew),
        crate::workbench_app::i18n::tr("common-tooltip-terminal-new")
    );
}
