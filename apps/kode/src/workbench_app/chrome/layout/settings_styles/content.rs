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

use super::super::super::tokens::{
    self, CONTROL_GAP, FONT_STATUS, FONT_TITLE, MICRO_GAP, PANEL_INSET, TIGHT_GAP,
};
use super::super::super::{card, column, container, fixed, grow_min_zero, intern, no_padding, row};
use crate::theme::KodeThemeId;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::{ThemeColors, theme_colors_for_preset};

/// Multi-block mini IDE preview styles for one Settings theme swatch card.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ThemeSwatchStyles {
    pub(crate) frame: StyleId,
    pub(crate) rail_left: StyleId,
    pub(crate) pane: StyleId,
    pub(crate) accent: StyleId,
    pub(crate) rail_right: StyleId,
}

pub(super) struct ContentStyles {
    pub(super) main_col: StyleId,
    pub(super) section_card: StyleId,
    pub(super) setting_row: StyleId,
    pub(super) setting_row_highlighted: StyleId,
    pub(super) setting_text_col: StyleId,
    pub(super) setting_desc: StyleId,
    pub(super) grid_col: StyleId,
    pub(super) grid_row: StyleId,
    pub(super) theme_card: StyleId,
    pub(super) theme_card_active: StyleId,
    pub(super) theme_swatches: [ThemeSwatchStyles; 8],
    pub(super) compact_btn: StyleId,
    pub(super) compact_btn_active: StyleId,
    pub(super) quota_row: StyleId,
}

/// Registers content rows and theme cards scaled to `metrics` (`12..=16 px`).
pub(super) fn register_content_for_metrics(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<ContentStyles, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let clip = OverflowAxes::all(Overflow::Clip);
    let label_px = Px(f32::from(metrics.ui_font_px));
    // The main column is the clipped viewport; the emitted scroll content child owns padding.
    let main_col = clipped_box(
        setup,
        column(
            grow_min_zero(),
            grow_min_zero(),
            no_padding(),
            AlignItems::Stretch,
        )
        .with_overflow(OverflowAxes::all(Overflow::Clip)),
        colors.card,
        colors.text_body,
        FONT_TITLE,
    )?;
    let section_card = container(
        setup,
        column(
            grow_min_zero(),
            Sizing::FitContent,
            Edges::new(sp.s8(), Px(0.0), sp.s8(), Px(0.0)),
            AlignItems::Stretch,
        )
        .with_gap(PANEL_INSET)
        .with_overflow(clip),
        colors.card,
        colors.text_body,
        fs.sm(),
    )?;
    let (setting_row, setting_text_col, grid_col, grid_row, quota_row) =
        register_row_containers(setup, colors, metrics)?;
    let desc_px = if metrics.ui_font_px == 13 { fs.sm() } else { Px((f32::from(metrics.ui_font_px) - 1.0).max(10.0)) };
    let setting_desc = intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::literal(colors.text_dim))
                .with_font_size(desc_px)
                .with_white_space(kpui::types::WhiteSpace::Normal),
        ),
    )?;
    let setting_row_highlighted = highlighted_row_style(setup, colors)?;
    let theme_card = theme_card_style(setup, colors, false, metrics.settings_theme_card_height_px, label_px)?;
    let theme_card_active = theme_card_style(setup, colors, true, metrics.settings_theme_card_height_px, label_px)?;
    let compact_btn = compact_button_style(setup, colors, false, Sizing::FitContent, metrics.settings_segment_height_px, 12.0)?;
    let compact_btn_active =
        compact_button_style(setup, colors, true, Sizing::FitContent, metrics.settings_segment_height_px, 12.0)?;
    let theme_swatches = register_theme_swatches(setup)?;
    Ok(ContentStyles {
        main_col,
        section_card,
        setting_row,
        setting_row_highlighted,
        setting_text_col,
        setting_desc,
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
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    container(setup, layout, bg, fg, font_size)
}

/// Builds the accented row treatment used for settings that match the live search query.
fn highlighted_row_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow_min_zero(),
                    Sizing::FitContent,
                    Edges::new(sp.s6(), Px(0.0), sp.s6(), Px(0.0)),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::SpaceBetween)
                .with_gap(sp.s16())
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.active_surface))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.accent_fill))
                    .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(2.0)))
                    .with_corner_radii(Corners::all(tokens::radii().sm()))
                    .with_font_size(tokens::font_scale().sm()),
            ),
    )
}

fn register_row_containers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let clip = OverflowAxes::all(Overflow::Clip);
    let label_px = if metrics.ui_font_px == 13 { fs.sm() } else { Px(f32::from(metrics.ui_font_px)) };
    let setting_row = clipped_box(
        setup,
        row(
            grow_min_zero(),
            Sizing::FitContent,
            Edges::new(sp.s6(), Px(0.0), sp.s6(), Px(0.0)),
            AlignItems::Center,
        )
        .with_justify_content(JustifyContent::SpaceBetween)
        .with_gap(sp.s16())
        .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        label_px,
    )?;
    let setting_text_col = clipped_box(
        setup,
        column(
            grow_min_zero(),
            Sizing::FitContent,
            Edges::new(Px(0.0), sp.s16(), Px(0.0), Px(0.0)),
            AlignItems::Stretch,
        )
        .with_gap(TIGHT_GAP)
        .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        label_px,
    )?;
    let grid_col = clipped_box(
        setup,
        column(
            grow_min_zero(),
            Sizing::FitContent,
            no_padding(),
            AlignItems::Stretch,
        )
        .with_gap(sp.s6())
        .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        label_px,
    )?;
    let grid_row = clipped_box(
        setup,
        row(
            grow_min_zero(),
            Sizing::FitContent,
            no_padding(),
            AlignItems::Center,
        )
        .with_gap(sp.s6())
        .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        label_px,
    )?;
    let quota_row = clipped_box(
        setup,
        row(
            grow_min_zero(),
            fixed(metrics.settings_quota_row_height_px),
            no_padding(),
            AlignItems::Center,
        )
        .with_justify_content(JustifyContent::SpaceBetween)
        .with_gap(sp.s8())
        .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_muted,
        label_px,
    )?;
    Ok((setting_row, setting_text_col, grid_col, grid_row, quota_row))
}

/// Registers a compact column theme card housing the 34px 3-block mini IDE swatch and label.
fn theme_card_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
    height_px: f32,
    font_px: Px,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let border = if active {
        colors.accent_fill
    } else {
        colors.popup_border
    };
    let hover_border = if active {
        colors.accent_fill
    } else {
        colors.border_hover
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                column(
                    grow_min_zero(),
                    fixed(height_px),
                    Edges::new(Px(7.0), sp.s8(), Px(7.0), sp.s8()),
                    AlignItems::Stretch,
                )
                .with_justify_content(JustifyContent::SpaceBetween)
                .with_gap(Px(5.0))
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.dock))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(rad.md()))
                    .with_font_size(if (font_px.0 - 13.0).abs() < 0.01 { FONT_STATUS } else { font_px }),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_row))
                            .with_border_color(ColorVal::literal(hover_border)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_surface)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

fn register_theme_swatches(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<[ThemeSwatchStyles; 8], RegisterError> {
    let empty = ThemeSwatchStyles {
        frame: StyleId::DEFAULT,
        rail_left: StyleId::DEFAULT,
        pane: StyleId::DEFAULT,
        accent: StyleId::DEFAULT,
        rail_right: StyleId::DEFAULT,
    };
    let mut theme_swatches = [empty; 8];
    let sp = tokens::spacing();
    let clip = OverflowAxes::all(Overflow::Clip);
    for (idx, preset) in KodeThemeId::ALL.into_iter().enumerate() {
        let p = theme_colors_for_preset(preset);
        let frame = card(
            setup,
            row(
                grow_min_zero(),
                fixed(28.0),
                Edges::all(MICRO_GAP),
                AlignItems::Stretch,
            )
            .with_gap(MICRO_GAP)
            .with_overflow(clip),
            p.frame,
            p.text_body,
            sp.s8(),
            p.popup_border,
            CONTROL_GAP,
        )?;
        let rail_left = swatch_block(
            setup,
            Sizing::Percent(0.24),
            grow_min_zero(),
            no_padding(),
            p.card,
            3.0,
        )?;
        let pane = swatch_block(
            setup,
            grow_min_zero(),
            grow_min_zero(),
            Edges::new(CONTROL_GAP, CONTROL_GAP, Px(0.0), CONTROL_GAP),
            p.card,
            3.0,
        )?;
        let accent = swatch_block(
            setup,
            Sizing::Percent(0.44),
            fixed(4.0),
            no_padding(),
            p.accent,
            2.0,
        )?;
        let rail_right = swatch_block(
            setup,
            Sizing::Percent(0.14),
            grow_min_zero(),
            no_padding(),
            p.card,
            3.0,
        )?;
        theme_swatches[idx] = ThemeSwatchStyles {
            frame,
            rail_left,
            pane,
            accent,
            rail_right,
        };
    }
    Ok(theme_swatches)
}

fn swatch_block(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    width: Sizing,
    height: Sizing,
    pad: Edges,
    bg: Color,
    radius: f32,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(column(width, height, pad, AlignItems::Start))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_corner_radii(Corners::all(Px(radius))),
            ),
    )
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
                .with_gap(tokens::spacing().s6())
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_foreground(ColorVal::literal(fg))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(tokens::radii().md()))
                    .with_font_size(FONT_STATUS),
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
