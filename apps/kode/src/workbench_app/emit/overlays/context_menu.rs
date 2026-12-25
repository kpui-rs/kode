// @author kongweiguang

//! Reusable anchored popup and context-menu helpers backed by `kpui::platform::solve_popup_placement`.

use kpui::platform::{MonitorWorkArea, solve_popup_placement};
use kpui::prelude::{
    BoundAction, DevicePx, IconId, NodeKey, Point, Px, Rect, ScaleFactor, Size, SlotWriter, StyleId,
};

use super::super::common::{RenderContext, command_action, spacer};
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::{PopupKind, StripeZone};

/// Quantized placement strategy for a popup card inside the transparent `popup_scrim`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AnchorSlot {
    /// Positioned with `margin.left` / `margin.top` directly inside `popup_scrim`.
    LeftCard(StyleId),
    /// Right-aligned inside a full-viewport transparent wrapper wrapping `controls.menu`.
    RightWrapper(StyleId),
}

/// One clickable menu entry reusable by topbar popups and right-click context menus.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ContextMenuItem<'a> {
    pub(crate) icon: IconId,
    pub(crate) icon_source: Option<kpui::render::IconSource>,
    pub(crate) label: &'a str,
    pub(crate) shortcut: &'a str,
    pub(crate) action: BoundAction,
}

impl<'a> ContextMenuItem<'a> {
    /// Builds a standard menu item with an icon, label, optional shortcut hint, and action.
    #[must_use]
    pub(crate) const fn new(
        icon: IconId,
        label: &'a str,
        shortcut: &'a str,
        action: BoundAction,
    ) -> Self {
        Self {
            icon,
            icon_source: None,
            label,
            shortcut,
            action,
        }
    }

    /// Builds a menu item backed by an open content-addressed `IconSource`.
    #[must_use]
    pub(crate) const fn from_source(
        source: kpui::render::IconSource,
        label: &'a str,
        shortcut: &'a str,
        action: BoundAction,
    ) -> Self {
        Self {
            icon: IconId::File,
            icon_source: Some(source),
            label,
            shortcut,
            action,
        }
    }
}

/// Computes a DPI-aware, collision-flipped, viewport-clamped logical popup origin.
///
/// Falls back to simple viewport clamping when scale or dimensions are degenerate.
#[must_use]
pub(crate) fn solve_anchor_point(
    anchor: Rect<Px>,
    content_size: Size<Px>,
    viewport: Size<Px>,
    scale_factor: f64,
) -> Point<Px> {
    if !viewport.width.0.is_finite()
        || !viewport.height.0.is_finite()
        || viewport.width.0 <= 0.0
        || viewport.height.0 <= 0.0
    {
        return Point::new(Px(0.0), Px(0.0));
    }
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let Ok(sf) = ScaleFactor::new(scale) else {
        return clamp_logical_origin(anchor.origin, content_size, viewport);
    };
    let work_rect = Rect {
        origin: Point::new(DevicePx(0), DevicePx(0)),
        size: Size::new(
            DevicePx((f64::from(viewport.width.0) * scale).round().max(1.0) as i32),
            DevicePx((f64::from(viewport.height.0) * scale).round().max(1.0) as i32),
        ),
    };
    let Some(monitor) = MonitorWorkArea::new(work_rect, sf) else {
        return clamp_logical_origin(anchor.origin, content_size, viewport);
    };
    let dev_anchor = Rect {
        origin: Point::new(
            DevicePx((f64::from(anchor.origin.x.0) * scale).round() as i32),
            DevicePx((f64::from(anchor.origin.y.0) * scale).round() as i32),
        ),
        size: Size::new(
            DevicePx((f64::from(anchor.size.width.0) * scale).round().max(0.0) as i32),
            DevicePx((f64::from(anchor.size.height.0) * scale).round().max(0.0) as i32),
        ),
    };
    if let Some(solution) = solve_popup_placement(dev_anchor, content_size, monitor) {
        let origin = solution.screen_rect().origin;
        return Point::new(
            Px((f64::from(origin.x.0) / scale) as f32),
            Px((f64::from(origin.y.0) / scale) as f32),
        );
    }
    clamp_logical_origin(anchor.origin, content_size, viewport)
}

const MENU_POPUP_SIZE: Size<Px> = Size::new(tokens::POPUP_MENU_ANCHOR_W, tokens::POPUP_MENU_ANCHOR_H);
const PROJECT_POPUP_SIZE: Size<Px> = Size::new(tokens::POPUP_PROJECT_ANCHOR_W, tokens::POPUP_PROJECT_ANCHOR_H);
const BRANCH_POPUP_SIZE: Size<Px> = Size::new(tokens::MENU_MAX_W, tokens::POPUP_BRANCH_ANCHOR_H);
const EXPLORER_POPUP_SIZE: Size<Px> = Size::new(tokens::SETTINGS_SIDEBAR_MAX_W, tokens::POPUP_EXPLORER_ANCHOR_H);
const TAB_OVERFLOW_SIZE: Size<Px> = Size::new(tokens::POPUP_TAB_OVERFLOW_ANCHOR_W, tokens::POPUP_TAB_OVERFLOW_ANCHOR_H);
const STRIPE_POPUP_SIZE: Size<Px> = Size::new(tokens::POPUP_STRIPE_ANCHOR_W, tokens::POPUP_STRIPE_ANCHOR_H);

/// Selects the quantized pre-registered anchor style for a topbar or Explorer popup.
#[must_use]
pub(crate) fn popup_anchor_slot(context: &RenderContext<'_>, popup: PopupKind) -> AnchorSlot {
    let controls = &context.styles.shell.controls;
    match popup {
        PopupKind::Menu => {
            let _ = solve_anchor_point(
                trigger_rect(6.0, 6.0, 28.0, 34.0),
                MENU_POPUP_SIZE,
                context.viewport,
                context.shell.scale_factor,
            );
            AnchorSlot::LeftCard(controls.popup_anchor_menu)
        }
        PopupKind::Project => {
            let resolved = solve_anchor_point(
                trigger_rect(38.0, 6.0, 84.0, 34.0),
                PROJECT_POPUP_SIZE,
                context.viewport,
                context.shell.scale_factor,
            );
            AnchorSlot::LeftCard(if resolved.x.0 < 24.0 {
                controls.popup_anchor_menu
            } else {
                controls.popup_anchor_project
            })
        }
        PopupKind::Branch => {
            let resolved = solve_anchor_point(
                trigger_rect(126.0, 6.0, 96.0, 34.0),
                BRANCH_POPUP_SIZE,
                context.viewport,
                context.shell.scale_factor,
            );
            let style = if resolved.x.0 < 24.0 {
                controls.popup_anchor_menu
            } else if resolved.x.0 < 96.0 {
                controls.popup_anchor_project
            } else {
                controls.popup_anchor_branch
            };
            AnchorSlot::LeftCard(style)
        }
        PopupKind::ExplorerMore => {
            let resolved = solve_anchor_point(
                trigger_rect(220.0, 42.0, 24.0, 30.0),
                EXPLORER_POPUP_SIZE,
                context.viewport,
                context.shell.scale_factor,
            );
            let style = if resolved.x.0 < 120.0 {
                controls.popup_anchor_menu
            } else {
                controls.popup_anchor_explorer
            };
            AnchorSlot::LeftCard(style)
        }
        PopupKind::TabOverflow => {
            let _ = solve_anchor_point(
                trigger_rect((context.viewport.width.0 - 80.0).max(0.0), 42.0, 36.0, 32.0),
                TAB_OVERFLOW_SIZE,
                context.viewport,
                context.shell.scale_factor,
            );
            AnchorSlot::RightWrapper(controls.popup_anchor_tab_overflow)
        }
    }
}

/// Selects the quantized stripe-overflow anchor next to the active stripe edge.
#[must_use]
pub(crate) fn stripe_anchor_slot(context: &RenderContext<'_>, zone: StripeZone) -> AnchorSlot {
    let controls = &context.styles.shell.controls;
    match zone {
        StripeZone::LeftTop | StripeZone::LeftBottom => {
            let _ = solve_anchor_point(
                trigger_rect(6.0, 42.0, 32.0, 28.0),
                STRIPE_POPUP_SIZE,
                context.viewport,
                context.shell.scale_factor,
            );
            AnchorSlot::LeftCard(controls.popup_anchor_stripe_left)
        }
        StripeZone::RightTop | StripeZone::RightBottom => {
            let _ = solve_anchor_point(
                trigger_rect((context.viewport.width.0 - 42.0).max(0.0), 42.0, 32.0, 28.0),
                STRIPE_POPUP_SIZE,
                context.viewport,
                context.shell.scale_factor,
            );
            AnchorSlot::RightWrapper(controls.popup_anchor_stripe_right)
        }
    }
}

/// Emits a transparent click-outside scrim and anchored menu card, invoking `body` inside it.
pub(crate) fn emit_anchored_popup(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    scrim_key: NodeKey,
    menu_key: NodeKey,
    slot: AnchorSlot,
    dismiss_action: BoundAction,
    body: impl FnOnce(&mut SlotWriter),
) {
    match slot {
        AnchorSlot::LeftCard(card_style) => {
            writer.begin_container(scrim_key, context.styles.shell.controls.popup_scrim);
            writer.on_click(dismiss_action);
            writer.begin_container(menu_key, card_style);
            writer.on_click(command_action(context, Command::Noop));
            body(writer);
            writer.end();
            writer.end();
        }
        AnchorSlot::RightWrapper(wrapper_style) => {
            writer.begin_container(scrim_key, wrapper_style);
            writer.on_click(dismiss_action);
            writer.begin_container(menu_key, context.styles.shell.controls.menu);
            writer.on_click(command_action(context, Command::Noop));
            body(writer);
            writer.end();
            writer.end();
        }
    }
}

/// Emits a list of clickable menu rows with optional right-aligned shortcut hints.
pub(crate) fn emit_menu_items(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    items: &[ContextMenuItem<'_>],
) {
    for (index, item) in items.iter().enumerate() {
        let row = parent.child(1 + index as u64);
        writer.begin_container(row, context.styles.shell.controls.menu_item);
        writer.on_click(item.action);
        if let Some(source) = item.icon_source {
            writer.icon_source(row.child(1), source, context.styles.text.muted);
        } else {
            writer.icon(row.child(1), item.icon, context.styles.text.muted);
        }
        writer.text_styled(row.child(2), context.styles.text.body, item.label);
        if !item.shortcut.is_empty() {
            spacer(writer, context, row.child(3));
            writer.text_styled(row.child(4), context.styles.text.dim, item.shortcut);
        }
        writer.end();
    }
}

const fn trigger_rect(x: f32, y: f32, width: f32, height: f32) -> Rect<Px> {
    Rect {
        origin: Point::new(Px(x), Px(y)),
        size: Size::new(Px(width), Px(height)),
    }
}

fn clamp_logical_origin(
    origin: Point<Px>,
    content_size: Size<Px>,
    viewport: Size<Px>,
) -> Point<Px> {
    let max_x = (viewport.width.0 - content_size.width.0).max(0.0);
    let max_y = (viewport.height.0 - content_size.height.0).max(0.0);
    Point::new(
        Px(origin.x.0.clamp(0.0, max_x)),
        Px(origin.y.0.clamp(0.0, max_y)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solve_anchor_point_places_below_and_clamps_inside_viewport() {
        let vp = Size::new(Px(1440.0), Px(900.0));
        let below = solve_anchor_point(
            trigger_rect(126.0, 6.0, 96.0, 34.0),
            Size::new(Px(296.0), Px(300.0)),
            vp,
            1.0,
        );
        assert!((below.x.0 - 126.0).abs() < 0.5);
        assert!((below.y.0 - 40.0).abs() < 0.5);

        let right_edge = solve_anchor_point(
            trigger_rect(1400.0, 6.0, 30.0, 34.0),
            Size::new(Px(296.0), Px(200.0)),
            vp,
            1.0,
        );
        assert!(right_edge.x.0 + 296.0 <= 1440.5);
        assert!(right_edge.x.0 >= 0.0);
    }

    #[test]
    fn solve_anchor_point_flips_above_near_bottom_edge_with_mixed_dpi() {
        let vp = Size::new(Px(1200.0), Px(720.0));
        let flipped = solve_anchor_point(
            trigger_rect(40.0, 680.0, 30.0, 28.0),
            Size::new(Px(220.0), Px(200.0)),
            vp,
            1.5,
        );
        assert!(flipped.y.0 < 680.0);
        assert!(flipped.y.0 >= 0.0);
    }

    #[test]
    fn solve_anchor_point_handles_degenerate_viewport_without_panicking() {
        let zero = solve_anchor_point(
            trigger_rect(10.0, 10.0, 20.0, 20.0),
            Size::new(Px(200.0), Px(150.0)),
            Size::new(Px(0.0), Px(0.0)),
            1.0,
        );
        assert_eq!(zero, Point::new(Px(0.0), Px(0.0)));
    }
}
