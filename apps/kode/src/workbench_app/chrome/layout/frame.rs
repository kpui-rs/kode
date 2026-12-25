// @author kongweiguang

//! Frame, topbar, stripe, and statusbar style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, DisplayMode, Edges, LayoutStyle, PaintOverride, PaintStyle, Px,
    Sizing, StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes};
use kpui::types::{Color, Corners, StateMask};

use super::super::{
    column, container, fixed, grow, grow_min_zero, intern, no_padding, padding, row,
};
use super::FrameStyles;
use crate::workbench_app::geometry::{
    PANEL_GAP, RADIUS_ROW, STATUS_HEIGHT, STRIPE_BTN, STRIPE_W, TOP_BAR,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

type StyleTuple7 = (
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
);
type StyleTuple6 = (StyleId, StyleId, StyleId, StyleId, StyleId, StyleId);

/// Registers core frame and stripe styles in two bounded helpers.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<FrameStyles, RegisterError> {
    let (root_stack, root, workbench, topbar, topbar_group, fit_row, body) =
        register_core(setup, colors)?;
    let (stripe, stripe_zone, stripe_button, stripe_button_active, statusbar, spacer) =
        register_stripes(setup, colors)?;
    let topbar_pill = register_topbar_pill(setup, colors)?;
    Ok(FrameStyles {
        root_stack,
        root,
        workbench,
        topbar,
        topbar_group,
        topbar_pill,
        fit_row,
        body,
        stripe,
        stripe_zone,
        stripe_button,
        stripe_button_active,
        statusbar,
        spacer,
    })
}

/// Registers the interactive topbar project/branch pill with smooth hover and press feedback.
fn register_topbar_pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let variants = VariantSet::new()
        .with_rule(
            StateMask::HOVER,
            PaintOverride::new()
                .with_background(ColorVal::literal(colors.hover_row))
                .with_foreground(ColorVal::literal(colors.text_body)),
        )
        .with_rule(
            StateMask::ACTIVE,
            PaintOverride::new()
                .with_background(ColorVal::literal(colors.active_surface))
                .with_foreground(ColorVal::literal(colors.text_body)),
        );
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    fixed(26.0),
                    Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(5.0)),
                    AlignItems::Center,
                )
                .with_gap(Px(5.0)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_corner_radii(Corners::all(Px(6.0)))
                    .with_font_size(Px(12.5)),
            )
            .with_variants(variants)
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

/// Registers the outer stack, flex shell, workbench column, topbar, and body.
fn register_core(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple7, RegisterError> {
    Ok((
        container(
            setup,
            LayoutStyle::new()
                .with_display(DisplayMode::Stack)
                .with_width(grow_min_zero())
                .with_height(grow_min_zero())
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            colors.frame,
            colors.text_body,
            Px(13.0),
        )?,
        container(
            setup,
            column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch)
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            colors.frame,
            colors.text_body,
            Px(13.0),
        )?,
        container(
            setup,
            column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.frame,
            colors.text_body,
            Px(13.0),
        )?,
        container(
            setup,
            row(
                grow_min_zero(),
                fixed(TOP_BAR),
                Edges::new(Px(0.0), Px(4.0), Px(0.0), Px(0.0)),
                AlignItems::Center,
            ),
            colors.frame,
            colors.text_body,
            Px(13.0),
        )?,
        container(
            setup,
            row(
                Sizing::FitContent,
                grow_min_zero(),
                no_padding(),
                AlignItems::Center,
            )
            .with_gap(Px(4.0)),
            Color::TRANSPARENT,
            colors.text_body,
            Px(13.0),
        )?,
        container(
            setup,
            row(
                Sizing::FitContent,
                Sizing::FitContent,
                no_padding(),
                AlignItems::Center,
            )
            .with_gap(Px(4.0)),
            Color::TRANSPARENT,
            colors.text_body,
            Px(13.0),
        )?,
        container(
            setup,
            row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.frame,
            colors.text_body,
            Px(13.0),
        )?,
    ))
}

/// Registers both 32px stripes, 24px hit targets, and the 26px statusbar.
fn register_stripes(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple6, RegisterError> {
    Ok((
        container(
            setup,
            column(
                fixed(STRIPE_W),
                grow(),
                Edges::new(Px(PANEL_GAP), Px(0.0), Px(PANEL_GAP), Px(0.0)),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::SpaceBetween),
            colors.frame,
            colors.text_muted,
            Px(13.0),
        )?,
        container(
            setup,
            column(
                grow(),
                Sizing::FitContent,
                padding(PANEL_GAP * 0.5),
                AlignItems::Center,
            )
            .with_gap(Px(PANEL_GAP)),
            Color::TRANSPARENT,
            colors.text_muted,
            Px(13.0),
        )?,
        stripe_button_style(setup, colors, false)?,
        stripe_button_style(setup, colors, true)?,
        container(
            setup,
            row(
                grow(),
                fixed(STATUS_HEIGHT),
                Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(10.0)),
                AlignItems::Center,
            )
            .with_gap(Px(6.0)),
            colors.frame,
            colors.text_muted,
            Px(11.5),
        )?,
        intern(
            setup,
            StyleEntry::new().with_layout(LayoutStyle::new().with_width(grow_min_zero())),
        )?,
    ))
}

/// Registers an idle or active 24px stripe icon button with smooth hover and press transitions.
fn stripe_button_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let paint = if active {
        PaintStyle::new()
            .with_background(ColorVal::literal(colors.accent_fill))
            .with_foreground(ColorVal::literal(Color::WHITE))
            .with_border_color(ColorVal::literal(colors.accent_fill))
            .with_border_widths(Edges::all(Px(1.0)))
            .with_corner_radii(Corners::all(Px(RADIUS_ROW)))
            .with_font_size(Px(13.0))
    } else {
        PaintStyle::new()
            .with_background(ColorVal::literal(Color::TRANSPARENT))
            .with_foreground(ColorVal::literal(colors.text_muted))
            .with_corner_radii(Corners::all(Px(RADIUS_ROW)))
            .with_font_size(Px(13.0))
    };
    let variants = if active {
        VariantSet::new()
            .with_rule(
                StateMask::HOVER,
                PaintOverride::new()
                    .with_background(ColorVal::literal(colors.accent_hover))
                    .with_border_color(ColorVal::literal(colors.accent_hover)),
            )
            .with_rule(
                StateMask::ACTIVE,
                PaintOverride::new()
                    .with_background(ColorVal::literal(colors.accent_active))
                    .with_border_color(ColorVal::literal(colors.accent_active)),
            )
    } else {
        VariantSet::new()
            .with_rule(
                StateMask::HOVER,
                PaintOverride::new()
                    .with_background(ColorVal::literal(colors.hover_row))
                    .with_foreground(ColorVal::literal(colors.text_body)),
            )
            .with_rule(
                StateMask::ACTIVE,
                PaintOverride::new()
                    .with_background(ColorVal::literal(colors.active_surface))
                    .with_foreground(ColorVal::literal(colors.text_body)),
            )
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    fixed(STRIPE_BTN),
                    fixed(STRIPE_BTN),
                    no_padding(),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::Center),
            )
            .with_paint(paint)
            .with_variants(variants)
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}
