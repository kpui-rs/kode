// @author kongweiguang
#![deny(unsafe_code)]

//! The modal's fixed shell keeps titlebar, navigation, content, and footer independently sized.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, Px, Sizing, StyleEntry, StyleId, TransitionSpec,
    ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes, PaintOverride, PaintStyle};
use kpui::types::{Color, Corners, FontWeight, StateMask};

use super::super::super::tokens::{self, FONT_TITLE};
use super::super::super::{
    column, container, fixed, grow, grow_max, grow_min_zero, intern, no_padding, row,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Fixed heights shared by the Settings shell metrics exposed to emission.
pub(super) const TITLEBAR_HEIGHT_PX: f32 = 36.0;
pub(super) const FOOTER_HEIGHT_PX: f32 = 48.0;
pub(super) const BREADCRUMB_HEIGHT_PX: f32 = 40.0;

pub(super) struct FrameStyles {
    #[allow(
        dead_code,
        reason = "Assigned by the parent register helper after chrome setup"
    )]
    pub(super) dialog: StyleId,
    pub(super) right_pane: StyleId,
    pub(super) body: StyleId,
    pub(super) pane_divider: StyleId,
    pub(super) breadcrumb: StyleId,
    pub(super) breadcrumb_left: StyleId,
    pub(super) breadcrumb_page: StyleId,
    pub(super) history_btn: StyleId,
    pub(super) titlebar: StyleId,
    pub(super) title_group: StyleId,
    pub(super) title_text: StyleId,
    pub(super) title_close: StyleId,
    pub(super) footer: StyleId,
}

/// Registers the clamped dialog, titlebar, two-tone body, breadcrumb, and footer.
pub(super) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<FrameStyles, RegisterError> {
    let clip = OverflowAxes::all(Overflow::Clip);
    let font = tokens::font_scale().base();
    let dialog = register_dialog(setup, colors, font, clip)?;
    let mut chrome = register_chrome(setup, colors, font, clip)?;
    chrome.dialog = dialog;
    Ok(chrome)
}

/// Registers the titlebar, body, pane divider, breadcrumb, and footer groups.
fn register_chrome(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font: Px,
    clip: OverflowAxes,
) -> Result<FrameStyles, RegisterError> {
    let titlebar = hairline_row(
        setup,
        colors,
        Hairline {
            height: Sizing::Fixed(Px(TITLEBAR_HEIGHT_PX)),
            padding: Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(10.0)),
            justify: JustifyContent::SpaceBetween,
            background: colors.dock,
            border: Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)),
            font_size: FONT_TITLE,
        },
    )?;
    let title_group = container(
        setup,
        row(
            Sizing::FitContent,
            Sizing::FitContent,
            no_padding(),
            AlignItems::Center,
        )
        .with_gap(tokens::spacing().s6()),
        Color::TRANSPARENT,
        colors.text_muted,
        FONT_TITLE,
    )?;
    let title_text = text_style(setup, colors.text_muted, FONT_TITLE, FontWeight::NORMAL)?;
    let title_close = icon_button_style(setup, colors, 28.0, 26.0, FONT_TITLE)?;
    let body = container(
        setup,
        row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip),
        colors.card,
        colors.text_body,
        font,
    )?;
    let pane_divider = container(
        setup,
        row(
            fixed(1.0),
            grow_min_zero(),
            no_padding(),
            AlignItems::Stretch,
        ),
        colors.divider,
        colors.text_body,
        font,
    )?;
    let (right_pane, breadcrumb, breadcrumb_left, breadcrumb_page, history_btn) =
        register_breadcrumb_group(setup, colors, font, clip)?;
    let footer = hairline_row(
        setup,
        colors,
        Hairline {
            height: Sizing::Fixed(Px(FOOTER_HEIGHT_PX)),
            padding: Edges::new(Px(0.0), Px(12.0), Px(0.0), Px(12.0)),
            justify: JustifyContent::SpaceBetween,
            background: colors.dock,
            border: Edges::new(Px(1.0), Px(0.0), Px(0.0), Px(0.0)),
            font_size: font,
        },
    )?;
    Ok(FrameStyles {
        dialog: StyleId::DEFAULT,
        right_pane,
        body,
        pane_divider,
        breadcrumb,
        breadcrumb_left,
        breadcrumb_page,
        history_btn,
        titlebar,
        title_group,
        title_text,
        title_close,
        footer,
    })
}

/// Registers the right pane, breadcrumb header, and its history controls.
fn register_breadcrumb_group(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font: Px,
    clip: OverflowAxes,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let right_pane = container(
        setup,
        column(
            grow_min_zero(),
            grow_min_zero(),
            no_padding(),
            AlignItems::Stretch,
        )
        .with_overflow(clip),
        colors.card,
        colors.text_body,
        font,
    )?;
    let breadcrumb = hairline_row(
        setup,
        colors,
        Hairline {
            height: Sizing::Fixed(Px(BREADCRUMB_HEIGHT_PX)),
            padding: Edges::new(Px(0.0), Px(12.0), Px(0.0), Px(12.0)),
            justify: JustifyContent::SpaceBetween,
            background: colors.card,
            border: Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)),
            font_size: font,
        },
    )?;
    let breadcrumb_left = container(
        setup,
        row(
            Sizing::FitContent,
            Sizing::FitContent,
            no_padding(),
            AlignItems::Center,
        )
        .with_gap(tokens::spacing().s6()),
        Color::TRANSPARENT,
        colors.text_body,
        font,
    )?;
    let breadcrumb_page = text_style(setup, colors.text_body, font, FontWeight::BOLD)?;
    let history_btn = icon_button_style(setup, colors, 26.0, 24.0, font)?;
    Ok((
        right_pane,
        breadcrumb,
        breadcrumb_left,
        breadcrumb_page,
        history_btn,
    ))
}

/// Registers the viewport-clamped modal card with a clean 4px corner radius.
fn register_dialog(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font: Px,
    clip: OverflowAxes,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                column(
                    grow_max(960.0),
                    grow_max(640.0),
                    no_padding(),
                    AlignItems::Stretch,
                )
                .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.card))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_font_size(font)
                    .with_border_color(ColorVal::literal(colors.popup_border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(4.0)))
                    .with_elevation(kpui::style::Elevation::Modal),
            ),
    )
}

/// Registers one foreground-only text style with an explicit OpenType weight.
fn text_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    fg: Color,
    font_size: Px,
    weight: FontWeight,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::literal(fg))
                .with_font_size(font_size)
                .with_font_weight(weight),
        ),
    )
}

/// Registers a compact icon button with hover and active feedback for titlebar and history.
fn icon_button_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    width: f32,
    height: f32,
    font: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    fixed(width),
                    fixed(height),
                    no_padding(),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::Center)
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_corner_radii(Corners::all(tokens::radii().sm()))
                    .with_font_size(font),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_row))
                            .with_foreground(ColorVal::literal(colors.text_body)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_surface))
                            .with_foreground(ColorVal::literal(colors.text_body)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

/// Hairline spec for one full-width Settings chrome row.
struct Hairline {
    height: Sizing,
    padding: Edges<Px>,
    justify: JustifyContent,
    background: Color,
    border: Edges<Px>,
    font_size: Px,
}

/// Registers a full-width row with one thematic hairline border and clipping.
fn hairline_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    spec: Hairline,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(grow(), spec.height, spec.padding, AlignItems::Center)
                    .with_justify_content(spec.justify)
                    .with_gap(tokens::spacing().s6())
                    .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(spec.background))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.divider))
                    .with_border_widths(spec.border)
                    .with_font_size(spec.font_size),
            ),
    )
}