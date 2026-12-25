// @author kongweiguang

//! Side/bottom dock surfaces and content-row style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintOverride, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes};
use kpui::types::{Color, Corners, StateMask};

use super::super::tokens::{self, FONT_MICRO, FONT_STATUS, TIGHT_GAP, CONTROL_GAP, ICON_LABEL_GAP};
use super::super::{
    card, column, container, fixed, grow, grow_min_zero, intern, no_padding, padding, row,
};
use super::DockStyles;
use crate::workbench_app::geometry::{
    LEFT_DOCK, PANEL_HEADER_H, RADIUS_PANEL, RADIUS_ROW, RIGHT_DOCK, TERMINAL_DEFAULT, TREE_ROW,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

type StyleTuple5 = (StyleId, StyleId, StyleId, StyleId, StyleId);

/// Registers dock surfaces and content styles in bounded helpers.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<DockStyles, RegisterError> {
    let (left, right, full, header, body) = register_surfaces(setup, colors)?;
    let fs = tokens::font_scale();
    let bottom = card(
        setup,
        column(
            grow_min_zero(),
            fixed(TERMINAL_DEFAULT),
            no_padding(),
            AlignItems::Stretch,
        )
        .with_overflow(OverflowAxes::all(Overflow::Clip)),
        colors.dock,
        colors.text_body,
        fs.base(),
        colors.popup_border,
        Px(RADIUS_PANEL),
    )?;
    let (input, commit_bar, commit_footer, tree_row, tree_row_selected) =
        register_content(setup, colors)?;
    let (scrollbar_track, scrollbar_thumb) = register_scrollbar(setup, colors)?;
    Ok(DockStyles {
        left,
        right,
        bottom,
        full,
        header,
        body,
        input,
        commit_bar,
        commit_footer,
        tree_row,
        tree_row_selected,
        scrollbar_track,
        scrollbar_thumb,
    })
}

/// Registers side/full dock surfaces and their 30px single-tool headers.
fn register_surfaces(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple5, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    Ok((
        card(
            setup,
            column(
                fixed(LEFT_DOCK),
                grow_min_zero(),
                no_padding(),
                AlignItems::Stretch,
            ),
            colors.dock,
            colors.text_body,
            fs.base(),
            colors.popup_border,
            Px(RADIUS_PANEL),
        )?,
        card(
            setup,
            column(
                fixed(RIGHT_DOCK),
                grow_min_zero(),
                no_padding(),
                AlignItems::Stretch,
            ),
            colors.dock,
            colors.text_body,
            fs.base(),
            colors.popup_border,
            Px(RADIUS_PANEL),
        )?,
        card(
            setup,
            column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch)
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            colors.dock,
            colors.text_body,
            fs.base(),
            colors.popup_border,
            Px(RADIUS_PANEL),
        )?,
        container(
            setup,
            row(
                grow_min_zero(),
                fixed(PANEL_HEADER_H),
                Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s12()),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::SpaceBetween)
            .with_gap(sp.s6())
            .with_overflow(OverflowAxes::all(Overflow::Clip)),
            colors.dock,
            colors.text_body,
            fs.sm(),
        )?,
        container(
            setup,
            column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch)
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            colors.dock,
            colors.text_body,
            fs.base(),
        )?,
    ))
}

/// Registers input, Commit, and exact 24px Explorer row styles.
fn register_content(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple5, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    Ok((
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(
                        grow(),
                        fixed(26.0),
                        Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s8()),
                        AlignItems::Center,
                    )
                    .with_gap(sp.s4()),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(colors.input_bg))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_border_color(ColorVal::literal(colors.input_border))
                        .with_border_widths(Edges::all(Px(1.0)))
                        .with_corner_radii(Corners::all(rad.md()))
                        .with_font_size(fs.sm()),
                )
                .with_variants(
                    VariantSet::new()
                        .with_rule(
                            StateMask::HOVER,
                            PaintOverride::new()
                                .with_border_color(ColorVal::literal(colors.border_hover)),
                        )
                        .with_rule(
                            StateMask::FOCUS_VISIBLE,
                            PaintOverride::new()
                                .with_border_color(ColorVal::literal(colors.accent)),
                        ),
                )
                .with_cursor(CursorIcon::Text)
                .with_transition(TransitionSpec::fast()),
        )?,
        container(
            setup,
            row(
                grow(),
                fixed(30.0),
                Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s8()),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::SpaceBetween),
            colors.dock,
            colors.text_muted,
            FONT_STATUS,
        )?,
        container(
            setup,
            column(
                grow(),
                Sizing::FitContent,
                padding(sp.s8().0),
                AlignItems::Stretch,
            )
            .with_gap(ICON_LABEL_GAP),
            colors.dock,
            colors.text_body,
            fs.sm(),
        )?,
        tree_row(setup, colors, false)?,
        tree_row(setup, colors, true)?,
    ))
}

/// Builds one 26px tree row with smooth hover/press transitions and pointer cursor.
fn tree_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    selected: bool,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let base_bg = if selected {
        colors.active_row
    } else {
        Color::TRANSPARENT
    };
    let hover_bg = if selected {
        colors.active_row
    } else {
        colors.hover_row
    };
    let active_bg = if selected {
        colors.accent_soft
    } else {
        colors.active_row
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow(),
                    fixed(TREE_ROW),
                    Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s6()),
                    AlignItems::Center,
                )
                .with_gap(CONTROL_GAP),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(base_bg))
                    .with_foreground(ColorVal::literal(if selected {
                        colors.text_body
                    } else {
                        colors.text_muted
                    }))
                    .with_corner_radii(Corners::all(Px(RADIUS_ROW)))
                    .with_font_size(fs.base()),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(hover_bg))
                            .with_foreground(ColorVal::literal(colors.text_body)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(active_bg))
                            .with_foreground(ColorVal::literal(colors.text_body)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::micro()),
    )
}

/// Registers slim vertical scrollbar track and thumb styles shared across virtualized panes.
fn register_scrollbar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId), RegisterError> {
    let thumb_color = kpui::kit::with_alpha(colors.text_dim, 110.0 / 255.0);
    let thumb_hover = kpui::kit::with_alpha(colors.text_dim, 175.0 / 255.0);
    let thumb_active = kpui::kit::with_alpha(colors.text_dim, 220.0 / 255.0);
    let track = container(
        setup,
        column(
            fixed(6.0),
            grow_min_zero(),
            no_padding(),
            AlignItems::Center,
        ),
        Color::TRANSPARENT,
        Color::TRANSPARENT,
        FONT_MICRO,
    )?;
    let thumb = intern(
        setup,
        StyleEntry::new()
            .with_layout(column(
                fixed(4.0),
                fixed(24.0),
                no_padding(),
                AlignItems::Stretch,
            ))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(thumb_color))
                    .with_corner_radii(Corners::all(TIGHT_GAP)),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new().with_background(ColorVal::literal(thumb_hover)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new().with_background(ColorVal::literal(thumb_active)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )?;
    Ok((track, thumb))
}
