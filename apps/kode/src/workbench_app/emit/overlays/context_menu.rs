// @author kongweiguang

//! Reusable anchored popup and context-menu helpers backed by `kpui::platform::solve_popup_placement`.

use crate::icons::KodeIcon;
use kpui::kit::Anchored;
use kpui::platform::{MonitorWorkArea, solve_popup_placement};
use kpui::prelude::{BoundAction, DevicePx, NodeKey, Point, Px, Rect, ScaleFactor, Size, SlotWriter, StyleId};

use super::super::common::{RenderContext, command_action, spacer};
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::{PopupKind, StripeZone};

/// Quantized placement strategy for a popup card inside the transparent `popup_scrim`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AnchorSlot {
    /// Positioned with `margin.left` / `margin.top` directly inside `popup_scrim`.
    LeftCard(StyleId),
    /// Right-aligned inside a full-viewport transparent wrapper wrapping `controls.menu`.
    RightWrapper(StyleId),
    /// Positioned at an exact, pre-clamped logical origin as an out-of-flow overlay child.
    AnchoredCard {
        /// Card surface style; must not rely on static margins for placement.
        style: StyleId,
        /// Clamped viewport-relative top-left origin in logical pixels.
        offset: Point<Px>,
    },
}

/// One clickable menu entry reusable by topbar popups and right-click context menus.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ContextMenuItem<'a> {
    pub(crate) icon: KodeIcon,
    pub(crate) icon_source: Option<kpui::render::IconSource>,
    pub(crate) label: &'a str,
    pub(crate) shortcut: &'a str,
    pub(crate) action: BoundAction,
}

impl<'a> ContextMenuItem<'a> {
    /// Builds a standard menu item with an icon, label, optional shortcut hint, and action.
    #[must_use]
    pub(crate) const fn new(
        icon: KodeIcon,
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
            icon: KodeIcon::File,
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

const MENU_POPUP_SIZE: Size<Px> =
    Size::new(tokens::POPUP_MENU_ANCHOR_W, tokens::POPUP_MENU_ANCHOR_H);
/// Widest Project card content, used to clamp the popup fully inside narrow viewports.
/// `POPUP_PROJECT_ANCHOR_W` remains the canonical minimum so this stays the single source of
/// truth for the anchor's nominal width while never shrinking below the 360px card maximum.
const PROJECT_POPUP_SIZE: Size<Px> = Size::new(
    Px(tokens::POPUP_PROJECT_ANCHOR_W.0.max(360.0)),
    tokens::POPUP_PROJECT_ANCHOR_H,
);
/// Widest Branch card content, used to clamp the popup fully inside narrow viewports.
const BRANCH_POPUP_SIZE: Size<Px> = Size::new(Px(360.0), tokens::POPUP_BRANCH_ANCHOR_H);
const EXPLORER_POPUP_SIZE: Size<Px> = Size::new(
    tokens::SETTINGS_SIDEBAR_MAX_W,
    tokens::POPUP_EXPLORER_ANCHOR_H,
);
const TAB_OVERFLOW_SIZE: Size<Px> = Size::new(
    tokens::POPUP_TAB_OVERFLOW_ANCHOR_W,
    tokens::POPUP_TAB_OVERFLOW_ANCHOR_H,
);
const STRIPE_POPUP_SIZE: Size<Px> =
    Size::new(tokens::POPUP_STRIPE_ANCHOR_W, tokens::POPUP_STRIPE_ANCHOR_H);

/// Gap in logical pixels between a trigger button and its drop-down popup.
const POPUP_TRIGGER_GAP: f32 = 4.0;
/// Minimum viewport margin kept clear so the card never touches the window edge.
const POPUP_VIEWPORT_MARGIN: f32 = 8.0;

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
        PopupKind::Project => AnchorSlot::AnchoredCard {
            style: controls.popup_anchor_project,
            offset: popup_origin_below(
                trigger_rect(38.0, 6.0, 84.0, 34.0),
                PROJECT_POPUP_SIZE,
                context.viewport,
                POPUP_TRIGGER_GAP,
            ),
        },
        PopupKind::Branch => AnchorSlot::AnchoredCard {
            style: controls.popup_anchor_branch,
            offset: popup_origin_below(
                trigger_rect(126.0, 6.0, 96.0, 34.0),
                BRANCH_POPUP_SIZE,
                context.viewport,
                POPUP_TRIGGER_GAP,
            ),
        },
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
        AnchorSlot::AnchoredCard { style, offset } => {
            writer.begin_container(scrim_key, context.styles.shell.controls.popup_scrim);
            writer.on_click(dismiss_action);
            writer.begin_container(menu_key, style);
            writer.on_click(command_action(context, Command::Noop));
            Anchored::apply_offset(writer, offset.x.0, offset.y.0);
            body(writer);
            writer.end();
            writer.end();
        }
    }
}

/// Computes a trigger-aligned drop-down origin: left edge matches the button, a 4px gap sits
/// below it, and the card is clamped (with an above-flip) so it never clips the viewport.
///
/// `size` should carry the widest plausible card content so narrow windows still clamp fully
/// inside the viewport even before the final layout pass measures the real card.
#[must_use]
pub(crate) fn popup_origin_below(
    trigger: Rect<Px>,
    size: Size<Px>,
    viewport: Size<Px>,
    gap: f32,
) -> Point<Px> {
    let size_w = size.width.0.max(0.0);
    let size_h = size.height.0.max(0.0);
    let view_w = if viewport.width.0.is_finite() && viewport.width.0 > 0.0 {
        viewport.width.0
    } else {
        size_w + POPUP_VIEWPORT_MARGIN * 2.0
    };
    let view_h = if viewport.height.0.is_finite() && viewport.height.0 > 0.0 {
        viewport.height.0
    } else {
        size_h + POPUP_VIEWPORT_MARGIN * 2.0
    };
    let max_x = (view_w - size_w - POPUP_VIEWPORT_MARGIN).max(POPUP_VIEWPORT_MARGIN);
    let x = trigger.origin.x.0.clamp(POPUP_VIEWPORT_MARGIN, max_x);
    let max_y = (view_h - size_h - POPUP_VIEWPORT_MARGIN).max(POPUP_VIEWPORT_MARGIN);
    let below = trigger.origin.y.0 + trigger.size.height.0 + gap;
    let above = trigger.origin.y.0 - size_h - gap;
    let y = if below <= max_y {
        below
    } else if above >= POPUP_VIEWPORT_MARGIN {
        above
    } else {
        below
    };
    Point::new(Px(x), Px(y.clamp(POPUP_VIEWPORT_MARGIN, max_y)))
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
            writer.icon_source(row.child(1), item.icon.source(), context.styles.text.muted);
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

/// Compact actions exposed by the editor right-click context menu (`MS-08`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub(crate) enum EditorContextAction {
    Dismiss = 0,
    Cut = 1,
    Copy = 2,
    Paste = 3,
    SelectAll = 4,
    GoToDefinition = 5,
}

impl EditorContextAction {
    /// Decodes a `Route<u64>` payload into an editor context action.
    #[must_use]
    pub(crate) const fn decode(raw: u64) -> Self {
        match raw {
            1 => Self::Cut,
            2 => Self::Copy,
            3 => Self::Paste,
            4 => Self::SelectAll,
            5 => Self::GoToDefinition,
            _ => Self::Dismiss,
        }
    }
}

/// Emits the editor right-click context menu (`Cut`, `Copy`, `Paste`, `Select All`, `Go to Definition`).
pub(crate) fn emit_editor_menu(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let Some((x, y)) = context.shell.w6.editor_context_menu else {
        return;
    };
    // Anchor the card exactly at the right-click point: `solve_anchor_point` clamps and flips
    // against the viewport so the menu is never shoved back to the top-left Explorer corner.
    let anchor = solve_anchor_point(
        trigger_rect(x, y, 0.0, 0.0),
        Size::new(tokens::MENU_MAX_W, tokens::POPUP_MENU_ANCHOR_H),
        context.viewport,
        context.shell.scale_factor,
    );
    let slot = AnchorSlot::AnchoredCard {
        style: context.styles.shell.controls.menu,
        offset: anchor,
    };
    let scrim = super::super::common::key("kode/editor_menu/scrim");
    let menu = super::super::common::key("kode/editor_menu/menu");
    let route = context.routes.editor_context_action;
    let dismiss = route.bind(EditorContextAction::Dismiss as u64);
    let cut_lbl = crate::workbench_app::i18n::tr("editor-menu-cut");
    let copy_lbl = crate::workbench_app::i18n::tr("editor-menu-copy");
    let paste_lbl = crate::workbench_app::i18n::tr("editor-menu-paste");
    let select_all_lbl = crate::workbench_app::i18n::tr("editor-menu-select-all");
    let goto_lbl = crate::workbench_app::i18n::tr("cmd-lsp-goto-definition");
    let items = [
        ContextMenuItem::new(
            KodeIcon::File,
            &cut_lbl,
            "Ctrl+X",
            route.bind(EditorContextAction::Cut as u64),
        ),
        ContextMenuItem::new(
            KodeIcon::File,
            &copy_lbl,
            "Ctrl+C",
            route.bind(EditorContextAction::Copy as u64),
        ),
        ContextMenuItem::new(
            KodeIcon::File,
            &paste_lbl,
            "Ctrl+V",
            route.bind(EditorContextAction::Paste as u64),
        ),
        ContextMenuItem::new(
            KodeIcon::File,
            &select_all_lbl,
            "Ctrl+A",
            route.bind(EditorContextAction::SelectAll as u64),
        ),
        ContextMenuItem::new(
            KodeIcon::File,
            &goto_lbl,
            "F12",
            route.bind(EditorContextAction::GoToDefinition as u64),
        ),
    ];
    emit_anchored_popup(writer, context, scrim, menu, slot, dismiss, |writer| {
        emit_menu_items(writer, context, menu, &items);
    });
}

#[cfg(test)]
#[path = "context_menu/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "context_menu/anchor_tests.rs"]
mod anchor_tests;
