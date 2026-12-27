// @author kongweiguang

//! Dual 32px tool stripes enforcing the canonical Kode v5 button set (zero placeholders).

use kpui::prelude::{IconId, SemanticRole, SlotWriter};

use super::common::{RenderContext, icon_button_a11y, key, panel_action};
use crate::workbench_app::geometry::{PANEL_GAP, STATUS_HEIGHT, STRIPE_BTN, TOP_BAR};
use crate::workbench_app::shell_state::{PanelId, StripeZone};

/// Canonical panel lists for each zone: right stripe holds ONLY Structure and Notifications.
pub(crate) fn zone_panels(zone: StripeZone) -> &'static [PanelId] {
    match zone {
        StripeZone::LeftTop => &[PanelId::Project, PanelId::Commit, PanelId::Search],
        StripeZone::LeftBottom => &[PanelId::Git, PanelId::Terminal, PanelId::Problems],
        StripeZone::RightTop => &[PanelId::Outline, PanelId::Notifications],
        StripeZone::RightBottom => &[],
    }
}

/// Emits the left physical stripe and its top/bottom zones.
pub(crate) fn emit_left(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    emit_stripe(writer, context, true);
}

/// Emits the right physical stripe and its top/bottom zones.
pub(crate) fn emit_right(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    emit_stripe(writer, context, false);
}

/// Emits one stripe; the single boolean only selects its physical side.
fn emit_stripe(writer: &mut SlotWriter, context: &RenderContext<'_>, left: bool) {
    let zones = if left {
        [StripeZone::LeftTop, StripeZone::LeftBottom]
    } else {
        [StripeZone::RightTop, StripeZone::RightBottom]
    };
    let (stripe_key, stripe_label_key) = if left {
        ("kode/stripe/left", "common-stripe-left-toolbar")
    } else {
        ("kode/stripe/right", "common-stripe-right-toolbar")
    };
    let stripe_label = crate::workbench_app::i18n::tr(stripe_label_key);
    writer.begin_container(key(stripe_key), context.styles.shell.frame.stripe);
    writer.a11y(SemanticRole::Toolbar, &stripe_label);
    for zone in zones {
        emit_zone(writer, context, zone);
    }
    writer.end();
}

/// Emits one height-constrained stripe zone and its optional overflow trigger.
fn emit_zone(writer: &mut SlotWriter, context: &RenderContext<'_>, zone: StripeZone) {
    let panels: Vec<PanelId> = zone_panels(zone)
        .iter()
        .copied()
        .filter(|panel| !context.shell.placement(*panel).hidden)
        .collect();
    let available = zone_height(context.viewport.height.0, zone);
    let (visible, overflow) = visible_button_count(panels.len(), available);
    writer.container(
        zone_key(zone),
        context.styles.shell.frame.stripe_zone,
        |writer| {
            for panel in panels.into_iter().take(visible) {
                let active = context.shell.is_active(panel);
                let style = if active {
                    context.styles.shell.frame.stripe_button_active
                } else {
                    context.styles.shell.frame.stripe_button
                };
                let icon_style = if active {
                    context.styles.text.white
                } else {
                    context.styles.text.inherit
                };
                let btn_key = super::common::panel_key(panel);
                writer.begin_container(btn_key, style);
                writer.on_click(panel_action(context, panel));
                writer.on_secondary_click(context.routes.w10.open_stripe_menu.bind(panel.raw()));
                let panel_label = panel.label();
                writer.a11y(SemanticRole::ToggleButton, &panel_label);
                writer.icon_source(btn_key.child(1), panel.icon_source(), icon_style);
                writer.end();
            }
            if overflow {
                let more_label = crate::workbench_app::i18n::tr("common-more-panels");
                icon_button_a11y(
                    writer,
                    zone_key(zone).child(100),
                    context.styles.shell.controls.icon_button,
                    IconId::MoreHorizontal,
                    context.styles.text.inherit,
                    context.routes.toggle_overflow.bind(zone_raw(zone)),
                    (SemanticRole::Button, more_label.as_str()),
                );
            }
        },
    );
}

/// Computes the physical height available to one top or bottom stripe zone.
fn zone_height(viewport_height: f32, _zone: StripeZone) -> f32 {
    (viewport_height - TOP_BAR - STATUS_HEIGHT).max(0.0) / 2.0 - PANEL_GAP
}

/// Returns visible button count and whether an overflow trigger must be reserved.
pub(crate) fn visible_button_count(total: usize, available_height: f32) -> (usize, bool) {
    if total == 0 || !available_height.is_finite() {
        return (0, false);
    }
    let stride = STRIPE_BTN + PANEL_GAP;
    let capacity = ((available_height + PANEL_GAP) / stride).floor().max(0.0) as usize;
    if total <= capacity {
        return (total, false);
    }
    (capacity.saturating_sub(1), true)
}

/// Returns the stable node key for one physical zone.
const fn zone_key(zone: StripeZone) -> kpui::prelude::NodeKey {
    key(match zone {
        StripeZone::LeftTop => "kode/stripe/left-top",
        StripeZone::LeftBottom => "kode/stripe/left-bottom",
        StripeZone::RightTop => "kode/stripe/right-top",
        StripeZone::RightBottom => "kode/stripe/right-bottom",
    })
}

/// Encodes a zone for the overflow route decoder.
pub(crate) const fn zone_raw(zone: StripeZone) -> u64 {
    match zone {
        StripeZone::LeftTop => 0,
        StripeZone::LeftBottom => 1,
        StripeZone::RightTop => 2,
        StripeZone::RightBottom => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_reserves_one_more_button_only_when_required() {
        assert_eq!(visible_button_count(3, 200.0), (3, false));
        assert_eq!(visible_button_count(20, 100.0), (3, true));
        assert_eq!(visible_button_count(0, 100.0), (0, false));
    }

    #[test]
    fn right_stripe_contains_only_structure_and_notifications() {
        assert_eq!(
            zone_panels(StripeZone::RightTop),
            &[PanelId::Outline, PanelId::Notifications]
        );
        assert_eq!(zone_panels(StripeZone::RightBottom), &[]);
        assert_eq!(
            zone_panels(StripeZone::LeftTop),
            &[PanelId::Project, PanelId::Commit, PanelId::Search]
        );
        assert_eq!(
            zone_panels(StripeZone::LeftBottom),
            &[PanelId::Git, PanelId::Terminal, PanelId::Problems]
        );
    }
}
