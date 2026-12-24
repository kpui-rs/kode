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
    let (
        tabbar,
        tabs_scroll,
        tab,
        tab_active,
        tab_accent,
        tab_accent_idle,
        tab_content,
        tab_close,
        tab_actions,
    ) = register_tabs(setup, colors)?;
    Ok(EditorStyles {
        area,
        card,
        tabbar,
        tabs_scroll,
        tab,
        tab_active,
        tab_accent,
        tab_accent_idle,
        tab_content,
        tab_close,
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
                fixed(22.0),
                Edges::new(Px(0.0), Px(16.0), Px(0.0), Px(6.0)),
                AlignItems::Center,
            ),
            Color::TRANSPARENT,
            colors.text_body,
            Px(14.0),
        )?,
    ))
}

type TabStyleTuple = (
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
);
type StyleTuple4 = (StyleId, StyleId, StyleId, StyleId);
type StyleTuple5 = (StyleId, StyleId, StyleId, StyleId, StyleId);

/// Registers the 34px tab bar, intrinsic-width tabs, and explicit 10px/8px + 8px close spacing.
fn register_tabs(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<TabStyleTuple, RegisterError> {
    let (tabbar, tabs_scroll, tab, tab_active) = register_tab_shell(setup, colors)?;
    let (tab_accent, tab_accent_idle, tab_content, tab_close, tab_actions) =
        register_tab_items(setup, colors)?;
    Ok((
        tabbar,
        tabs_scroll,
        tab,
        tab_active,
        tab_accent,
        tab_accent_idle,
        tab_content,
        tab_close,
        tab_actions,
    ))
}

/// Registers the 34px tab bar rail and intrinsic-width tab wrappers.
fn register_tab_shell(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple4, RegisterError> {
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
            row(
                grow_min_zero(),
                grow_min_zero(),
                no_padding(),
                AlignItems::Stretch,
            ),
            colors.dock,
            colors.text_body,
            Px(12.0),
        )?,
        container(
            setup,
            column(
                Sizing::FitContent,
                grow(),
                no_padding(),
                AlignItems::Stretch,
            ),
            Color::TRANSPARENT,
            colors.text_muted,
            Px(12.0),
        )?,
        container(
            setup,
            column(
                Sizing::FitContent,
                grow(),
                no_padding(),
                AlignItems::Stretch,
            ),
            colors.card,
            colors.text_body,
            Px(12.0),
        )?,
    ))
}

/// Registers tab accents, crisp 10px/8px content padding, 8px close-button gap, and trailing actions.
fn register_tab_items(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple5, RegisterError> {
    Ok((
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
                fixed(32.0),
                Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(10.0)),
                AlignItems::Center,
            )
            .with_gap(Px(6.0)),
            Color::TRANSPARENT,
            colors.text_body,
            Px(12.0),
        )?,
        card(
            setup,
            row(fixed(18.0), fixed(18.0), no_padding(), AlignItems::Center)
                .with_justify_content(JustifyContent::Center),
            Color::TRANSPARENT,
            colors.text_dim,
            Px(12.0),
            Color::TRANSPARENT,
            Px(4.0),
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
