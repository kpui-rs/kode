// @author kongweiguang
#![deny(unsafe_code)]

//! Shared menu, popover, scrim, clamp, separator, header, and row emitters for overlays.

use kpui::kit::{Anchored, DEFAULT_POPOVER_MARGIN_PX, PopoverAnchorRect, clamp_popover_origin};
use kpui::prelude::{
    BoundAction, EventCtx, LayoutOverride, LayoutOverrideFlags, LocalNodeKey, NodeKey, Point, Px,
    Rect, SemanticRole, Size, SlotWriter, StyleId,
};
use kpui::render::IconSource;

use super::context_menu::status_bar_safe_viewport;
use super::mark_scrim_a11y;
use crate::workbench_app::emit::common::{RenderContext, command_action, spacer};
use crate::workbench_app::messages::Command;
use crate::workbench_app::theme::UiTheme;

/// Geometry and accessibility specification for an anchored menu card and its scrim.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MenuCardSpec<'a> {
    pub(crate) scrim_key: NodeKey,
    pub(crate) card_key: NodeKey,
    pub(crate) origin: Point<Px>,
    pub(crate) a11y_label: &'a str,
    pub(crate) dismiss_action: BoundAction,
}

/// Visual state flags for one standard `controls.menu_item` row.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MenuRowSpec<'a> {
    pub(crate) icon: Option<IconSource>,
    pub(crate) label: &'a str,
    pub(crate) shortcut: &'a str,
    pub(crate) action: Option<BoundAction>,
    pub(crate) enabled: bool,
    pub(crate) dangerous: bool,
    pub(crate) selected: bool,
    pub(crate) mark_disabled_value: bool,
    pub(crate) pre_dim_disabled_ink: bool,
    pub(crate) shortcut_in_a11y: bool,
}

impl<'a> MenuRowSpec<'a> {
    /// Builds a standard enabled menu row with an icon, label, optional shortcut, and click action.
    #[must_use]
    pub(crate) const fn item(
        icon: IconSource,
        label: &'a str,
        shortcut: &'a str,
        action: BoundAction,
    ) -> Self {
        Self {
            icon: Some(icon),
            label,
            shortcut,
            action: Some(action),
            enabled: true,
            dangerous: false,
            selected: false,
            mark_disabled_value: false,
            pre_dim_disabled_ink: false,
            shortcut_in_a11y: true,
        }
    }

    /// Overrides the row's enabled state.
    #[must_use]
    pub(crate) const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Marks the row as a destructive action rendered with error ink.
    #[must_use]
    pub(crate) const fn with_dangerous(mut self, dangerous: bool) -> Self {
        self.dangerous = dangerous;
        self
    }

    /// Emits `a11y_value("disabled")` when disabled so screen readers announce the state.
    #[must_use]
    pub(crate) const fn with_disabled_a11y_value(mut self) -> Self {
        self.mark_disabled_value = true;
        self
    }

    /// Uses dimmed foreground tokens in addition to `set_disabled(true)`.
    #[must_use]
    pub(crate) const fn with_pre_dim_disabled_ink(mut self) -> Self {
        self.pre_dim_disabled_ink = true;
        self
    }

    /// Renders the row with selected highlight styling.
    #[must_use]
    pub(crate) const fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Keeps `SemanticRole::MenuItem` accessible name strictly equal to `label` without shortcut.
    #[must_use]
    pub(crate) const fn without_shortcut_in_a11y(mut self) -> Self {
        self.shortcut_in_a11y = false;
        self
    }
}

/// Clamps an anchor rect to the status-bar-safe viewport using `kpui::kit::clamp_popover_origin`.
#[must_use]
pub(crate) fn clamp_origin(anchor: Rect<Px>, size: Size<Px>, viewport: Size<Px>) -> Point<Px> {
    PopoverAnchorRect::from_rect(anchor)
        .and_then(|rect| {
            clamp_popover_origin(
                rect,
                size,
                status_bar_safe_viewport(viewport),
                Px(DEFAULT_POPOVER_MARGIN_PX),
            )
        })
        .map_or_else(|| Point::new(Px(0.0), Px(0.0)), |p| p.origin())
}

/// Clamps a zero-sized point anchor `(x, y)` for a menu of `(width, height)`.
#[must_use]
pub(crate) fn clamp_point_origin(
    anchor_pos: (f32, f32),
    width: f32,
    height: f32,
    viewport: Size<Px>,
) -> Point<Px> {
    clamp_origin(
        Rect {
            origin: Point::new(Px(anchor_pos.0), Px(anchor_pos.1)),
            size: Size::new(Px(0.0), Px(0.0)),
        },
        Size::new(Px(width), Px(height)),
        viewport,
    )
}

/// Emits a click-outside scrim and anchored `controls.menu` card with `SemanticRole::Menu`.
pub(crate) fn emit_menu_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    spec: MenuCardSpec<'_>,
    body: impl FnOnce(&mut SlotWriter),
) {
    writer.begin_container(spec.scrim_key, context.styles.shell.controls.popup_scrim);
    mark_scrim_a11y(writer);
    writer.on_click(spec.dismiss_action);
    writer.container(spec.card_key, context.styles.shell.controls.menu, |writer| {
        writer.on_click(command_action(context, Command::Noop));
        Anchored::apply_offset(writer, spec.origin.x.0, spec.origin.y.0);
        if !spec.a11y_label.is_empty() {
            writer.a11y(SemanticRole::Menu, spec.a11y_label);
        }
        body(writer);
    });
    writer.end();
}

/// Emits one horizontal menu divider (`controls.menu_separator`).
pub(crate) fn emit_separator(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    divider_key: NodeKey,
) {
    writer.begin_container(divider_key, context.styles.shell.controls.menu_separator);
    writer.end();
}

/// Emits one `SemanticRole::MenuItem` row with optional icon, label, spacer, and shortcut hint.
pub(crate) fn emit_menu_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row_key: NodeKey,
    spec: MenuRowSpec<'_>,
) {
    let row_style = if spec.selected {
        context.styles.shell.dock.explorer_row_selected
    } else {
        context.styles.shell.controls.menu_item
    };
    let a11y_label = if !spec.shortcut_in_a11y || spec.shortcut.is_empty() {
        spec.label.to_owned()
    } else {
        format!("{} {}", spec.label, spec.shortcut)
    };
    let (icon_ink, label_ink, shortcut_ink) = if !spec.enabled && spec.pre_dim_disabled_ink {
        (
            context.styles.text.dim,
            context.styles.text.dim,
            context.styles.text.dim,
        )
    } else if spec.selected && context.shell.theme == UiTheme::Dark {
        (
            context.styles.text.white,
            context.styles.text.white,
            context.styles.text.dim,
        )
    } else if spec.dangerous && spec.enabled {
        (
            context.styles.text.error,
            context.styles.text.error,
            context.styles.text.dim,
        )
    } else {
        (
            context.styles.text.muted,
            context.styles.text.body,
            context.styles.text.dim,
        )
    };

    writer.begin_container(row_key, row_style);
    writer.a11y(SemanticRole::MenuItem, &a11y_label);
    if !spec.enabled {
        if spec.mark_disabled_value {
            writer.a11y_value("disabled");
        }
        writer.set_disabled(true);
    }
    if let Some(action) = spec.action {
        writer.on_click(action);
    }
    if let Some(icon) = spec.icon {
        writer.icon_source(row_key.child(1), icon, icon_ink);
    }
    writer.text_styled(row_key.child(2), label_ink, spec.label);
    if !spec.shortcut.is_empty() {
        spacer(writer, context, row_key.child(3));
        writer.text_styled(row_key.child(4), shortcut_ink, spec.shortcut);
    }
    writer.end();
}

/// Emits a click-outside scrim and positioned menu card with optional custom card style and width.
#[allow(clippy::too_many_arguments, reason = "Direct declarative card spec avoiding temporary structs")]
pub(crate) fn emit_styled_menu_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    scrim_key: NodeKey,
    card_key: NodeKey,
    card_style: StyleId,
    origin: Point<Px>,
    fixed_width_px: Option<f32>,
    a11y_label: Option<&str>,
    dismiss_action: BoundAction,
    body: impl FnOnce(&mut SlotWriter),
) {
    writer.begin_container(scrim_key, context.styles.shell.controls.popup_scrim);
    mark_scrim_a11y(writer);
    writer.on_click(dismiss_action);
    writer.begin_container(card_key, card_style);
    writer.on_click(command_action(context, Command::Noop));
    if let Some(width) = fixed_width_px
        && let Ok(ov) = LayoutOverride::new_checked(
            width,
            0.0,
            origin.x.0,
            origin.y.0,
            LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::OVERLAY_OFFSET,
        )
    {
        writer.set_layout_override(ov);
    } else {
        Anchored::apply_offset(writer, origin.x.0, origin.y.0);
    }
    if let Some(label) = a11y_label
        && !label.is_empty()
    {
        writer.a11y(SemanticRole::Menu, label);
    }
    body(writer);
    writer.end();
    writer.end();
}

/// Emits a simple `SemanticRole::MenuItem` row with icon, label, optional click, and disabled state.
#[allow(clippy::too_many_arguments, reason = "Direct declarative row emitter")]
pub(crate) fn emit_simple_menu_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row_key: NodeKey,
    icon: Option<IconSource>,
    label: &str,
    action: Option<BoundAction>,
    enabled: bool,
    disabled_action: Option<BoundAction>,
) {
    let fg = if enabled { context.styles.text.body } else { context.styles.text.dim };
    let icon_fg = if enabled { context.styles.text.muted } else { context.styles.text.dim };
    writer.begin_container(row_key, context.styles.shell.controls.menu_item);
    writer.a11y(SemanticRole::MenuItem, label);
    if !enabled {
        writer.a11y_value("disabled");
        writer.set_disabled(true);
        if let Some(act) = disabled_action {
            writer.on_click(act);
        }
    } else if let Some(act) = action {
        writer.on_click(act);
    }
    if let Some(src) = icon {
        writer.icon_source(row_key.child(1), src, icon_fg);
    }
    writer.text_styled(row_key.child(2), fg, label);
    writer.end();
}

/// Returns `true` when `pos` falls inside the committed bounds or hit-test subtree of `card_key`.
#[must_use]
pub(crate) fn is_pointer_inside_card(
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
    card_key: NodeKey,
) -> bool {
    let local_key = LocalNodeKey::semantic(card_key);
    if ctx.node_bounds(local_key).is_some_and(|r| {
        pos.x.0 >= r.origin.x.0
            && pos.x.0 < r.origin.x.0 + r.size.width.0
            && pos.y.0 >= r.origin.y.0
            && pos.y.0 < r.origin.y.0 + r.size.height.0
    }) {
        return true;
    }
    ctx.hit_test(pos).is_some_and(|hit| {
        hit.local_key() == local_key || ctx.ancestors(hit).any(|a| a.local_key() == local_key)
    })
}
