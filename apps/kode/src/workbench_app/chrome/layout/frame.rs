// @author kongweiguang

//! Frame, topbar, stripe, and statusbar style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, DisplayMode, Edges, LayoutStyle, Px, Sizing, StyleEntry, StyleId, ValueState,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::Color;

use super::super::{
    card, column, container, fixed, grow, grow_min_zero, intern, no_padding, padding, row,
};
use super::FrameStyles;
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
    Ok(FrameStyles {
        root_stack,
        root,
        workbench,
        topbar,
        topbar_group,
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
                .with_width(grow())
                .with_height(grow()),
            colors.frame,
            colors.text_body,
            Px(13.0),
        )?,
        container(
            setup,
            column(grow(), grow(), no_padding(), AlignItems::Stretch),
            colors.frame,
            colors.text_body,
            Px(13.0),
        )?,
        container(
            setup,
            column(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.frame,
            colors.text_body,
            Px(13.0),
        )?,
        container(
            setup,
            row(
                grow(),
                fixed(40.0),
                Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(6.0)),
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
            row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.frame,
            colors.text_body,
            Px(13.0),
        )?,
    ))
}

/// Registers both 38px stripes, 28px hit targets, and the 26px statusbar.
fn register_stripes(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple6, RegisterError> {
    Ok((
        container(
            setup,
            column(
                fixed(38.0),
                grow(),
                Edges::new(Px(2.0), Px(0.0), Px(2.0), Px(0.0)),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::SpaceBetween),
            colors.frame,
            colors.text_muted,
            Px(13.0),
        )?,
        container(
            setup,
            column(grow(), Sizing::FitContent, padding(3.0), AlignItems::Center).with_gap(Px(4.0)),
            Color::TRANSPARENT,
            colors.text_muted,
            Px(13.0),
        )?,
        card(
            setup,
            row(fixed(28.0), fixed(28.0), no_padding(), AlignItems::Center)
                .with_justify_content(JustifyContent::Center),
            Color::TRANSPARENT,
            colors.text_muted,
            Px(13.0),
            Color::TRANSPARENT,
            Px(7.0),
        )?,
        card(
            setup,
            row(fixed(28.0), fixed(28.0), no_padding(), AlignItems::Center)
                .with_justify_content(JustifyContent::Center),
            colors.accent_fill,
            Color::WHITE,
            Px(13.0),
            colors.accent_fill,
            Px(7.0),
        )?,
        container(
            setup,
            row(
                grow(),
                fixed(26.0),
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
