// @author kongweiguang

//! Editor card, tab bar, gutter, caret, minimap, scrollbar, and code-surface style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Edges, Px, Sizing, StyleId, ValueState};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::Color;

use super::super::{
    card, column, container, fixed, grow, grow_min_zero, no_padding, padding, row, text,
};
use super::EditorStyles;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::{ThemeColors, rgba};

type SurfaceStyles = (
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
);

type ExtraStyles = (
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
);

/// Registers editor surfaces, tabs, caret, minimap, scrollbar, and find bar styles.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<EditorStyles, RegisterError> {
    let (area, card, surface, lines_col, row, row_active, gutter, code_layer) =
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
    let (
        caret,
        selection_bg,
        dirty_dot,
        minimap_rail,
        minimap_bar,
        scrollbar_track,
        scrollbar_thumb,
        find_bar,
    ) = register_extras(setup, colors)?;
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
        lines_col,
        row,
        row_active,
        gutter,
        code_layer,
        caret,
        selection_bg,
        dirty_dot,
        minimap_rail,
        minimap_bar,
        scrollbar_track,
        scrollbar_thumb,
        find_bar,
    })
}

/// Registers the editor island, horizontal surface row, lines column, 22px rows, and 56px gutter.
fn register_surfaces(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<SurfaceStyles, RegisterError> {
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
            row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.card,
            colors.text_body,
            Px(14.0),
        )?,
        container(
            setup,
            column(
                grow_min_zero(),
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

/// Registers caret bar, selection highlight, dirty tab dot, minimap, scrollbar, and find bar.
fn register_extras(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<ExtraStyles, RegisterError> {
    let (caret, selection_bg, dirty_dot) = register_caret_and_selection(setup, colors)?;
    let (minimap_rail, minimap_bar, scrollbar_track, scrollbar_thumb, find_bar) =
        register_editor_overlays(setup, colors)?;
    Ok((
        caret,
        selection_bg,
        dirty_dot,
        minimap_rail,
        minimap_bar,
        scrollbar_track,
        scrollbar_thumb,
        find_bar,
    ))
}

/// Registers the 2px accent caret bar, translucent selection fill, and dirty-tab dot style.
fn register_caret_and_selection(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId), RegisterError> {
    let caret = container(
        setup,
        column(fixed(2.0), fixed(18.0), no_padding(), AlignItems::Stretch),
        colors.accent,
        colors.accent,
        Px(14.0),
    )?;
    let selection_bg = container(
        setup,
        row(
            Sizing::FitContent,
            fixed(18.0),
            no_padding(),
            AlignItems::Center,
        ),
        colors.accent_soft,
        colors.selection_fg,
        Px(14.0),
    )?;
    let dirty_dot = text(setup, colors.accent, Px(10.0))?;
    Ok((caret, selection_bg, dirty_dot))
}

/// Registers minimap strip, slim vertical scrollbar, and floating find bar styles.
fn register_editor_overlays(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple5, RegisterError> {
    let [dr, dg, db, _] = colors.text_dim.to_rgba8_premul();
    let minimap_fill = rgba(dr, dg, db, 90);
    let thumb_fill = rgba(dr, dg, db, 115);
    let minimap_rail = container(
        setup,
        column(
            fixed(56.0),
            grow_min_zero(),
            Edges::new(Px(8.0), Px(6.0), Px(8.0), Px(6.0)),
            AlignItems::Stretch,
        )
        .with_gap(Px(1.0)),
        colors.dock,
        colors.text_dim,
        Px(10.0),
    )?;
    let minimap_bar = card(
        setup,
        row(grow(), fixed(3.0), no_padding(), AlignItems::Center),
        minimap_fill,
        minimap_fill,
        Px(10.0),
        Color::TRANSPARENT,
        Px(1.0),
    )?;
    let scrollbar_track = container(
        setup,
        column(
            fixed(8.0),
            grow_min_zero(),
            Edges::new(Px(2.0), Px(1.0), Px(2.0), Px(1.0)),
            AlignItems::Center,
        ),
        Color::TRANSPARENT,
        Color::TRANSPARENT,
        Px(10.0),
    )?;
    let scrollbar_thumb = card(
        setup,
        column(fixed(4.0), fixed(24.0), no_padding(), AlignItems::Stretch),
        thumb_fill,
        thumb_fill,
        Px(10.0),
        Color::TRANSPARENT,
        Px(2.0),
    )?;
    let find_bar = card(
        setup,
        row(
            grow(),
            fixed(34.0),
            Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(10.0)),
            AlignItems::Center,
        )
        .with_gap(Px(6.0)),
        colors.card_elevated,
        colors.text_body,
        Px(12.0),
        colors.popup_border,
        Px(6.0),
    )?;
    Ok((
        minimap_rail,
        minimap_bar,
        scrollbar_track,
        scrollbar_thumb,
        find_bar,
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
