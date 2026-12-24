// @author kongweiguang

//! Dual 38px tool stripes with active docks, hidden tools, and height-aware overflow.

use kpui::prelude::{IconId, SlotWriter};

use super::common::{RenderContext, icon_button, key, panel_action};
use crate::workbench_app::shell_state::{PanelId, StripeZone};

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
    writer.container(
        key(if left {
            "kode/stripe/left"
        } else {
            "kode/stripe/right"
        }),
        context.styles.shell.frame.stripe,
        |writer| {
            for zone in zones {
                emit_zone(writer, context, zone);
            }
        },
    );
}

/// Emits one height-constrained stripe zone and its optional overflow trigger.
fn emit_zone(writer: &mut SlotWriter, context: &RenderContext<'_>, zone: StripeZone) {
    let panels: Vec<PanelId> = PanelId::ALL
        .into_iter()
        .filter(|panel| {
            let placement = context.shell.placement(*panel);
            placement.zone == zone && !placement.hidden
        })
        .collect();
    let available = zone_height(context.viewport.height.0, zone);
    let (visible, overflow) = visible_button_count(panels.len(), available);
    let hidden = PanelId::ALL.into_iter().any(|panel| {
        panel != PanelId::Preview
            && context.shell.placement(panel).hidden
            && context.shell.placement(panel).zone == zone
    });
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
                    context.styles.text.muted
                };
                icon_button(
                    writer,
                    super::common::panel_key(panel),
                    style,
                    panel.icon(),
                    icon_style,
                    panel_action(context, panel),
                );
            }
            if overflow || hidden {
                icon_button(
                    writer,
                    zone_key(zone).child(100),
                    context.styles.shell.controls.icon_button,
                    IconId::MoreHorizontal,
                    context.styles.text.dim,
                    context.routes.toggle_overflow.bind(zone_raw(zone)),
                );
            }
        },
    );
}

/// Computes the physical height available to one top or bottom stripe zone.
fn zone_height(viewport_height: f32, zone: StripeZone) -> f32 {
    let _ = zone;
    (viewport_height - 40.0 - 26.0).max(0.0) / 2.0 - 6.0
}

/// Returns visible button count and whether an overflow trigger must be reserved.
pub(crate) fn visible_button_count(total: usize, available_height: f32) -> (usize, bool) {
    if total == 0 || !available_height.is_finite() {
        return (0, false);
    }
    let capacity = ((available_height - 6.0 + 4.0) / 32.0).floor().max(0.0) as usize;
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
        assert_eq!(visible_button_count(20, 100.0), (2, true));
        assert_eq!(visible_button_count(0, 100.0), (0, false));
    }
}
