// @author kongweiguang

//! Frame, topbar, stripe, and statusbar style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, DisplayMode, Edges, LayoutStyle, PaintOverride, PaintStyle, Px,
    Sizing, StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes};
use kpui::types::{Color, Corners, StateMask, WindowControlArea};

use super::super::tokens::{self, CONTROL_GAP, FONT_STATUS, FONT_TITLE, PANEL_INSET};
use super::super::{column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use super::FrameStyles;
use crate::workbench_app::geometry::{RADIUS_ROW, STATUS_HEIGHT, STRIPE_BTN, STRIPE_W, TOP_BAR};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

pub(crate) const TOPBAR_MENU_BUTTON_WIDTH_PX: f32 = 58.0;

type StyleTuple7 = (
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
);

/// Registers core frame and stripe styles in two bounded helpers.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<FrameStyles, RegisterError> {
    let (root_stack, root, workbench, topbar, topbar_group, fit_row, body) =
        register_core(setup, colors)?;
    let (stripe, stripe_zone, stripe_button, stripe_button_active, stripe_icon, statusbar, spacer) =
        register_stripes(setup, colors)?;
    let topbar_pill = register_topbar_pill(setup, colors)?;
    let (topbar_leading, topbar_menu_bar, topbar_menu, topbar_menu_active) =
        register_topbar_menu(setup, colors)?;
    let topbar_drag_space = intern(
        setup,
        StyleEntry::new().with_layout(
            LayoutStyle::new()
                .with_width(grow_min_zero())
                .with_height(fixed(TOP_BAR))
                .with_window_control_area(WindowControlArea::Drag),
        ),
    )?;
    let topbar_caption_group = container(setup, row(Sizing::FitContent, fixed(TOP_BAR), no_padding(), AlignItems::Center), Color::TRANSPARENT, colors.text_body, tokens::font_scale().base())?;
    let topbar_divider = container(setup, LayoutStyle::new().with_width(fixed(1.0)).with_height(fixed(16.0)), colors.divider, colors.divider, tokens::font_scale().base())?;
    let mounts = super::frame_mounts::register(setup)?;
    Ok(FrameStyles {
        root_stack, root, workbench, topbar, topbar_leading, topbar_menu_bar, topbar_menu,
        topbar_menu_active, topbar_drag_space, topbar_group, topbar_caption_group, topbar_divider,
        topbar_pill, fit_row, body, stripe, stripe_zone, stripe_button, stripe_button_active,
        stripe_icon, statusbar, spacer, mounts,
    })
}

/// Registers the interactive topbar project/branch pill with smooth hover and press feedback.
fn register_topbar_pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let variants = VariantSet::new()
        .with_rule(
            StateMask::HOVER,
            PaintOverride::new()
                .with_background(ColorVal::literal(colors.hover_row))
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
        );
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    fixed(28.0),
                    Edges::new(Px(0.0), sp.s6(), Px(0.0), CONTROL_GAP),
                    AlignItems::Center,
                )
                .with_gap(CONTROL_GAP),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_corner_radii(Corners::all(rad.md()))
                    .with_font_size(FONT_TITLE),
            )
            .with_variants(variants)
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

/// Registers the centered leading stripe slot and fixed top-level menu hit targets.
fn register_topbar_menu(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let leading = container(
        setup,
        row(
            fixed(STRIPE_W),
            fixed(TOP_BAR),
            no_padding(),
            AlignItems::Center,
        )
        .with_justify_content(JustifyContent::Center),
        Color::TRANSPARENT,
        colors.text_body,
        FONT_TITLE,
    )?;
    let menu_bar = container(
        setup,
        row(
            Sizing::FitContent,
            fixed(TOP_BAR),
            no_padding(),
            AlignItems::Center,
        )
        .with_gap(Px(2.0)),
        Color::TRANSPARENT,
        colors.text_body,
        FONT_TITLE,
    )?;
    let menu = register_topbar_menu_button(setup, colors, false)?;
    let menu_active = register_topbar_menu_button(setup, colors, true)?;
    Ok((leading, menu_bar, menu, menu_active))
}

/// Registers one client-side menu label with an explicit active surface for the selected dropdown.
fn register_topbar_menu_button(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let rad = tokens::radii();
    let background = if active {
        colors.active_surface
    } else {
        Color::TRANSPARENT
    };
    let foreground = if active {
        colors.text_body
    } else {
        colors.text_muted
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    fixed(TOPBAR_MENU_BUTTON_WIDTH_PX),
                    fixed(28.0),
                    no_padding(),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(background))
                    .with_foreground(ColorVal::literal(foreground))
                    .with_corner_radii(Corners::all(rad.md()))
                    .with_font_size(FONT_TITLE),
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

/// Registers the 40px frameless topbar with its 1px bottom divider hairline.
fn register_topbar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow_min_zero(),
                    fixed(TOP_BAR),
                    Edges::all(Px(0.0)),
                    AlignItems::Center,
                )
                .with_gap(sp.s6()),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.frame))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.divider))
                    .with_border_widths(Edges::new(Px(0.0), Px(0.0), tokens::DIVIDER_PX, Px(0.0)))
                    .with_font_size(fs.base()),
            ),
    )
}

/// Registers the outer stack, flex shell, workbench column, topbar, and body.
fn register_core(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple7, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    Ok((
        container(
            setup,
            LayoutStyle::new()
                .with_display(DisplayMode::Stack)
                .with_width(grow_min_zero())
                .with_height(grow_min_zero())
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            colors.frame,
            colors.text_body,
            fs.base(),
        )?,
        container(
            setup,
            column(
                grow_min_zero(),
                grow_min_zero(),
                no_padding(),
                AlignItems::Stretch,
            )
            .with_overflow(OverflowAxes::all(Overflow::Clip)),
            colors.frame,
            colors.text_body,
            fs.base(),
        )?,
        container(
            setup,
            column(
                grow_min_zero(),
                grow_min_zero(),
                no_padding(),
                AlignItems::Stretch,
            ),
            colors.frame,
            colors.text_body,
            fs.base(),
        )?,
        register_topbar(setup, colors)?,
        container(
            setup,
            row(
                Sizing::FitContent,
                grow_min_zero(),
                no_padding(),
                AlignItems::Center,
            )
            .with_gap(sp.s4()),
            Color::TRANSPARENT,
            colors.text_body,
            fs.base(),
        )?,
        container(
            setup,
            row(
                Sizing::FitContent,
                Sizing::FitContent,
                no_padding(),
                AlignItems::Center,
            )
            .with_gap(sp.s4()),
            Color::TRANSPARENT,
            colors.text_body,
            fs.base(),
        )?,
        container(
            setup,
            row(
                grow_min_zero(),
                grow_min_zero(),
                no_padding(),
                AlignItems::Stretch,
            ),
            colors.frame,
            colors.text_body,
            fs.base(),
        )?,
    ))
}

/// Registers both 40px stripes, 30px hit targets, and the 24px statusbar.
fn register_stripes(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple7, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    // One inheriting ink style keeps active/inactive icons sized to `STRIPE_ICON_PX` and inherits the
    // button's theme-correct foreground, fixing the Wave 2 light-on-light active icon.
    let icon_paint = PaintStyle::new()
        .with_foreground(ColorVal::INHERIT)
        .with_font_size(Px(tokens::STRIPE_ICON_PX));
    let stripe_icon = intern(setup, StyleEntry::new().with_paint(icon_paint))?;
    Ok((
        surface_with_border(
            setup,
            column(fixed(STRIPE_W), grow(), no_padding(), AlignItems::Center)
                .with_justify_content(JustifyContent::SpaceBetween),
            colors.frame,
            colors.text_muted,
            fs.base(),
            // Only the right edge borders the adjacent dock; the outer window edge stays clean.
            Edges::new(Px(0.0), tokens::DIVIDER_PX, Px(0.0), Px(0.0)),
            colors.divider,
        )?,
        container(
            setup,
            column(grow(), Sizing::FitContent, no_padding(), AlignItems::Center),
            Color::TRANSPARENT,
            colors.text_muted,
            fs.base(),
        )?,
        stripe_button_style(setup, colors, false)?,
        stripe_button_style(setup, colors, true)?,
        stripe_icon,
        surface_with_border(
            setup,
            row(
                grow(),
                fixed(STATUS_HEIGHT),
                Edges::new(Px(0.0), PANEL_INSET, Px(0.0), PANEL_INSET),
                AlignItems::Center,
            )
            .with_gap(sp.s6()),
            colors.frame,
            colors.text_muted,
            FONT_STATUS,
            Edges::new(tokens::DIVIDER_PX, Px(0.0), Px(0.0), Px(0.0)),
            colors.divider,
        )?,
        intern(
            setup,
            StyleEntry::new().with_layout(LayoutStyle::new().with_width(grow_min_zero())),
        )?,
    ))
}

/// Registers a full-bleed frame surface with explicit divider edges.
///
/// Border widths live inside the surface so adjacent shell regions share a single crisp pixel.
fn surface_with_border(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    background: Color,
    foreground: Color,
    font_size: Px,
    border_widths: Edges<Px>,
    border_color: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_layout(layout).with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(background))
                .with_foreground(ColorVal::literal(foreground))
                .with_font_size(font_size)
                .with_border_color(ColorVal::literal(border_color))
                .with_border_widths(border_widths),
        ),
    )
}

/// Registers an idle or active 30px stripe icon button with smooth hover and press transitions.
fn stripe_button_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let fs = tokens::font_scale();
    let paint = if active {
        PaintStyle::new()
            .with_background(ColorVal::literal(colors.stripe_active_bg))
            .with_foreground(ColorVal::literal(colors.stripe_active_fg))
            .with_border_color(ColorVal::literal(Color::TRANSPARENT))
            .with_border_widths(Edges::all(Px(0.0)))
            .with_corner_radii(Corners::all(Px(RADIUS_ROW)))
            .with_font_size(fs.base())
    } else {
        PaintStyle::new()
            .with_background(ColorVal::literal(Color::TRANSPARENT))
            .with_foreground(ColorVal::literal(colors.text_muted))
            .with_border_color(ColorVal::literal(Color::TRANSPARENT))
            .with_border_widths(Edges::all(Px(0.0)))
            .with_corner_radii(Corners::all(Px(RADIUS_ROW)))
            .with_font_size(fs.base())
    };
    let variants = if active {
        VariantSet::new()
            .with_rule(
                StateMask::HOVER,
                PaintOverride::new().with_background(ColorVal::literal(colors.stripe_active_hover)),
            )
            .with_rule(
                StateMask::ACTIVE,
                PaintOverride::new().with_background(ColorVal::literal(colors.active_row)),
            )
            .with_rule(
                StateMask::FOCUS_VISIBLE,
                PaintOverride::new()
                    .with_border_color(ColorVal::literal(colors.accent))
                    .with_border_widths(Edges::all(Px(1.0))),
            )
    } else {
        VariantSet::new()
            .with_rule(
                StateMask::HOVER,
                PaintOverride::new()
                    .with_background(ColorVal::literal(colors.hover_row))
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
                    .with_border_color(ColorVal::literal(colors.accent))
                    .with_border_widths(Edges::all(Px(1.0))),
            )
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    fixed(STRIPE_BTN),
                    fixed(STRIPE_BTN),
                    no_padding(),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::Center),
            )
            .with_paint(paint)
            .with_variants(variants)
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

#[cfg(test)]
#[path = "frame_tests.rs"]
mod tests;
