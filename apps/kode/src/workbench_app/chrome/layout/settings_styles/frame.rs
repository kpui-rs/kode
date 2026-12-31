// @author kongweiguang
#![deny(unsafe_code)]

//! Settings modal shell (titlebar, breadcrumb, footer) and scrollable viewport/scrollbar styles.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, ColorVal, PaintStyle, Px, Sizing, StyleEntry, StyleId, TransitionSpec, ValueState};
use kpui::style::{AlignItems, Elevation, JustifyContent};
use kpui::types::{Color, Corners, FontWeight, WhiteSpace};

use super::super::super::tokens::{self, FONT_TITLE, PANEL_INSET};
use super::super::super::{column, container, fixed, grow, grow_max, grow_min_zero, intern, no_padding, row};
use super::super::spec::{
    bordered, bottom_line, clip_all, edges, elevated, icon_btn, ov_bg_fg, pad_lr, text_role,
    top_line,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Fixed heights shared by the Settings shell metrics exposed to emission.
pub(super) const TITLEBAR_HEIGHT_PX: f32 = 36.0;
pub(super) const FOOTER_HEIGHT_PX: f32 = 48.0;
pub(super) const BREADCRUMB_HEIGHT_PX: f32 = 40.0;
/// Slim Settings overlay scrollbar width shared with emission.
const SCROLLBAR_TRACK_W_PX: f32 = 6.0;

pub(super) struct FrameStyles {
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
    pub(super) scroll_content: StyleId,
    pub(super) scroll_track: StyleId,
    pub(super) scroll_thumb: StyleId,
    pub(super) sidebar_tree_viewport: StyleId,
    pub(super) scroll_row: StyleId,
}

/// Registers the clamped dialog, titlebar, two-tone body, breadcrumb, footer, and scrollbar.
pub(super) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<FrameStyles, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let font = fs.base();
    let clip = clip_all();
    let dialog = elevated(
        setup,
        column(grow_max(960.0), grow_max(640.0), no_padding(), AlignItems::Stretch).with_overflow(clip),
        colors.card, colors.text_body, colors.popup_border, Px(4.0), font, Elevation::Modal,
    )?;
    let hairline = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, h, pad, bg, b, fs| {
        bordered(
            setup,
            row(grow(), fixed(h), pad, AlignItems::Center).with_justify_content(JustifyContent::SpaceBetween).with_gap(sp.s6()).with_overflow(clip),
            bg, colors.text_body, colors.divider, b, Px(0.0), fs,
        )
    };
    let titlebar = hairline(setup, TITLEBAR_HEIGHT_PX, pad_lr(10.0, 6.0), colors.dock, bottom_line(1.0), FONT_TITLE)?;
    let title_group = container(setup, row(Sizing::FitContent, Sizing::FitContent, no_padding(), AlignItems::Center).with_gap(sp.s6()), Color::TRANSPARENT, colors.text_muted, FONT_TITLE)?;
    let title_text = text_role(setup, colors.text_muted, FONT_TITLE, FontWeight::NORMAL, WhiteSpace::NoWrap, false)?;
    let title_close = icon_btn(
        setup, 28.0, 26.0, rad.sm(), FONT_TITLE, Color::TRANSPARENT, colors.text_muted,
        ov_bg_fg(colors.active_row, colors.text_body), Some(ov_bg_fg(colors.active_surface, colors.text_body)),
        TransitionSpec::fast(),
    )?;
    let body = container(setup, row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), colors.card, colors.text_body, font)?;
    let pane_divider = container(setup, row(fixed(1.0), grow_min_zero(), no_padding(), AlignItems::Stretch), colors.divider, colors.text_body, font)?;
    let right_pane = container(setup, column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), colors.card, colors.text_body, font)?;
    let breadcrumb = hairline(setup, BREADCRUMB_HEIGHT_PX, pad_lr(12.0, 12.0), colors.card, bottom_line(1.0), font)?;
    let breadcrumb_left = container(setup, row(Sizing::FitContent, Sizing::FitContent, no_padding(), AlignItems::Center).with_gap(sp.s6()), Color::TRANSPARENT, colors.text_body, font)?;
    let breadcrumb_page = text_role(setup, colors.text_body, font, FontWeight::BOLD, WhiteSpace::NoWrap, false)?;
    let history_btn = icon_btn(
        setup, 26.0, 24.0, rad.sm(), font, Color::TRANSPARENT, colors.text_muted,
        ov_bg_fg(colors.active_row, colors.text_body), Some(ov_bg_fg(colors.active_surface, colors.text_body)),
        TransitionSpec::fast(),
    )?;
    let footer = hairline(setup, FOOTER_HEIGHT_PX, pad_lr(12.0, 12.0), colors.dock, top_line(1.0), font)?;

    // Scrollable body viewport and slim proportional overlay scrollbar.
    let scroll_content = container(
        setup,
        column(grow_min_zero(), Sizing::FitContent, edges(sp.s12().0, sp.s16().0, sp.s12().0, sp.s16().0), AlignItems::Stretch)
            .with_gap(PANEL_INSET).with_overflow(clip),
        Color::TRANSPARENT, colors.text_body, fs.sm(),
    )?;
    let viewport = |gap: f32| {
        row(Sizing::Percent(1.0), grow_min_zero(), no_padding(), AlignItems::Stretch).with_gap(Px(gap)).with_overflow(clip)
    };
    let sidebar_tree_viewport = container(setup, viewport(2.0), Color::TRANSPARENT, colors.text_body, fs.sm())?;
    let scroll_row = container(setup, viewport(0.0), Color::TRANSPARENT, colors.text_body, fs.sm())?;
    let scroll_track = intern(
        setup,
        StyleEntry::new()
            .with_layout(column(fixed(SCROLLBAR_TRACK_W_PX), Sizing::Percent(1.0), no_padding(), AlignItems::Stretch).with_overflow(clip))
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT))),
    )?;
    let scroll_thumb = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(fixed(SCROLLBAR_TRACK_W_PX), fixed(1.0), no_padding(), AlignItems::Stretch).with_overflow(clip))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(kpui::kit::with_alpha(colors.text_muted, 150.0 / 255.0)))
                    .with_corner_radii(Corners::all(rad.pill())),
            ),
    )?;
    Ok(FrameStyles {
        dialog, right_pane, body, pane_divider, breadcrumb, breadcrumb_left, breadcrumb_page,
        history_btn, titlebar, title_group, title_text, title_close, footer,
        scroll_content, scroll_track, scroll_thumb, sidebar_tree_viewport, scroll_row,
    })
}
