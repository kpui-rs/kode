// @author kongweiguang

//! Editor card, tab bar, gutter, and code-surface style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Edges, Px, Sizing, StyleId, ValueState};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::Color;

use super::super::{card, column, container, fixed, grow, grow_min_zero, no_padding, padding, row};
use super::EditorStyles;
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

/// Registers editor surfaces and tabs in independent bounded helpers.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<EditorStyles, RegisterError> {
    let (area, card, surface, row, row_active, gutter, code_layer) =
        register_surfaces(setup, colors)?;
    let (tabbar, tabs_scroll, tab, tab_active, tab_accent, tab_accent_idle, tab_actions) =
        register_tabs(setup, colors)?;
    Ok(EditorStyles {
        area,
        card,
        tabbar,
        tabs_scroll,
        tab,
        tab_active,
        tab_accent,
        tab_accent_idle,
        tab_actions,
        surface,
        row,
        row_active,
        gutter,
        code_layer,
    })
}

/// Registers the editor island, 22px rows, 56px gutter, and code layer.
fn register_surfaces(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple7, RegisterError> {
    Ok((
        container(
            setup,
            row(grow(), grow_min_zero(), padding(6.0), AlignItems::Stretch).with_gap(Px(6.0)),
            colors.frame,
            colors.text_body,
            Px(13.0),
        )?,
        card(
            setup,
            column(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.card,
            colors.text_body,
            Px(13.0),
            colors.divider,
            Px(10.0),
        )?,
        container(
            setup,
            column(
                grow(),
                grow_min_zero(),
                Edges::new(Px(8.0), Px(0.0), Px(8.0), Px(0.0)),
                AlignItems::Stretch,
            ),
            colors.card,
            colors.text_body,
            Px(14.0),
        )?,
        container(
            setup,
            row(grow(), fixed(22.0), no_padding(), AlignItems::Center),
            Color::TRANSPARENT,
            colors.text_body,
            Px(14.0),
        )?,
        container(
            setup,
            row(grow(), fixed(22.0), no_padding(), AlignItems::Center),
            colors.active_line,
            colors.text_body,
            Px(14.0),
        )?,
        container(
            setup,
            row(
                fixed(56.0),
                fixed(22.0),
                Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(0.0)),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::End),
            Color::TRANSPARENT,
            colors.gutter_dim,
            Px(14.0),
        )?,
        container(
            setup,
            row(
                grow(),
                grow_min_zero(),
                Edges::new(Px(0.0), Px(24.0), Px(0.0), Px(6.0)),
                AlignItems::Center,
            ),
            Color::TRANSPARENT,
            colors.text_body,
            Px(14.0),
        )?,
    ))
}

/// Registers the 34px tab bar and the active tab's exact 2px top marker.
fn register_tabs(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple7, RegisterError> {
    let tab_width = Sizing::Grow {
        weight: 1.0,
        min: Some(Px(106.0)),
        max: Some(Px(190.0)),
    };
    Ok((
        container(
            setup,
            row(
                grow(),
                fixed(34.0),
                Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(0.0)),
                AlignItems::Stretch,
            ),
            colors.dock,
            colors.text_body,
            Px(12.0),
        )?,
        container(
            setup,
            row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.dock,
            colors.text_body,
            Px(12.0),
        )?,
        container(
            setup,
            column(tab_width, grow(), no_padding(), AlignItems::Stretch),
            Color::TRANSPARENT,
            colors.text_muted,
            Px(12.0),
        )?,
        container(
            setup,
            column(tab_width, grow(), no_padding(), AlignItems::Stretch),
            colors.card,
            colors.text_body,
            Px(12.0),
        )?,
        container(
            setup,
            column(grow(), fixed(2.0), no_padding(), AlignItems::Stretch),
            colors.accent,
            colors.accent,
            Px(12.0),
        )?,
        container(
            setup,
            column(grow(), fixed(2.0), no_padding(), AlignItems::Stretch),
            Color::TRANSPARENT,
            Color::TRANSPARENT,
            Px(12.0),
        )?,
        container(
            setup,
            row(
                Sizing::FitContent,
                grow(),
                Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(4.0)),
                AlignItems::Center,
            )
            .with_gap(Px(2.0)),
            Color::TRANSPARENT,
            colors.text_muted,
            Px(12.0),
        )?,
    ))
}
