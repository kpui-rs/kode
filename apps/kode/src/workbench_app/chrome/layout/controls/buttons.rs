// @author kongweiguang

//! Interactive button, icon-button, window-control, and menu-item styles with smooth transitions.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, Px, Sizing, StyleEntry, StyleId, TransitionSpec,
    ValueState,
};
use kpui::style::{AlignItems, JustifyContent, PaintOverride, PaintStyle, VariantSet};
use kpui::types::{Color, Corners, StateMask, WindowControlArea};

use super::super::super::tokens::{self, CONTROL_GAP, FONT_BADGE, PANEL_INSET};
use super::super::super::{card, fixed, grow, intern, no_padding, row};
use super::super::BUTTON_WIDTH_TIERS;
use crate::workbench_app::geometry::WIN_BTN;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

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

type StyleTuple4 = (StyleId, StyleId, StyleId, StyleId);
type StyleTuple6 = (StyleId, StyleId, StyleId, StyleId, StyleId, StyleId);

/// Registers secondary, icon, window (28x28 rounded, theme close hover), menu, and badge controls.
pub(super) fn register_buttons(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<RegisteredButtons, RegisterError> {
    let (button, icon_button, icon_button_active, header_icon_button) =
        register_action_buttons(setup, colors)?;
    let (
        window_button_min,
        window_button_max,
        window_close_button,
        menu_item,
        menu_item_active,
        badge,
    ) = register_chrome_buttons(setup, colors)?;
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

/// Registers standard text buttons and compact icon buttons with hover and press feedback.
fn register_action_buttons(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple4, RegisterError> {
    let sp = tokens::spacing();
    Ok((
        secondary_pill(
            setup,
            row(
                Sizing::FitContent,
                fixed(27.0),
                Edges::new(Px(0.0), sp.s16(), Px(0.0), sp.s12()),
                AlignItems::Center,
            ),
            colors,
        )?,
        hover_icon_style(setup, 26.0, 6.0, 13.0, colors, Color::TRANSPARENT, colors.text_muted)?,
        hover_icon_style(setup, 26.0, 6.0, 13.0, colors, colors.active_surface, colors.text_body)?,
        hover_icon_style(setup, 22.0, 5.0, 12.0, colors, Color::TRANSPARENT, colors.text_muted)?,
    ))
}

/// Registers fixed-width pill tiers so CJK button labels never clip on DirectWrite advances.
pub(super) fn register_button_tiers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<([StyleId; 6], [StyleId; 6]), RegisterError> {
    let sp = tokens::spacing();
    let mut secondary = [StyleId::DEFAULT; 6];
    let mut primary = [StyleId::DEFAULT; 6];
    for (index, width) in BUTTON_WIDTH_TIERS.iter().enumerate() {
        let layout = row(
            fixed(*width),
            fixed(27.0),
            Edges::new(Px(0.0), sp.s12(), Px(0.0), sp.s12()),
            AlignItems::Center,
        )
        .with_justify_content(JustifyContent::Center);
        secondary[index] = secondary_pill(setup, layout, colors)?;
        primary[index] = primary_pill(setup, layout, colors)?;
    }
    Ok((secondary, primary))
}

/// Builds a secondary bordered pill button with smooth hover fill and press feedback.
fn secondary_pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: kpui::prelude::LayoutStyle,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    intern(
        setup,
        StyleEntry::new()
            .with_layout(layout)
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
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
                            .with_background(ColorVal::literal(colors.hover_row))
                            .with_border_color(ColorVal::literal(colors.border_hover)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_surface))
                            .with_border_color(ColorVal::literal(colors.border_hover)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

/// Builds a primary accent pill button with lifted hover and deeper press feedback.
fn primary_pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: kpui::prelude::LayoutStyle,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    intern(
        setup,
        StyleEntry::new()
            .with_layout(layout)
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.accent_fill))
                    .with_foreground(ColorVal::literal(Color::WHITE))
                    .with_border_color(ColorVal::literal(colors.accent_fill))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(rad.md()))
                    .with_font_size(fs.sm()),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.accent_hover))
                            .with_border_color(ColorVal::literal(colors.accent_hover)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.accent_active))
                            .with_border_color(ColorVal::literal(colors.accent_active)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

/// Caption controls are 40x40 to align the Close glyph center with the 40px right stripe.
const CAPTION_BUTTON_WIDTH_PX: f32 = WIN_BTN;
const CAPTION_BUTTON_HEIGHT_PX: f32 = crate::theme::metrics::TOP_BAR;

/// Registers 40x40 caption window controls declaring `WindowControlArea`, popup rows, and badge.
fn register_chrome_buttons(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple6, RegisterError> {
    let close_variants = VariantSet::new()
        .with_rule(
            StateMask::HOVER,
            PaintOverride::new()
                .with_background(ColorVal::literal(colors.close_hover))
                .with_foreground(ColorVal::literal(Color::WHITE)),
        )
        .with_rule(
            StateMask::ACTIVE,
            PaintOverride::new()
                .with_background(ColorVal::literal(colors.close_hover))
                .with_foreground(ColorVal::literal(Color::WHITE)),
        )
        .with_rule(
            StateMask::FOCUS_VISIBLE,
            PaintOverride::new()
                .with_background(ColorVal::literal(colors.active_surface))
                .with_foreground(ColorVal::literal(colors.text_body)),
        );
    Ok((
        hover_box_style(
            setup,
            CAPTION_BUTTON_WIDTH_PX,
            CAPTION_BUTTON_HEIGHT_PX,
            WindowControlArea::Minimize,
            colors,
        )?,
        hover_box_style(
            setup,
            CAPTION_BUTTON_WIDTH_PX,
            CAPTION_BUTTON_HEIGHT_PX,
            WindowControlArea::Maximize,
            colors,
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(
                        fixed(CAPTION_BUTTON_WIDTH_PX),
                        fixed(CAPTION_BUTTON_HEIGHT_PX),
                        no_padding(),
                        AlignItems::Center,
                    )
                    .with_justify_content(JustifyContent::Center)
                    .with_window_control_area(WindowControlArea::Close),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::literal(colors.text_muted))
                        .with_corner_radii(Corners::all(Px(0.0)))
                        .with_font_size(tokens::font_scale().base()),
                )
                .with_variants(close_variants)
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::micro()),
        )?,
        menu_item_style(setup, colors, false)?,
        menu_item_style(setup, colors, true)?,
        card(
            setup,
            row(fixed(22.0), fixed(18.0), no_padding(), AlignItems::Center)
                .with_justify_content(JustifyContent::Center),
            colors.accent_fill,
            Color::WHITE,
            FONT_BADGE,
            colors.accent_fill,
            CONTROL_GAP,
        )?,
    ))
}

/// Builds a popup menu row with crisp hover feedback and optional solid accent selection fill.
fn menu_item_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let (base_bg, base_fg, hover_bg, hover_fg, active_bg) = if active {
        (
            colors.accent_fill,
            Color::WHITE,
            colors.accent_hover,
            Color::WHITE,
            colors.accent_active,
        )
    } else {
        (
            Color::TRANSPARENT,
            colors.text_body,
            colors.active_row,
            colors.text_body,
            colors.accent_soft,
        )
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow(),
                    fixed(28.0),
                    Edges::new(Px(0.0), PANEL_INSET, Px(0.0), PANEL_INSET),
                    AlignItems::Center,
                )
                .with_gap(sp.s8()),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(base_bg))
                    .with_foreground(ColorVal::literal(base_fg))
                    .with_corner_radii(Corners::all(rad.md()))
                    .with_font_size(fs.sm()),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(hover_bg))
                            .with_foreground(ColorVal::literal(hover_fg)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(active_bg))
                            .with_foreground(ColorVal::literal(hover_fg)),
                    )
                    .with_rule(
                        StateMask::FOCUS_VISIBLE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(hover_bg))
                            .with_foreground(ColorVal::literal(hover_fg)),
                    )
                    .with_rule(StateMask::DISABLED, PaintOverride::new().with_opacity(0.45)),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::micro()),
    )
}

/// Builds a square icon button style with optional resting active pill fill and hover feedback.
fn hover_icon_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    side: f32,
    radius: f32,
    font_size: f32,
    colors: ThemeColors,
    base_bg: Color,
    base_fg: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(fixed(side), fixed(side), no_padding(), AlignItems::Center)
                    .with_justify_content(JustifyContent::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(base_bg))
                    .with_foreground(ColorVal::literal(base_fg))
                    .with_corner_radii(Corners::all(Px(radius)))
                    .with_font_size(Px(font_size)),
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
                    )
                    .with_rule(
                        StateMask::FOCUS_VISIBLE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_surface))
                            .with_foreground(ColorVal::literal(colors.text_body)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

/// Builds a crisp caption control style declaring its native `WindowControlArea`.
fn hover_box_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    width: f32,
    height: f32,
    control_area: WindowControlArea,
    colors: ThemeColors,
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
                .with_window_control_area(control_area),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_corner_radii(Corners::all(Px(0.0)))
                    .with_font_size(tokens::font_scale().base()),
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
                    )
                    .with_rule(
                        StateMask::FOCUS_VISIBLE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_row))
                            .with_foreground(ColorVal::literal(colors.text_body)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::micro()),
    )
}
