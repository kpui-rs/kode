// @author kongweiguang

//! Frame, topbar, stripe, and independent region mount style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, DisplayMode, Edges, LayoutStyle, PaintStyle, Px, Sizing,
    StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners, StateMask, WindowControlArea};

use super::super::tokens::{self, CONTROL_GAP, FONT_TITLE};
use super::super::{column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use super::FrameStyles;
use super::spec::{
    bottom_line, bordered, clip_all, hover_active, interactive, ov_bg, ov_bg_fg, pad_lr,
    paint_box, right_line,
};
use crate::workbench_app::geometry::{
    LEFT_DOCK, RADIUS_ROW, RIGHT_DOCK, STRIPE_BTN, STRIPE_W, TERMINAL_DEFAULT, TOP_BAR,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

pub(crate) const TOPBAR_MENU_BUTTON_WIDTH_PX: f32 = 58.0;

/// Transparent host container styles wrapping each mounted child region scope in `REGION_ROOT`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MountStyles {
    pub(crate) topbar: StyleId,
    pub(crate) left: StyleId,
    pub(crate) editor: StyleId,
    pub(crate) right: StyleId,
    pub(crate) bottom_split: StyleId,
    pub(crate) status: StyleId,
    pub(crate) overlay: StyleId,
    pub(crate) hidden: StyleId,
}

/// Registers core frame, stripe, topbar, and region mount styles.
#[allow(clippy::too_many_lines, reason = "Flat table registering all frame style handles")]
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<FrameStyles, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let fg = colors.text_body;
    let col_grow = column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch);
    let root_stack = container(
        setup,
        LayoutStyle::new()
            .with_display(DisplayMode::Stack)
            .with_width(grow_min_zero())
            .with_height(grow_min_zero())
            .with_overflow(clip_all()),
        colors.frame,
        fg,
        fs.base(),
    )?;
    let root = container(setup, col_grow.with_overflow(clip_all()), colors.frame, fg, fs.base())?;
    let workbench = container(setup, col_grow, colors.frame, fg, fs.base())?;
    let topbar = bordered(
        setup,
        row(grow_min_zero(), fixed(TOP_BAR), no_padding(), AlignItems::Center).with_gap(sp.s6()),
        colors.frame,
        fg,
        colors.divider,
        bottom_line(tokens::DIVIDER_PX.0),
        Px(0.0),
        fs.base(),
    )?;
    let topbar_group = container(
        setup,
        row(Sizing::FitContent, grow_min_zero(), no_padding(), AlignItems::Center).with_gap(sp.s4()),
        Color::TRANSPARENT,
        fg,
        fs.base(),
    )?;
    let fit_row = container(
        setup,
        row(Sizing::FitContent, Sizing::FitContent, no_padding(), AlignItems::Center).with_gap(sp.s4()),
        Color::TRANSPARENT,
        fg,
        fs.base(),
    )?;
    let body = container(
        setup,
        row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch),
        colors.frame,
        fg,
        fs.base(),
    )?;
    let (stripe, stripe_zone, stripe_button, stripe_button_active, stripe_icon, spacer) =
        register_stripes(setup, colors)?;
    let topbar_pill = register_topbar_pill(setup, colors)?;
    let topbar_leading = container(
        setup,
        row(fixed(STRIPE_W), fixed(TOP_BAR), no_padding(), AlignItems::Center)
            .with_justify_content(JustifyContent::Center),
        Color::TRANSPARENT,
        fg,
        FONT_TITLE,
    )?;
    let topbar_menu_bar = container(
        setup,
        row(Sizing::FitContent, fixed(TOP_BAR), no_padding(), AlignItems::Center).with_gap(Px(2.0)),
        Color::TRANSPARENT,
        fg,
        FONT_TITLE,
    )?;
    let topbar_menu = register_topbar_menu_button(setup, colors, false)?;
    let topbar_menu_active = register_topbar_menu_button(setup, colors, true)?;
    let topbar_drag_space = intern(
        setup,
        StyleEntry::new().with_layout(
            LayoutStyle::new()
                .with_width(grow_min_zero())
                .with_height(fixed(TOP_BAR))
                .with_window_control_area(WindowControlArea::Drag),
        ),
    )?;
    let topbar_caption_group = container(
        setup,
        row(Sizing::FitContent, fixed(TOP_BAR), no_padding(), AlignItems::Center),
        Color::TRANSPARENT,
        fg,
        fs.base(),
    )?;
    let mounts = register_mounts(setup)?;
    Ok(FrameStyles {
        root_stack,
        root,
        workbench,
        topbar,
        topbar_leading,
        topbar_menu_bar,
        topbar_menu,
        topbar_menu_active,
        topbar_drag_space,
        topbar_group,
        topbar_caption_group,
        topbar_pill,
        fit_row,
        body,
        stripe,
        stripe_zone,
        stripe_button,
        stripe_button_active,
        stripe_icon,
        spacer,
        mounts,
    })
}

/// Registers the interactive topbar project/branch pill with smooth hover and press feedback.
fn register_topbar_pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let layout = row(
        Sizing::FitContent,
        fixed(28.0),
        pad_lr(CONTROL_GAP.0, tokens::spacing().s6().0),
        AlignItems::Center,
    )
    .with_gap(CONTROL_GAP);
    let paint = paint_box(Color::TRANSPARENT, colors.text_body, FONT_TITLE)
        .with_corner_radii(Corners::all(tokens::radii().md()));
    let variants = VariantSet::new()
        .with_rule(StateMask::HOVER, ov_bg_fg(colors.hover_row, colors.text_body))
        .with_rule(StateMask::ACTIVE, ov_bg_fg(colors.active_surface, colors.text_body))
        .with_rule(StateMask::FOCUS_VISIBLE, ov_bg_fg(colors.active_surface, colors.text_body));
    interactive(setup, layout, paint, variants, CursorIcon::Pointer, Some(TransitionSpec::fast()))
}

/// Registers one client-side menu label with an explicit active surface for the selected dropdown.
fn register_topbar_menu_button(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let (bg, fg) = if active {
        (colors.active_surface, colors.text_body)
    } else {
        (Color::TRANSPARENT, colors.text_muted)
    };
    let layout = row(fixed(TOPBAR_MENU_BUTTON_WIDTH_PX), fixed(28.0), no_padding(), AlignItems::Center)
        .with_justify_content(JustifyContent::Center);
    let paint = paint_box(bg, fg, FONT_TITLE).with_corner_radii(Corners::all(tokens::radii().md()));
    let variants = hover_active(
        ov_bg_fg(colors.active_row, colors.text_body),
        Some(ov_bg_fg(colors.active_surface, colors.text_body)),
    );
    interactive(setup, layout, paint, variants, CursorIcon::Pointer, Some(TransitionSpec::fast()))
}

/// Registers both 40px stripes and 30px hit targets.
fn register_stripes(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let fs = tokens::font_scale();
    // Inheriting ink style keeps icons sized to `STRIPE_ICON_PX` across active and idle states.
    let stripe_icon = intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::INHERIT)
                .with_font_size(Px(tokens::STRIPE_ICON_PX)),
        ),
    )?;
    // Only the right edge borders the adjacent dock; the outer window edge stays clean.
    let stripe = bordered(
        setup,
        column(fixed(STRIPE_W), grow(), no_padding(), AlignItems::Center)
            .with_justify_content(JustifyContent::SpaceBetween),
        colors.frame,
        colors.text_muted,
        colors.divider,
        right_line(tokens::DIVIDER_PX.0),
        Px(0.0),
        fs.base(),
    )?;
    let stripe_zone = container(
        setup,
        column(grow(), Sizing::FitContent, no_padding(), AlignItems::Center),
        Color::TRANSPARENT,
        colors.text_muted,
        fs.base(),
    )?;
    let spacer = intern(
        setup,
        StyleEntry::new().with_layout(LayoutStyle::new().with_width(grow_min_zero())),
    )?;
    Ok((
        stripe,
        stripe_zone,
        stripe_button_style(setup, colors, false)?,
        stripe_button_style(setup, colors, true)?,
        stripe_icon,
        spacer,
    ))
}

/// Registers an idle or active 30px stripe icon button with smooth hover and press transitions.
fn stripe_button_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let (bg, fg) = if active {
        (colors.stripe_active_bg, colors.stripe_active_fg)
    } else {
        (Color::TRANSPARENT, colors.text_muted)
    };
    let paint = paint_box(bg, fg, tokens::font_scale().base())
        .with_border_color(ColorVal::literal(Color::TRANSPARENT))
        .with_border_widths(Edges::all(Px(0.0)))
        .with_corner_radii(Corners::all(Px(RADIUS_ROW)));
    let (hover, pressed) = if active {
        (ov_bg(colors.stripe_active_hover), ov_bg(colors.active_row))
    } else {
        (
            ov_bg_fg(colors.hover_row, colors.text_body),
            ov_bg_fg(colors.active_surface, colors.text_body),
        )
    };
    let focus = kpui::prelude::PaintOverride::new()
        .with_border_color(ColorVal::literal(colors.accent))
        .with_border_widths(Edges::all(Px(1.0)));
    let variants = hover_active(hover, Some(pressed)).with_rule(StateMask::FOCUS_VISIBLE, focus);
    let layout = row(fixed(STRIPE_BTN), fixed(STRIPE_BTN), no_padding(), AlignItems::Center)
        .with_justify_content(JustifyContent::Center);
    interactive(setup, layout, paint, variants, CursorIcon::Pointer, Some(TransitionSpec::fast()))
}

/// Registers every transparent mount container used by `emit::emit_root_shell`.
fn register_mounts(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<MountStyles, RegisterError> {
    let mount = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, layout| {
        intern(
            setup,
            StyleEntry::new().with_layout(layout).with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_border_widths(Edges::all(Px(0.0))),
            ),
        )
    };
    let col = |w, h| column(w, h, no_padding(), AlignItems::Stretch);
    // Fixed base dimensions ensure forest child roots inherit `Grow` for splitter overrides.
    let overlay_layout = LayoutStyle::new()
        .with_display(DisplayMode::Stack)
        .with_width(grow_min_zero())
        .with_height(grow_min_zero())
        .with_padding(no_padding())
        .with_overflow(clip_all());
    Ok(MountStyles {
        topbar: mount(setup, col(grow_min_zero(), Sizing::FitContent))?,
        left: mount(setup, col(fixed(LEFT_DOCK), grow_min_zero()))?,
        editor: mount(setup, col(grow_min_zero(), grow_min_zero()))?,
        right: mount(setup, col(fixed(RIGHT_DOCK), grow_min_zero()))?,
        bottom_split: mount(setup, col(grow_min_zero(), fixed(TERMINAL_DEFAULT)))?,
        status: mount(setup, col(grow_min_zero(), Sizing::FitContent))?,
        overlay: mount(setup, overlay_layout)?,
        hidden: mount(setup, col(fixed(0.0), fixed(0.0)).with_overflow(clip_all()))?,
    })
}

#[cfg(test)]
#[path = "frame_tests.rs"]
mod tests;
