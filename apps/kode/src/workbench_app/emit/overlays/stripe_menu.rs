// @author kongweiguang
#![deny(unsafe_code)]

//! Right-click context menu for Stripe panel icons (move dock, hide, restore hidden panels).

use crate::icons::KodeIcon;
use kpui::kernel::RegisterError;
use kpui::kit::{Anchored, DEFAULT_POPOVER_MARGIN_PX};
use kpui::prelude::{AppSetup, BoundAction, ColorVal, CursorIcon, Edges, NodeKey, PaintOverride, PaintStyle, Point, Px, Rect, Route, Size, Sizing, SlotWriter, StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet};
use kpui::style::AlignItems;
use kpui::types::{Color, Corners, StateMask};

use super::super::common::{RenderContext, command_action, key};
use super::context_menu::{clamp_menu_placement, estimate_menu_height, status_bar_safe_viewport};
use crate::workbench_app::chrome::{column, grow, row};
use crate::workbench_app::messages::{Command, WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{DockArea, PanelId, ShellState};
use crate::workbench_app::theme::ThemeColors;

/// Stable base raw ID reserved for `StripeMenuAction::RestorePanel(panel)` route encoding.
const RESTORE_PANEL_RAW_BASE: u64 = 100;

/// Persistent UI state for the Stripe panel icon right-click context menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StripeContextMenuState {
    pub(crate) panel: PanelId,
    pub(crate) anchor: Point<Px>,
    pub(crate) is_open: bool,
}

impl Default for StripeContextMenuState {
    fn default() -> Self {
        Self {
            panel: PanelId::Project,
            anchor: Point::new(Px(0.0), Px(0.0)),
            is_open: false,
        }
    }
}

impl StripeContextMenuState {
    /// Opens the context menu for `panel` at the requested logical pointer position.
    pub(crate) fn open_at(&mut self, panel: PanelId, anchor: Point<Px>) {
        self.panel = panel;
        self.anchor = anchor;
        self.is_open = true;
    }

    /// Closes the context menu without mutating panel placement.
    pub(crate) fn close(&mut self) {
        self.is_open = false;
    }

    /// Returns whether the Stripe context menu is currently visible.
    #[must_use]
    pub(crate) const fn is_open(&self) -> bool {
        self.is_open
    }
}

/// Actions exposed by the Stripe panel right-click menu and overflow recovery section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StripeMenuAction {
    MoveToLeft,
    MoveToRight,
    MoveToBottom,
    HidePanel,
    RestorePanel(PanelId),
}

impl StripeMenuAction {
    /// Encodes this menu action into an integer-only `Route<u64>` payload.
    #[must_use]
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::MoveToLeft => 0,
            Self::MoveToRight => 1,
            Self::MoveToBottom => 2,
            Self::HidePanel => 3,
            Self::RestorePanel(panel) => RESTORE_PANEL_RAW_BASE + panel.raw(),
        }
    }

    /// Decodes a `Route<u64>` payload, rejecting out-of-range or unknown panel IDs.
    #[must_use]
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::MoveToLeft),
            1 => Some(Self::MoveToRight),
            2 => Some(Self::MoveToBottom),
            3 => Some(Self::HidePanel),
            RESTORE_PANEL_RAW_BASE.. => match PanelId::from_raw(raw - RESTORE_PANEL_RAW_BASE) {
                Some(panel) => Some(Self::RestorePanel(panel)),
                None => None,
            },
            _ => None,
        }
    }
}

/// Applies a decoded `StripeMenuAction` to `ShellState` without unmounting domain owners.
pub(crate) fn apply_stripe_menu_action(
    shell: &mut ShellState,
    target_panel: PanelId,
    action: StripeMenuAction,
) {
    match action {
        StripeMenuAction::MoveToLeft => shell.move_panel(target_panel, DockArea::Left),
        StripeMenuAction::MoveToRight => shell.move_panel(target_panel, DockArea::Right),
        StripeMenuAction::MoveToBottom => shell.move_panel(target_panel, DockArea::Bottom),
        StripeMenuAction::HidePanel => shell.hide_panel(target_panel),
        StripeMenuAction::RestorePanel(panel) => shell.restore_panel(panel),
    }
}

/// Collects user-hidden stripe panels (excluding internal `Preview` toggle) for recovery.
#[must_use]
pub(crate) fn hidden_stripe_panels(shell: &ShellState) -> Vec<PanelId> {
    PanelId::ALL
        .into_iter()
        .filter(|&panel| panel != PanelId::Preview && shell.placement(panel).hidden)
        .collect()
}

/// Route bindings required by `emit_stripe_context_menu`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StripeMenuBindings {
    pub(crate) dismiss: BoundAction,
    pub(crate) action_route: Route<u64>,
}

/// Pre-registered Wave 8.5 style bundle for the floating Stripe context menu.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StripeMenuStyles {
    pub(crate) card: StyleId,
    pub(crate) item: StyleId,
    pub(crate) item_ink: StyleId,
    pub(crate) separator: StyleId,
    pub(crate) section_label: StyleId,
}

use crate::workbench_app::chrome::tokens;

impl StripeMenuStyles {
    /// Registers elevated card and interactive hover-row styles using Wave 8.5 primitives.
    pub(crate) fn register(
        setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
        colors: ThemeColors,
    ) -> Result<Self, RegisterError> {
        let sp = tokens::spacing();
        let fs = tokens::font_scale();
        let card = intern_menu_card(setup, colors)?;
        let item = intern_menu_item(setup, colors)?;
        let item_ink = setup
            .intern_style(
                StyleEntry::new().with_paint(
                    PaintStyle::new()
                        .with_foreground(ColorVal::INHERIT)
                        .with_font_size(fs.sm()),
                ),
            )
            .map_err(|_| RegisterError::RegistryFull)?;
        let separator = setup
            .intern_style(
                StyleEntry::new()
                    .with_layout(column(
                        grow(),
                        Sizing::Fixed(Px(1.0)),
                        Edges::all(Px(0.0)),
                        AlignItems::Stretch,
                    ))
                    .with_paint(
                        PaintStyle::new().with_background(ColorVal::literal(colors.divider)),
                    ),
            )
            .map_err(|_| RegisterError::RegistryFull)?;
        let section_label = setup
            .intern_style(
                StyleEntry::new()
                    .with_layout(row(
                        grow(),
                        Sizing::Fixed(sp.s20()),
                        Edges::new(tokens::TIGHT_GAP, sp.s8(), Px(0.0), sp.s8()),
                        AlignItems::Center,
                    ))
                    .with_paint(
                        PaintStyle::new()
                            .with_foreground(ColorVal::literal(colors.text_dim))
                            .with_font_size(fs.xs()),
                    ),
            )
            .map_err(|_| RegisterError::RegistryFull)?;
        Ok(Self {
            card,
            item,
            item_ink,
            separator,
            section_label,
        })
    }
}

/// Registers the elevated floating container style for the Stripe context menu card.
fn intern_menu_card(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let fs = tokens::font_scale();
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(
                    column(
                        Sizing::Fixed(tokens::STRIPE_CONTEXT_MENU_W),
                        Sizing::FitContent,
                        Edges::all(tokens::CONTROL_GAP),
                        AlignItems::Stretch,
                    )
                    .with_gap(tokens::TIGHT_GAP),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(colors.popup))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_border_color(ColorVal::literal(colors.popup_border))
                        .with_border_widths(Edges::all(Px(1.0)))
                        .with_corner_radii(Corners::all(tokens::ICON_LABEL_GAP))
                        .with_font_size(fs.sm()),
                ),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers one full-width menu row with Wave 8.5 hover transition and pointer cursor.
fn intern_menu_item(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let variants = VariantSet::new().with_rule(
        StateMask::HOVER,
        PaintOverride::new()
            .with_background(ColorVal::literal(colors.hover_row))
            .with_foreground(ColorVal::literal(colors.selection_fg)),
    );
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(
                    row(
                        grow(),
                        Sizing::Fixed(tokens::STRIPE_CONTEXT_ITEM_H),
                        Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s8()),
                        AlignItems::Center,
                    )
                    .with_gap(sp.s8()),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_corner_radii(Corners::all(rad.sm()))
                        .with_font_size(fs.sm()),
                )
                .with_variants(variants)
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Computes a conservative menu height using the shared row/separator estimator.
pub(super) fn stripe_menu_height_px(hidden_count: usize) -> f32 {
    let extra_rows = if hidden_count == 0 { 0 } else { 1 + hidden_count };
    let sep_count = 1 + usize::from(hidden_count > 0);
    estimate_menu_height(5 + extra_rows, sep_count)
}

/// Clamps the Stripe context menu origin inside the status-bar-safe viewport.
pub(super) fn clamp_stripe_menu_origin(
    anchor: Point<Px>,
    hidden_count: usize,
    viewport: Size<Px>,
) -> Point<Px> {
    clamp_menu_placement(
        Rect { origin: anchor, size: Size::new(Px(1.0), Px(1.0)) },
        Size::new(tokens::STRIPE_CONTEXT_MENU_W, Px(stripe_menu_height_px(hidden_count))),
        status_bar_safe_viewport(viewport),
        Px(DEFAULT_POPOVER_MARGIN_PX),
    )
    .map(|placement| placement.origin())
    .unwrap_or_else(|| Point::new(Px(0.0), Px(0.0)))
}

/// Emits the floating Stripe panel context menu when `state.is_open` is `true`.
pub(crate) fn emit_stripe_context_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StripeMenuStyles,
    state: &StripeContextMenuState,
    bindings: StripeMenuBindings,
) {
    if !state.is_open {
        return;
    }
    let hidden = hidden_stripe_panels(context.shell);
    let origin = clamp_stripe_menu_origin(state.anchor, hidden.len(), context.viewport);
    let scrim = key("kode/stripe_menu/scrim");
    let menu = key("kode/stripe_menu/card");
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    super::mark_scrim_a11y(writer);
    writer.on_click(bindings.dismiss);
    writer.begin_container(menu, styles.card);
    writer.on_click(command_action(context, Command::Noop));
    Anchored::apply_offset(writer, origin.x.0, origin.y.0);
    emit_primary_actions(
        writer,
        context,
        styles,
        menu,
        state.panel,
        bindings.action_route,
    );
    if !hidden.is_empty() {
        emit_restore_section(
            writer,
            context,
            styles,
            menu,
            &hidden,
            bindings.action_route,
        );
    }
    writer.end();
    writer.end();
}

/// Emits the dock move and hide entries for the right-clicked stripe panel icon.
fn emit_primary_actions(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StripeMenuStyles,
    menu: NodeKey,
    panel: PanelId,
    route: Route<u64>,
) {
    let panel_label = panel.label();
    let heading = crate::workbench_app::i18n::tr_args(
        "common-stripe-panel-heading",
        &[("panel", kode_core::i18n::ArgValue::Str(&panel_label))],
    );
    writer.container(menu.child(1), styles.section_label, |writer| {
        writer.text_styled(menu.child(2), context.styles.text.dim, &heading);
    });
    let move_left = crate::workbench_app::i18n::tr("common-stripe-move-left");
    let move_right = crate::workbench_app::i18n::tr("common-stripe-move-right");
    let move_bottom = crate::workbench_app::i18n::tr("common-stripe-move-bottom");
    let hide_panel = crate::workbench_app::i18n::tr("common-stripe-hide-panel");
    let rows = [
        (KodeIcon::ArrowLeft, move_left.as_str(), StripeMenuAction::MoveToLeft),
        (KodeIcon::ArrowRight, move_right.as_str(), StripeMenuAction::MoveToRight),
        (KodeIcon::ArrowDown, move_bottom.as_str(), StripeMenuAction::MoveToBottom),
        (KodeIcon::Close, hide_panel.as_str(), StripeMenuAction::HidePanel),
    ];
    for (idx, (icon, label, action)) in rows.into_iter().enumerate() {
        if idx == 3 {
            writer.begin_container(menu.child(9), styles.separator);
            writer.end();
        }
        emit_menu_row(
            writer,
            styles,
            menu.child(10 + idx as u64),
            icon,
            label,
            route.bind(action.raw()),
        );
    }
}

/// Emits the overflow recovery section allowing users to restore any hidden panel.
fn emit_restore_section(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StripeMenuStyles,
    menu: NodeKey,
    hidden: &[PanelId],
    route: Route<u64>,
) {
    writer.begin_container(menu.child(20), styles.separator);
    writer.end();
    writer.container(menu.child(21), styles.section_label, |writer| {
        let heading = crate::workbench_app::i18n::tr("common-stripe-restore-heading");
        writer.text_styled(menu.child(22), context.styles.text.dim, &heading);
    });
    for (idx, &panel) in hidden.iter().enumerate() {
        let panel_label = panel.label();
        let label = crate::workbench_app::i18n::tr_args(
            "common-stripe-restore-panel",
            &[("panel", kode_core::i18n::ArgValue::Str(&panel_label))],
        );
        let node = menu.child(30 + idx as u64);
        writer.begin_container(node, styles.item);
        writer.on_click(route.bind(StripeMenuAction::RestorePanel(panel).raw()));
        writer.icon_source(node.child(1), panel.icon_source(), styles.item_ink);
        writer.text_styled(node.child(2), styles.item_ink, &label);
        writer.end();
    }
}

/// Emits one full-width clickable row with inheriting foreground color.
fn emit_menu_row(
    writer: &mut SlotWriter,
    styles: &StripeMenuStyles,
    node: NodeKey,
    icon: KodeIcon,
    label: &str,
    action: BoundAction,
) {
    writer.begin_container(node, styles.item);
    writer.on_click(action);
    writer.icon_source(node.child(1), icon.source(), styles.item_ink);
    writer.text_styled(node.child(2), styles.item_ink, label);
    writer.end();
}

#[cfg(test)]
mod tests;
