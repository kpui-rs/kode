// @author kongweiguang

//! Modal, Settings, popup-anchor, overlay dialog, and button style registration.

mod buttons;

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, DisplayMode, Edges, LayoutStyle, PaintStyle, Px, Sizing,
    StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, Elevation, JustifyContent};
use kpui::types::{Color, Corners, StateMask};

use super::super::tokens::{self, DIALOG_MAX_H, MENU_MAX_W, MENU_MIN_W, TIGHT_GAP};
use super::super::{
    centered, column, container, fixed, grow, grow_max, grow_min_zero, no_padding, padding, row,
};
use super::ControlStyles;
use super::spec::{
    clip_all, elevated, hover_active, interactive, ov_bg_fg, pad_vh, paint_box, paint_card,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Maximum width for the unified Quick Open / Command Palette modal card.
const QUICK_OPEN_DIALOG_MAX_W: f32 = 640.0;
/// Maximum width for wide confirmation and preview modal dialogs such as Unstash Changes.
const WIDE_DIALOG_MAX_W: f32 = 560.0;

/// Registers Settings, overlay dialogs, popup anchors, and button styles.
#[allow(clippy::too_many_lines, reason = "Flat table registering all control style handles")]
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<ControlStyles, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let clip = clip_all();
    let scrim = container(
        setup,
        centered(column(grow(), grow(), padding(sp.s12().0), AlignItems::Center)),
        kpui::kit::with_alpha(Color::BLACK, 120.0 / 255.0),
        colors.text_body,
        fs.base(),
    )?;
    let dialog = register_dialog_card(setup, colors, 420.0)?;
    let wide_dialog = register_dialog_card(setup, colors, WIDE_DIALOG_MAX_W)?;
    let quick_open_dialog = register_dialog_card(setup, colors, QUICK_OPEN_DIALOG_MAX_W)?;
    let menu = elevated(
        setup,
        column(Sizing::MinMax { min: MENU_MIN_W, max: MENU_MAX_W }, Sizing::FitContent, padding(sp.s6().0), AlignItems::Stretch).with_gap(TIGHT_GAP),
        colors.popup,
        colors.text_body,
        colors.popup_border,
        rad.lg(),
        fs.sm(),
        Elevation::Medium,
    )?;
    let settings_card = elevated(
        setup,
        column(grow_max(800.0), grow_max(560.0), no_padding(), AlignItems::Stretch).with_overflow(clip),
        colors.popup,
        colors.text_body,
        colors.popup_border,
        rad.xl(),
        fs.base(),
        Elevation::Modal,
    )?;
    let settings_body = container(
        setup,
        row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip),
        colors.popup,
        colors.text_body,
        fs.base(),
    )?;
    let toast_card = register_toast_card(setup, colors)?;
    let anchors = register_popup_anchors(setup, colors)?;
    let btns = buttons::register_buttons(setup, colors)?;
    let (button_tiers, button_primary_tiers) = buttons::register_button_tiers(setup, colors)?;
    let menu_separator = container(
        setup,
        row(grow_min_zero(), fixed(1.0), no_padding(), AlignItems::Center),
        colors.divider,
        colors.text_body,
        fs.sm(),
    )?;
    let project_row = interactive(
        setup,
        row(grow_min_zero(), Sizing::FitContent, pad_vh(6.0, 8.0), AlignItems::Center).with_gap(Px(10.0)),
        paint_box(Color::TRANSPARENT, colors.text_body, fs.sm()).with_corner_radii(Corners::all(rad.md())),
        hover_active(
            ov_bg_fg(colors.active_row, colors.text_body),
            Some(ov_bg_fg(colors.active_surface, colors.text_body)),
        ),
        CursorIcon::Pointer,
        Some(TransitionSpec::fast()),
    )?;
    let project_text = container(
        setup,
        column(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Stretch).with_gap(Px(2.0)),
        Color::TRANSPARENT,
        colors.text_body,
        fs.sm(),
    )?;
    Ok(ControlStyles {
        scrim,
        popup_scrim: anchors.0,
        popup_anchor_menu: anchors.1,
        popup_anchor_project: anchors.2,
        popup_anchor_branch: anchors.3,
        popup_anchor_explorer: anchors.4,
        popup_anchor_tab_overflow: anchors.5,
        popup_anchor_stripe_left: anchors.6,
        popup_anchor_stripe_right: anchors.7,
        toast_card,
        settings_card,
        settings_body,
        dialog,
        wide_dialog,
        quick_open_dialog,
        menu,
        button: btns.button,
        button_tiers,
        button_primary_tiers,
        icon_button: btns.icon_button,
        icon_button_active: btns.icon_button_active,
        header_icon_button: btns.header_icon_button,
        window_button_min: btns.window_button_min,
        window_button_max: btns.window_button_max,
        window_close_button: btns.window_close_button,
        menu_item: btns.menu_item,
        menu_item_active: btns.menu_item_active,
        menu_separator,
        project_row,
        project_text,
        badge: btns.badge,
    })
}

/// Registers eight paired background and foreground styles before any project row is emitted.
pub(crate) fn register_project_badges(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<[super::ProjectBadgeStyles; 8], RegisterError> {
    let mut styles = [super::ProjectBadgeStyles {
        container: StyleId::DEFAULT,
        text: StyleId::DEFAULT,
    }; 8];
    for (index, (background, foreground)) in colors.project_badges.into_iter().enumerate() {
        let badge_box = setup
            .intern_style(
                StyleEntry::new()
                    .with_layout(
                        row(fixed(20.0), fixed(20.0), no_padding(), AlignItems::Center)
                            .with_justify_content(JustifyContent::Center),
                    )
                    .with_paint(
                        PaintStyle::new()
                            .with_background(ColorVal::literal(background))
                            .with_corner_radii(Corners::all(Px(4.0))),
                    ),
            )
            .map_err(|_| RegisterError::RegistryFull)?;
        let badge_text = setup
            .intern_style(
                StyleEntry::new().with_paint(
                    PaintStyle::new()
                        .with_foreground(ColorVal::literal(foreground))
                        .with_font_size(Px(10.0)),
                ),
            )
            .map_err(|_| RegisterError::RegistryFull)?;
        styles[index] = super::ProjectBadgeStyles { container: badge_box, text: badge_text };
    }
    Ok(styles)
}

/// Registers a clamped modal dialog card with the specified maximum width in logical pixels.
fn register_dialog_card(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    max_width_px: f32,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    elevated(
        setup,
        column(grow_max(max_width_px), Sizing::MinMax { min: Px(0.0), max: DIALOG_MAX_H }, padding(18.0), AlignItems::Stretch)
            .with_gap(sp.s12())
            .with_overflow(clip_all()),
        colors.popup,
        colors.text_body,
        colors.popup_border,
        tokens::radii().xl(),
        tokens::font_scale().base(),
        Elevation::Modal,
    )
}

/// Registers the elevated Toast card surface with subtle hover border feedback and clipping.
fn register_toast_card(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let layout = row(grow_min_zero(), Sizing::FitContent, pad_vh(10.0, 12.0), AlignItems::Start)
        .with_gap(Px(8.0))
        .with_overflow(clip_all());
    let paint = paint_card(
        colors.popup,
        colors.text_body,
        colors.popup_border,
        Edges::all(Px(1.0)),
        tokens::radii().lg(),
        tokens::font_scale().sm(),
    )
    .with_elevation(Elevation::Medium);
    let hover = kpui::prelude::PaintOverride::new().with_border_color(ColorVal::literal(
        kpui::kit::mix(colors.popup_border, colors.text_muted, 0.35),
    ));
    interactive(
        setup,
        layout,
        paint,
        VariantSet::new().with_rule(StateMask::HOVER, hover),
        CursorIcon::Pointer,
        Some(TransitionSpec::fast()),
    )
}

type AnchorStyles = (StyleId, StyleId, StyleId, StyleId, StyleId, StyleId, StyleId, StyleId);

/// Registers the transparent top-left scrim and quantized anchor styles for menus.
fn register_popup_anchors(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<AnchorStyles, RegisterError> {
    let fs = tokens::font_scale();
    let branch_min = Px(tokens::BRANCH_PICKER_MIN_WIDTH_PX.max(300.0));
    let branch_max = Px(tokens::BRANCH_PICKER_MAX_WIDTH_PX.min(360.0));
    let left_edge = crate::theme::metrics::STRIPE_W + 4.0;
    let popup_scrim = container(
        setup,
        LayoutStyle::new()
            .with_display(DisplayMode::Stack)
            .with_width(grow())
            .with_height(grow())
            .with_padding(no_padding())
            .with_align_items(AlignItems::Start)
            .with_justify_content(JustifyContent::Start),
        Color::TRANSPARENT,
        colors.text_body,
        fs.base(),
    )?;
    let right_wrap = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, top, right| {
        container(
            setup,
            column(grow(), grow(), Edges::new(Px(top), Px(right), Px(0.0), Px(0.0)), AlignItems::End)
                .with_justify_content(JustifyContent::Start),
            Color::TRANSPARENT,
            colors.text_body,
            fs.base(),
        )
    };
    Ok((
        popup_scrim,
        anchored_menu_card(setup, colors, left_edge, 42.0, MENU_MIN_W, MENU_MAX_W)?,
        anchored_menu_card(setup, colors, left_edge, 42.0, Px(320.0), Px(360.0))?,
        anchored_menu_card(setup, colors, 126.0, 42.0, branch_min, branch_max)?,
        anchored_menu_card(setup, colors, 220.0, 74.0, MENU_MIN_W, MENU_MAX_W)?,
        right_wrap(setup, 76.0, 48.0)?,
        anchored_menu_card(setup, colors, 42.0, 42.0, MENU_MIN_W, MENU_MAX_W)?,
        right_wrap(setup, 42.0, 42.0)?,
    ))
}

/// Builds a popup card offset from the top-left corner via `DisplayMode::Stack` margins.
fn anchored_menu_card(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    left_px: f32,
    top_px: f32,
    min_width: Px,
    max_width: Px,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    elevated(
        setup,
        column(Sizing::MinMax { min: min_width, max: max_width }, Sizing::FitContent, padding(sp.s6().0), AlignItems::Stretch)
            .with_gap(TIGHT_GAP)
            .with_margin(Edges::new(Px(top_px), Px(0.0), Px(0.0), Px(left_px)))
            .with_overflow(clip_all()),
        colors.popup,
        colors.text_body,
        colors.popup_border,
        tokens::radii().lg(),
        tokens::font_scale().sm(),
        Elevation::Medium,
    )
}
