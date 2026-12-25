// @author kongweiguang

//! Editor card, tab bar, gutter, caret, minimap, scrollbar, and code-surface style registration.

mod tabs;

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintStyle, Px, Sizing, StyleEntry, StyleId, ValueState,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::Color;

use super::super::{card, column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use super::EditorStyles;
use crate::workbench_app::geometry::{PANEL_GAP, RADIUS_PANEL};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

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

type ExtraStyles = (StyleId, StyleId, StyleId, StyleId);

/// Registers editor surfaces, tabs, caret, minimap, scrollbar, and find bar styles.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<EditorStyles, RegisterError> {
    let (area, card, surface, lines_col, row, row_active, gutter, code_layer) =
        register_surfaces(setup, colors)?;
    let t = tabs::register_tabs(setup, colors)?;
    let (caret, selection_bg, find_bar, fold_slot) = register_extras(setup, colors)?;
    Ok(EditorStyles {
        area,
        card,
        tabbar: t.tabbar,
        tabs_scroll: t.tabs_scroll,
        tab: t.tab,
        tab_active: t.tab_active,
        tab_active_inactive: t.tab_active_inactive,
        tab_accent: t.tab_accent,
        tab_accent_inactive: t.tab_accent_inactive,
        tab_accent_idle: t.tab_accent_idle,
        tab_content: t.tab_content,
        tab_label: t.tab_label,
        tab_label_italic: t.tab_label_italic,
        tab_close: t.tab_close,
        tab_dirty_dot: t.tab_dirty_dot,
        tab_divider: t.tab_divider,
        tab_fade_left: t.tab_fade_left,
        tab_fade_right: t.tab_fade_right,
        tab_nav_btn: t.tab_nav_btn,
        tab_nav_btn_disabled: t.tab_nav_btn_disabled,
        tab_actions: t.tab_actions,
        seg_track: t.seg_track,
        seg_btn: t.seg_btn,
        seg_btn_active: t.seg_btn_active,
        seg_btn_disabled: t.seg_btn_disabled,
        rename_input: t.rename_input,
        mru_card: t.mru_card,
        mru_row: t.mru_row,
        mru_row_selected: t.mru_row_selected,
        surface,
        lines_col,
        row,
        row_active,
        gutter,
        fold_slot,
        code_layer,
        caret,
        selection_bg,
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
            row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch)
                .with_gap(Px(PANEL_GAP)),
            colors.frame,
            colors.text_body,
            Px(13.0),
        )?,
        card(
            setup,
            column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.card,
            colors.text_body,
            Px(13.0),
            colors.divider,
            Px(RADIUS_PANEL),
        )?,
        text_surface(
            setup,
            row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.card,
            colors.text_body,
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
                fixed(62.0),
                fixed(22.0),
                Edges::new(Px(0.0), Px(4.0), Px(0.0), Px(0.0)),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::End),
            Color::TRANSPARENT,
            colors.gutter_dim,
            Px(14.0),
        )?,
        text_surface(
            setup,
            row(
                grow(),
                fixed(22.0),
                Edges::new(Px(0.0), Px(16.0), Px(0.0), Px(6.0)),
                AlignItems::Center,
            ),
            Color::TRANSPARENT,
            colors.text_body,
        )?,
    ))
}

/// Registers an editor surface style with the declarative text I-beam cursor.
fn text_surface(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: kpui::prelude::LayoutStyle,
    background: Color,
    foreground: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(layout)
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(background))
                    .with_foreground(ColorVal::literal(foreground))
                    .with_font_size(Px(14.0)),
            )
            .with_cursor(CursorIcon::Text),
    )
}

/// Registers caret bar, selection highlight, dirty tab dot, minimap, scrollbar, and find bar.
fn register_extras(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<ExtraStyles, RegisterError> {
    let (caret, selection_bg) = register_caret_and_selection(setup, colors)?;
    let find_bar = register_find_bar(setup, colors)?;
    let fold_slot = container(
        setup,
        row(fixed(14.0), fixed(22.0), no_padding(), AlignItems::Center)
            .with_justify_content(JustifyContent::Center),
        Color::TRANSPARENT,
        colors.gutter_dim,
        Px(12.0),
    )?;
    Ok((caret, selection_bg, find_bar, fold_slot))
}

/// Registers the 2px accent caret bar and translucent selection fill.
fn register_caret_and_selection(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId), RegisterError> {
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
    Ok((caret, selection_bg))
}

/// Registers the floating find-and-replace bar style.
fn register_find_bar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    card(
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
    )
}
