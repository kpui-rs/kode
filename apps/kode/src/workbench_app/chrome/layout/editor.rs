// @author kongweiguang

//! Editor card, tab bar, gutter, caret, scrollbar, and code-surface style registration.

mod tabs;

use kpui::kernel::RegisterError;
use kpui::kit::with_alpha;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, DisplayMode, Edges, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, ValueState,
};
use kpui::style::{AlignItems, JustifyContent, OverflowAxes};
use kpui::types::Color;

use super::super::tokens::{self, PANEL_INSET};
use super::super::{card, column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use super::EditorStyles;
use crate::workbench_app::geometry::{PANEL_GAP, RADIUS_PANEL};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

type SurfaceStyles = (
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
);

type ExtraStyles = (
    StyleId, StyleId, StyleId, StyleId, StyleId,
    StyleId, StyleId, StyleId, StyleId, StyleId,
);

/// Registers editor surfaces, tabs, caret, scrollbar, and find bar styles.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<EditorStyles, RegisterError> {
    let (area, card, surface, lines_col, row, row_active, code_layer) =
        register_surfaces(setup, colors)?;
    let t = tabs::register_tabs(setup, colors)?;
    let (
        caret,
        caret_block,
        caret_underline,
        selection_bg,
        find_bar,
        _fold_slot,
        indent_guide,
        indent_guide_active,
        column_ruler,
        overview_ruler_track,
    ) = register_extras(setup, colors)?;
    Ok(EditorStyles {
        area,
        card,
        tabbar: t.tabbar,
        tabs_scroll: t.tabs_scroll,
        tab: t.tab,
        tab_active: t.tab_active,
        tab_active_inactive: t.tab_active_inactive,
        tab_accent: t.tab_accent,
        tab_accent_inactive: t.tab_accent_inactive,
        tab_accent_idle: t.tab_accent_idle,
        tab_content: t.tab_content,
        tab_label: t.tab_label,
        tab_label_italic: t.tab_label_italic,
        tab_close: t.tab_close,
        tab_dirty_dot: t.tab_dirty_dot,
        tab_divider: t.tab_divider,
        tab_nav_btn: t.tab_nav_btn,
        tab_actions: t.tab_actions,
        seg_track: t.seg_track,
        seg_btn: t.seg_btn,
        seg_btn_active: t.seg_btn_active,
        seg_btn_disabled: t.seg_btn_disabled,
        rename_input: t.rename_input,
        mru_card: t.mru_card,
        mru_row: t.mru_row,
        mru_row_selected: t.mru_row_selected,
        surface,
        lines_col,
        row,
        row_active,
        code_layer,
        caret,
        caret_block,
        caret_underline,
        selection_bg,
        find_bar,
        indent_guide,
        indent_guide_active,
        column_ruler,
        overview_ruler_track,
    })
}

/// Registers the editor island, horizontal surface row, lines column, 22px rows, and 56px gutter.
#[allow(
    clippy::too_many_lines,
    reason = "Flat editor surface style registration"
)]
fn register_surfaces(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<SurfaceStyles, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let clip = OverflowAxes::all(kpui::style::Overflow::Hidden);
    let area = container(
        setup,
        row(
            grow_min_zero(),
            grow_min_zero(),
            no_padding(),
            AlignItems::Stretch,
        )
        .with_gap(Px(PANEL_GAP)),
        colors.frame,
        colors.text_body,
        fs.base(),
    )?;
    // Flat recessed card: adjacent docks/tabbar own dividers, so the card draws no border.
    let card_style = container(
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
        fs.base(),
    )?;
    let surface = default_surface(
        setup,
        row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip),
        colors.card,
        colors.text_body,
    )?;
    // Clip the code viewport to whole code_line_height_px rows so no partial line bleeds.
    let row_h = crate::theme::metrics::code_line_height_px(tokens::CODE_FONT);
    let lines_col = default_surface(
        setup,
        column(
            grow_min_zero(),
            grow_min_zero(),
            Edges::new(sp.s4(), Px(0.0), sp.s4(), Px(0.0)),
            AlignItems::Stretch,
        )
        .with_overflow(clip),
        colors.card,
        colors.text_body,
    )?;
    let row_style = default_surface(
        setup,
        row(grow_min_zero(), fixed(row_h), no_padding(), AlignItems::Center).with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
    )?;
    let row_active = default_surface(
        setup,
        row(grow_min_zero(), fixed(row_h), no_padding(), AlignItems::Center).with_overflow(clip),
        colors.active_line,
        colors.text_body,
    )?;
    let code_layer = text_surface(
        setup,
        row(
            grow_min_zero(),
            fixed(row_h),
            Edges::new(Px(0.0), sp.s16(), Px(0.0), sp.s6()),
            AlignItems::Center,
        )
        .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
    )?;
    Ok((
        area, card_style, surface, lines_col, row_style, row_active, code_layer,
    ))
}

/// Pre-registered row geometry styles matching one integer editor font-size tier.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EditorRowTierStyles {
    pub(crate) row: StyleId,
    pub(crate) row_active: StyleId,
    pub(crate) gutter: StyleId,
    pub(crate) code_layer: StyleId,
    pub(crate) fold_slot: StyleId,
    pub(crate) caret: StyleId,
    pub(crate) sticky_root: StyleId,
}

/// Registers row, gutter, code layer, fold slot, caret, and sticky-header wrapper for one tier.
#[allow(
    clippy::too_many_lines,
    reason = "Flat editor row tier style registration"
)]
pub(crate) fn register_row_tier(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    row_h: f32,
    font_px: Px,
) -> Result<EditorRowTierStyles, RegisterError> {
    let sp = tokens::spacing();
    let clip = OverflowAxes::all(kpui::style::Overflow::Hidden);
    let row_style = surface_sized(
        setup,
        row(grow_min_zero(), fixed(row_h), no_padding(), AlignItems::Center).with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
        CursorIcon::Default,
    )?;
    let row_active = surface_sized(
        setup,
        row(grow_min_zero(), fixed(row_h), no_padding(), AlignItems::Center).with_overflow(clip),
        colors.active_line,
        colors.text_body,
        font_px,
        CursorIcon::Default,
    )?;
    let gutter = surface_sized(
        setup,
        row(
            fixed(54.0),
            fixed(row_h),
            Edges::new(Px(0.0), sp.s4(), Px(0.0), Px(0.0)),
            AlignItems::Center,
        )
        .with_gap(sp.s6())
        .with_justify_content(JustifyContent::End),
        Color::TRANSPARENT,
        colors.gutter_dim,
        font_px,
        CursorIcon::Default,
    )?;
    let code_layer = surface_sized(
        setup,
        row(
            grow_min_zero(),
            fixed(row_h),
            Edges::new(Px(0.0), Px(0.0), Px(0.0), sp.s6()),
            AlignItems::Center,
        )
        .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
        CursorIcon::Text,
    )?;
    let fold_slot = container(
        setup,
        row(fixed(16.0), fixed(row_h), no_padding(), AlignItems::Center)
            .with_justify_content(JustifyContent::Center),
        Color::TRANSPARENT,
        colors.gutter_dim,
        tokens::font_scale().sm(),
    )?;
    let caret = container(
        setup,
        column(
            fixed(2.0),
            fixed((row_h - 2.0).max(12.0)),
            no_padding(),
            AlignItems::Stretch,
        ),
        colors.accent,
        colors.accent,
        font_px,
    )?;
    // Ensure sticky headers stay visually distinct from editor body rows in both Dark and Light
    // themes (where `card_elevated` may equal `card`), with a crisp 1px bottom border separator.
    let sticky_bg = if colors.card_elevated == colors.card {
        kpui::kit::mix(colors.card, colors.divider, 0.45)
    } else {
        colors.card_elevated
    };
    let sticky_root = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                column(
                    grow_min_zero(),
                    Sizing::FitContent,
                    Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)),
                    AlignItems::Stretch,
                )
                .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(sticky_bg))
                    .with_border_color(ColorVal::literal(colors.popup_border))
                    .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0))),
            ),
    )?;
    Ok(EditorRowTierStyles {
        row: row_style,
        row_active,
        gutter,
        code_layer,
        fold_slot,
        caret,
        sticky_root,
    })
}

/// Registers a non-text editor container style with the default arrow cursor.
fn default_surface(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: kpui::prelude::LayoutStyle,
    background: Color,
    foreground: Color,
) -> Result<StyleId, RegisterError> {
    surface_sized(setup, layout, background, foreground, Px(tokens::CODE_FONT), CursorIcon::Default)
}

/// Registers a code-layer style with the declarative text I-beam cursor.
fn text_surface(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: kpui::prelude::LayoutStyle,
    background: Color,
    foreground: Color,
) -> Result<StyleId, RegisterError> {
    surface_sized(setup, layout, background, foreground, Px(tokens::CODE_FONT), CursorIcon::Text)
}

/// Registers an editor surface style with an explicit monospace font size and cursor icon.
fn surface_sized(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: kpui::prelude::LayoutStyle,
    background: Color,
    foreground: Color,
    font_px: Px,
    cursor: CursorIcon,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(layout)
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(background))
                    .with_foreground(ColorVal::literal(foreground))
                    .with_corner_radii(kpui::types::Corners::all(Px(RADIUS_PANEL)))
                    .with_font_size(font_px)
                    .with_font_family(crate::workbench_app::typography::code_font_family_spec()),
            )
            .with_cursor(cursor),
    )
}

/// Registers caret bar, selection highlight, dirty tab dot, scrollbar, and find bar.
fn register_extras(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<ExtraStyles, RegisterError> {
    let (caret, selection_bg) = register_caret_and_selection(setup, colors)?;
    // Translucent bordered block caret keeps the glyph underneath readable (`#1066`).
    let caret_block = intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(with_alpha(colors.accent, 0.36)))
                .with_border_color(ColorVal::literal(with_alpha(colors.accent, 0.85)))
                .with_border_widths(Edges::all(Px(1.0))),
        ),
    )?;
    // Crisp 2px bottom-bordered highlight guarantees a visible underline caret on both GPU & CPU.
    let caret_underline = intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(with_alpha(colors.accent, 0.08)))
                .with_border_color(ColorVal::literal(colors.accent))
                .with_border_widths(Edges::new(Px(0.0), Px(0.0), tokens::TIGHT_GAP, Px(0.0))),
        ),
    )?;
    let find_bar = register_find_bar(setup, colors)?;
    let row_h = crate::theme::metrics::code_line_height_px(tokens::CODE_FONT);
    let fold_slot = container(
        setup,
        row(fixed(16.0), fixed(row_h), no_padding(), AlignItems::Center)
            .with_justify_content(JustifyContent::Center),
        Color::TRANSPARENT,
        colors.gutter_dim,
        tokens::font_scale().sm(),
    )?;
    let hairline = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
                    color: Color| {
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    kpui::prelude::LayoutStyle::new()
                        .with_display(DisplayMode::Overlay)
                        .with_width(Sizing::Fixed(Px(1.0)))
                        .with_height(Sizing::Fixed(Px(row_h))),
                )
                .with_paint(PaintStyle::new().with_background(ColorVal::literal(color))),
        )
    };
    let indent_guide = hairline(setup, with_alpha(colors.text_muted, 0.14))?;
    let indent_guide_active = hairline(setup, with_alpha(colors.text_muted, 0.34))?;
    let column_ruler = hairline(setup, with_alpha(colors.text_muted, 0.16))?;
    let overview_ruler_track = intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(with_alpha(colors.card, 0.65)))
                .with_border_color(ColorVal::literal(with_alpha(colors.divider, 0.65)))
                .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(1.0))),
        ),
    )?;
    Ok((
        caret,
        caret_block,
        caret_underline,
        selection_bg,
        find_bar,
        fold_slot,
        indent_guide,
        indent_guide_active,
        column_ruler,
        overview_ruler_track,
    ))
}

/// Registers the 2px accent caret bar and translucent selection fill.
fn register_caret_and_selection(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId), RegisterError> {
    let fs = tokens::font_scale();
    let row_h = crate::theme::metrics::code_line_height_px(tokens::CODE_FONT);
    let caret = container(
        setup,
        column(
            fixed(2.0),
            fixed((row_h - 2.0).max(12.0)),
            no_padding(),
            AlignItems::Stretch,
        ),
        colors.accent,
        colors.accent,
        fs.md(),
    )?;
    let selection_bg = container(
        setup,
        row(
            Sizing::FitContent,
            fixed(row_h),
            no_padding(),
            AlignItems::Center,
        ),
        colors.accent_soft,
        colors.selection_fg,
        fs.md(),
    )?;
    Ok((caret, selection_bg))
}

/// Registers the floating find-and-replace bar style.
fn register_find_bar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    card(
        setup,
        row(
            grow(),
            fixed(34.0),
            Edges::new(Px(0.0), PANEL_INSET, Px(0.0), PANEL_INSET),
            AlignItems::Center,
        )
        .with_gap(sp.s6()),
        colors.card_elevated,
        colors.text_body,
        fs.sm(),
        colors.popup_border,
        rad.md(),
    )
}
