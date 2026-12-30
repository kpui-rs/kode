// @author kongweiguang
#![deny(unsafe_code)]

//! Extra dock/editor surface styles (centered preview canvas, recovery banner, and Explorer pills).

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintOverride, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes};
use kpui::types::{Color, Corners, StateMask};

use crate::workbench_app::chrome::tokens::{self, CONTROL_GAP};
use crate::workbench_app::chrome::{
    column, container, fixed, grow, grow_min_zero, intern, no_padding, row,
};
use crate::workbench_app::geometry::TREE_ROW;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::{ThemeColors, UiTheme};

/// Crisp focused blue selection fill for Explorer rows in Dark mode (`9.9:1` vs white ink).
pub(crate) const DARK_EXPLORER_SELECTED_BG: Color =
    Color::from_rgba8_unpremultiplied(0x2E, 0x43, 0x6E, 0xFF);
/// Diameter of the centered filled directory Git dirty dot (logical pixels).
pub(crate) const EXPLORER_GIT_DOT_PX: f32 = 6.0;
/// Slot width housing the centered directory Git dirty dot (logical pixels).
pub(crate) const EXPLORER_GIT_DOT_SLOT_PX: f32 = 12.0;

/// Returns whether the active theme palette represents a dark appearance.
#[inline]
fn is_dark_palette(colors: ThemeColors) -> bool {
    let [r, g, b, _] = colors.card.to_rgba8_premul();
    let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
    luma < 128.0
}

/// Returns the crisp blue active selection background for an Explorer row in either theme.
///
/// Dark mode uses `#2E436E` for high-contrast white text (`>9.9:1`), while Light mode uses the
/// active theme's sky-blue `selection_bg` paired with dark body ink (`>11:1` in default light).
pub(crate) const fn explorer_selected_row_bg(theme: UiTheme, colors: ThemeColors) -> Color {
    match theme {
        UiTheme::Dark => DARK_EXPLORER_SELECTED_BG,
        UiTheme::Light => colors.selection_bg,
    }
}

/// Returns the subtle pill tint behind an unselected Explorer row matching the active editor tab.
fn explorer_current_row_bg(dark: bool) -> Color {
    let ink = if dark { Color::WHITE } else { Color::BLACK };
    kpui::kit::with_alpha(ink, if dark { 0.08 } else { 0.07 })
}

/// Pure-quad Explorer pill and dirty-dot styles eliminating `CanvasPrimitive` barriers.
#[derive(Clone, Copy, Debug)]
pub(super) struct ExplorerQuadStyles {
    pub(super) row_selected: StyleId,
    pub(super) row_current: StyleId,
    pub(super) rename_input: StyleId,
    pub(super) rename_selection: StyleId,
    pub(super) dirty_dot_slot: StyleId,
    pub(super) dirty_dot: StyleId,
    pub(super) dirty_dot_white: StyleId,
}

/// Registers Explorer selected/current rounded pill rows and `6x6` dirty-dot circles as pure quads.
///
/// Rendering selection pills and directory dots as styled SDF quads avoids per-row `RenderOp::Barrier`
/// flushes and 16-vertex polygon fills on hover, scroll, and typing hot paths.
pub(super) fn register_explorer_quad_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<ExplorerQuadStyles, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let row_h = TREE_ROW.max(metrics.tree_row_height_px);
    let font_px = if metrics.ui_font_px == 13 {
        fs.base()
    } else {
        Px(f32::from(metrics.ui_font_px))
    };
    let dark = is_dark_palette(colors);
    let theme = if dark { UiTheme::Dark } else { UiTheme::Light };
    let selected_bg = explorer_selected_row_bg(theme, colors);
    let current_bg = explorer_current_row_bg(dark);
    let row_layout = row(
        grow(),
        fixed(row_h),
        Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s6()),
        AlignItems::Center,
    )
    .with_gap(CONTROL_GAP);

    let row_selected = intern(
        setup,
        StyleEntry::new()
            .with_layout(row_layout)
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(selected_bg))
                    .with_foreground(ColorVal::literal(if dark {
                        Color::WHITE
                    } else {
                        colors.text_body
                    }))
                    .with_corner_radii(Corners::all(Px(tokens::RADIUS_LIST_ROW)))
                    .with_font_size(font_px),
            )
            .with_cursor(CursorIcon::Pointer),
    )?;
    let row_current = intern(
        setup,
        StyleEntry::new()
            .with_layout(row_layout)
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(current_bg))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_corner_radii(Corners::all(Px(tokens::RADIUS_LIST_ROW)))
                    .with_font_size(font_px),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.list_hover))
                            .with_foreground(ColorVal::literal(colors.text_body)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.list_selected_unfocused))
                            .with_foreground(ColorVal::literal(colors.text_body)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::micro()),
    )?;
    let (dirty_dot_slot, dirty_dot, dirty_dot_white) =
        register_explorer_dot_styles(setup, colors)?;
    let (rename_input, rename_selection) =
        register_explorer_rename_styles(setup, colors, dark, font_px)?;
    Ok(ExplorerQuadStyles {
        row_selected,
        row_current,
        rename_input,
        rename_selection,
        dirty_dot_slot,
        dirty_dot,
        dirty_dot_white,
    })
}

/// Registers zero-gap Explorer inline rename box and fit-content selection highlight styles.
///
/// Keeping `rename_selection` at `Sizing::FitContent` with zero padding/gap prevents the
/// highlight box from expanding across remaining row width and separating stem from extension.
fn register_explorer_rename_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    dark: bool,
    font_px: Px,
) -> Result<(StyleId, StyleId), RegisterError> {
    let rad = tokens::radii();
    let input_h = (TREE_ROW - 2.0).max(18.0);
    let sel_h = (input_h - 4.0).max(14.0);
    let rename_input = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow_min_zero(),
                    fixed(input_h),
                    Edges::new(Px(0.0), Px(4.0), Px(0.0), Px(4.0)),
                    AlignItems::Center,
                )
                .with_gap(Px(0.0))
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.input_bg))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.accent))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(rad.sm()))
                    .with_font_size(font_px),
            )
            .with_cursor(CursorIcon::Text),
    )?;
    let rename_selection = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    fixed(sel_h),
                    no_padding(),
                    AlignItems::Center,
                )
                .with_gap(Px(0.0))
                .with_flex_shrink(0.0),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.selection_bg))
                    .with_foreground(ColorVal::literal(if dark {
                        Color::WHITE
                    } else {
                        colors.text_body
                    }))
                    .with_corner_radii(Corners::all(Px(2.0)))
                    .with_font_size(font_px),
            ),
    )?;
    Ok((rename_input, rename_selection))
}

/// Registers the centered `12x20` slot and `6x6` SDF-rounded dirty-directory dot styles.
fn register_explorer_dot_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId), RegisterError> {
    let dirty_dot_slot = intern(
        setup,
        StyleEntry::new().with_layout(
            row(
                fixed(EXPLORER_GIT_DOT_SLOT_PX),
                fixed((TREE_ROW - 2.0).max(16.0)),
                no_padding(),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::Center),
        ),
    )?;
    let dot_style = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, color| {
        intern(
            setup,
            StyleEntry::new()
                .with_layout(column(
                    fixed(EXPLORER_GIT_DOT_PX),
                    fixed(EXPLORER_GIT_DOT_PX),
                    no_padding(),
                    AlignItems::Stretch,
                ))
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(color))
                        .with_corner_radii(Corners::all(Px(EXPLORER_GIT_DOT_PX * 0.5))),
                ),
        )
    };
    Ok((
        dirty_dot_slot,
        dot_style(setup, colors.accent)?,
        dot_style(setup, Color::WHITE)?,
    ))
}

/// Registers `(centered_body, banner_bar)` for image preview centering and recovery banners.
pub(super) fn register_extra_surfaces(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId), RegisterError> {
    let centered_body = container(
        setup,
        column(grow(), grow_min_zero(), no_padding(), AlignItems::Center)
            .with_justify_content(JustifyContent::Center)
            .with_overflow(OverflowAxes::all(Overflow::Clip)),
        Color::TRANSPARENT,
        colors.text_body,
        tokens::font_scale().base(),
    )?;
    // Standard pill buttons are 27px tall; a 34px bar centers them with even vertical breathing room.
    let banner_bar = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow(),
                    fixed(34.0),
                    Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(10.0)),
                    AlignItems::Center,
                )
                .with_gap(Px(6.0)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.card_elevated))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.divider))
                    .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)))
                    .with_font_size(tokens::font_scale().sm()),
            ),
    )?;
    Ok((centered_body, banner_bar))
}
