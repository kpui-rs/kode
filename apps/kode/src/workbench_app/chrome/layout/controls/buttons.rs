// @author kongweiguang

//! Interactive button, icon-button, window-control, and menu-item styles with smooth transitions.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, CursorIcon, Edges, LayoutStyle, Px, Sizing, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::AlignItems;
use kpui::style::JustifyContent;
use kpui::types::{Color, Corners, StateMask, WindowControlArea};

use super::super::super::tokens::{self, CONTROL_GAP, FONT_BADGE, PANEL_INSET};
use super::super::super::{card, fixed, grow, no_padding, row};
use super::super::BUTTON_WIDTH_TIERS;
use super::super::spec::{
    hover_active, interactive, ov_bg_border, ov_bg_fg, pad_lr, paint_box, paint_card,
};
use crate::workbench_app::geometry::WIN_BTN;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Caption controls are 40x40 to align the Close glyph center with the 40px right stripe.
const CAPTION_BUTTON_WIDTH_PX: f32 = WIN_BTN;
const CAPTION_BUTTON_HEIGHT_PX: f32 = crate::theme::metrics::TOP_BAR;

pub(super) struct RegisteredButtons {
    pub(super) button: StyleId,
    pub(super) icon_button: StyleId,
    pub(super) icon_button_active: StyleId,
    pub(super) header_icon_button: StyleId,
    pub(super) window_button_min: StyleId,
    pub(super) window_button_max: StyleId,
    pub(super) window_close_button: StyleId,
    pub(super) menu_item: StyleId,
    pub(super) menu_item_active: StyleId,
    pub(super) badge: StyleId,
}

use kpui::prelude::StyleId;

/// Registers secondary, icon, window, menu, and badge controls.
pub(super) fn register_buttons(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<RegisteredButtons, RegisterError> {
    let sp = tokens::spacing();
    let button = pill(
        setup,
        row(Sizing::FitContent, fixed(27.0), pad_lr(sp.s12().0, sp.s16().0), AlignItems::Center),
        colors,
        false,
    )?;
    let icon_button = hover_icon(setup, 26.0, 6.0, 13.0, colors, Color::TRANSPARENT, colors.text_muted)?;
    let icon_button_active = hover_icon(setup, 26.0, 6.0, 13.0, colors, colors.active_surface, colors.text_body)?;
    let header_icon_button = hover_icon(setup, 22.0, 5.0, 12.0, colors, Color::TRANSPARENT, colors.text_muted)?;
    let window_button_min = caption_btn(setup, WindowControlArea::Minimize, colors, false)?;
    let window_button_max = caption_btn(setup, WindowControlArea::Maximize, colors, false)?;
    let window_close_button = caption_btn(setup, WindowControlArea::Close, colors, true)?;
    let menu_item = menu_item_style(setup, colors, false)?;
    let menu_item_active = menu_item_style(setup, colors, true)?;
    let badge = card(
        setup,
        row(fixed(22.0), fixed(18.0), no_padding(), AlignItems::Center)
            .with_justify_content(JustifyContent::Center),
        colors.accent_fill,
        Color::WHITE,
        FONT_BADGE,
        colors.accent_fill,
        CONTROL_GAP,
    )?;
    Ok(RegisteredButtons {
        button,
        icon_button,
        icon_button_active,
        header_icon_button,
        window_button_min,
        window_button_max,
        window_close_button,
        menu_item,
        menu_item_active,
        badge,
    })
}

/// Registers fixed-width pill tiers so CJK button labels never clip on DirectWrite advances.
pub(super) fn register_button_tiers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<([StyleId; 6], [StyleId; 6]), RegisterError> {
    let px = tokens::spacing().s12().0;
    let mut secondary = [StyleId::DEFAULT; 6];
    let mut primary = [StyleId::DEFAULT; 6];
    for (index, width) in BUTTON_WIDTH_TIERS.iter().enumerate() {
        let layout = row(fixed(*width), fixed(27.0), pad_lr(px, px), AlignItems::Center)
            .with_justify_content(JustifyContent::Center);
        secondary[index] = pill(setup, layout, colors, false)?;
        primary[index] = pill(setup, layout, colors, true)?;
    }
    Ok((secondary, primary))
}

/// Builds a secondary bordered or primary accent pill button with hover and press feedback.
fn pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    colors: ThemeColors,
    primary: bool,
) -> Result<StyleId, RegisterError> {
    let (bg, fg, border, h_bg, h_border, a_bg, a_border) = if primary {
        (
            colors.accent_fill,
            Color::WHITE,
            colors.accent_fill,
            colors.accent_hover,
            colors.accent_hover,
            colors.accent_active,
            colors.accent_active,
        )
    } else {
        (
            Color::TRANSPARENT,
            colors.text_body,
            colors.input_border,
            colors.hover_row,
            colors.border_hover,
            colors.active_surface,
            colors.border_hover,
        )
    };
    let paint = paint_card(
        bg,
        fg,
        border,
        Edges::all(Px(1.0)),
        tokens::radii().md(),
        tokens::font_scale().sm(),
    );
    let variants = hover_active(ov_bg_border(h_bg, h_border), Some(ov_bg_border(a_bg, a_border)));
    interactive(setup, layout, paint, variants, CursorIcon::Pointer, Some(TransitionSpec::fast()))
}

/// Builds a popup menu row with crisp hover feedback and optional solid accent selection fill.
fn menu_item_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let (base_bg, base_fg, hover_bg, hover_fg, active_bg) = if active {
        (colors.accent_fill, Color::WHITE, colors.accent_hover, Color::WHITE, colors.accent_active)
    } else {
        (Color::TRANSPARENT, colors.text_body, colors.active_row, colors.text_body, colors.accent_soft)
    };
    let layout = row(grow(), fixed(28.0), pad_lr(PANEL_INSET.0, PANEL_INSET.0), AlignItems::Center)
        .with_gap(tokens::spacing().s8());
    let paint = paint_box(base_bg, base_fg, tokens::font_scale().sm())
        .with_corner_radii(Corners::all(tokens::radii().md()));
    let variants = hover_active(ov_bg_fg(hover_bg, hover_fg), Some(ov_bg_fg(active_bg, hover_fg)))
        .with_rule(StateMask::FOCUS_VISIBLE, ov_bg_fg(hover_bg, hover_fg))
        .with_rule(StateMask::DISABLED, kpui::prelude::PaintOverride::new().with_opacity(0.45));
    interactive(setup, layout, paint, variants, CursorIcon::Pointer, Some(TransitionSpec::micro()))
}

/// Builds a square icon button style with optional resting active pill fill and hover feedback.
fn hover_icon(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    side: f32,
    radius: f32,
    font_size: f32,
    colors: ThemeColors,
    base_bg: Color,
    base_fg: Color,
) -> Result<StyleId, RegisterError> {
    let layout = row(fixed(side), fixed(side), no_padding(), AlignItems::Center)
        .with_justify_content(JustifyContent::Center);
    let paint = paint_box(base_bg, base_fg, Px(font_size)).with_corner_radii(Corners::all(Px(radius)));
    let variants = VariantSet::new()
        .with_rule(StateMask::HOVER, ov_bg_fg(colors.active_row, colors.text_body))
        .with_rule(StateMask::ACTIVE, ov_bg_fg(colors.active_surface, colors.text_body))
        .with_rule(StateMask::FOCUS_VISIBLE, ov_bg_fg(colors.active_surface, colors.text_body));
    interactive(setup, layout, paint, variants, CursorIcon::Pointer, Some(TransitionSpec::fast()))
}

/// Builds a crisp caption control style declaring its native `WindowControlArea`.
fn caption_btn(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    control_area: WindowControlArea,
    colors: ThemeColors,
    is_close: bool,
) -> Result<StyleId, RegisterError> {
    let layout = row(fixed(CAPTION_BUTTON_WIDTH_PX), fixed(CAPTION_BUTTON_HEIGHT_PX), no_padding(), AlignItems::Center)
        .with_justify_content(JustifyContent::Center)
        .with_window_control_area(control_area);
    let paint = paint_box(Color::TRANSPARENT, colors.text_muted, tokens::font_scale().base())
        .with_corner_radii(Corners::all(Px(0.0)));
    let variants = if is_close {
        hover_active(
            ov_bg_fg(colors.close_hover, Color::WHITE),
            Some(ov_bg_fg(colors.close_hover, Color::WHITE)),
        )
        .with_rule(StateMask::FOCUS_VISIBLE, ov_bg_fg(colors.active_surface, colors.text_body))
    } else {
        hover_active(
            ov_bg_fg(colors.active_row, colors.text_body),
            Some(ov_bg_fg(colors.active_surface, colors.text_body)),
        )
        .with_rule(StateMask::FOCUS_VISIBLE, ov_bg_fg(colors.active_row, colors.text_body))
    };
    interactive(setup, layout, paint, variants, CursorIcon::Pointer, Some(TransitionSpec::micro()))
}
