// @author kongweiguang
#![deny(unsafe_code)]

//! Clipped content pane, 2×4 theme swatch grid, and compact button styles for Settings.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, Px, Sizing, StyleEntry, StyleId, TransitionSpec,
    ValueState,
};
use kpui::style::{
    AlignItems, JustifyContent, Overflow, OverflowAxes, PaintOverride, PaintStyle, VariantSet,
};
use kpui::types::{Color, Corners, StateMask};

use super::super::super::{card, column, container, fixed, grow_min_zero, intern, no_padding, row};
use crate::theme::KodeThemeId;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::{ThemeColors, theme_colors_for_preset};

pub(super) struct ContentStyles {
    pub(super) main_col: StyleId,
    pub(super) section_card: StyleId,
    pub(super) setting_row: StyleId,
    pub(super) setting_text_col: StyleId,
    pub(super) grid_col: StyleId,
    pub(super) grid_row: StyleId,
    pub(super) theme_card: StyleId,
    pub(super) theme_card_active: StyleId,
    pub(super) theme_swatches: [StyleId; 8],
    pub(super) compact_btn: StyleId,
    pub(super) compact_btn_active: StyleId,
    pub(super) quota_row: StyleId,
}

/// Registers clipped content pane, 2×4 theme grid cards, swatches, and compact selectors.
pub(super) fn register_content(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<ContentStyles, RegisterError> {
    let clip = OverflowAxes::all(Overflow::Clip);
    let main_col = clipped_box(
        setup,
        column(
            grow_min_zero(),
            grow_min_zero(),
            Edges::new(Px(12.0), Px(16.0), Px(12.0), Px(16.0)),
            AlignItems::Stretch,
        )
        .with_gap(Px(10.0))
        .with_overflow(clip),
        colors.popup,
        colors.text_body,
        12.5,
    )?;
    let section_card = card(
        setup,
        column(
            grow_min_zero(),
            Sizing::FitContent,
            Edges::new(Px(12.0), Px(14.0), Px(12.0), Px(14.0)),
            AlignItems::Stretch,
        )
        .with_gap(Px(10.0))
        .with_overflow(clip),
        colors.card,
        colors.text_body,
        Px(12.0),
        colors.popup_border,
        Px(10.0),
    )?;
    let (setting_row, setting_text_col, grid_col, grid_row, quota_row) =
        register_row_containers(setup, colors)?;
    let theme_card = compact_button_style(setup, colors, false, grow_min_zero(), 32.0, 8.0)?;
    let theme_card_active = compact_button_style(setup, colors, true, grow_min_zero(), 32.0, 8.0)?;
    let compact_btn = compact_button_style(setup, colors, false, grow_min_zero(), 26.0, 6.0)?;
    let compact_btn_active = compact_button_style(setup, colors, true, grow_min_zero(), 26.0, 6.0)?;
    let theme_swatches = register_theme_swatches(setup)?;
    Ok(ContentStyles {
        main_col,
        section_card,
        setting_row,
        setting_text_col,
        grid_col,
        grid_row,
        theme_card,
        theme_card_active,
        theme_swatches,
        compact_btn,
        compact_btn_active,
        quota_row,
    })
}

fn clipped_box(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: kpui::prelude::LayoutStyle,
    bg: Color,
    fg: Color,
    font_px: f32,
) -> Result<StyleId, RegisterError> {
    container(setup, layout, bg, fg, Px(font_px))
}

fn register_row_containers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let clip = OverflowAxes::all(Overflow::Clip);
    let setting_row = clipped_box(
        setup,
        row(
            grow_min_zero(),
            Sizing::FitContent,
            no_padding(),
            AlignItems::Center,
        )
        .with_justify_content(JustifyContent::SpaceBetween)
        .with_gap(Px(10.0))
        .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        12.0,
    )?;
    let setting_text_col = clipped_box(
        setup,
        column(
            grow_min_zero(),
            Sizing::FitContent,
            no_padding(),
            AlignItems::Stretch,
        )
        .with_gap(Px(2.0))
        .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        12.0,
    )?;
    let grid_col = clipped_box(
        setup,
        column(
            grow_min_zero(),
            Sizing::FitContent,
            no_padding(),
            AlignItems::Stretch,
        )
        .with_gap(Px(6.0))
        .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        12.0,
    )?;
    let grid_row = clipped_box(
        setup,
        row(
            grow_min_zero(),
            Sizing::FitContent,
            no_padding(),
            AlignItems::Center,
        )
        .with_gap(Px(6.0))
        .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        12.0,
    )?;
    let quota_row = clipped_box(
        setup,
        row(
            grow_min_zero(),
            fixed(22.0),
            no_padding(),
            AlignItems::Center,
        )
        .with_justify_content(JustifyContent::SpaceBetween)
        .with_gap(Px(8.0))
        .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_muted,
        12.0,
    )?;
    Ok((setting_row, setting_text_col, grid_col, grid_row, quota_row))
}

fn register_theme_swatches(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<[StyleId; 8], RegisterError> {
    let mut theme_swatches = [StyleId::DEFAULT; 8];
    for (idx, preset) in KodeThemeId::ALL.into_iter().enumerate() {
        let p = theme_colors_for_preset(preset);
        theme_swatches[idx] = card(
            setup,
            row(fixed(12.0), fixed(12.0), no_padding(), AlignItems::Center),
            p.card,
            p.text_body,
            Px(8.0),
            p.accent,
            Px(3.0),
        )?;
    }
    Ok(theme_swatches)
}

/// Builds a clipped flexible button style for theme cards, header actions, and compact bars.
pub(super) fn compact_button_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
    width: Sizing,
    height_px: f32,
    pad_x: f32,
) -> Result<StyleId, RegisterError> {
    let (bg, fg, border) = if active {
        (colors.accent_fill, Color::WHITE, colors.accent_fill)
    } else {
        (colors.input_bg, colors.text_body, colors.input_border)
    };
    let hover_bg = if active {
        colors.accent_hover
    } else {
        colors.active_row
    };
    let hover_border = if active {
        colors.accent_hover
    } else {
        colors.border_hover
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    width,
                    fixed(height_px),
                    Edges::new(Px(0.0), Px(pad_x), Px(0.0), Px(pad_x)),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::Center)
                .with_gap(Px(6.0))
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_foreground(ColorVal::literal(fg))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(6.0)))
                    .with_font_size(Px(11.5)),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(hover_bg))
                            .with_border_color(ColorVal::literal(hover_border)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new().with_background(ColorVal::literal(if active {
                            colors.accent_active
                        } else {
                            colors.active_surface
                        })),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}
