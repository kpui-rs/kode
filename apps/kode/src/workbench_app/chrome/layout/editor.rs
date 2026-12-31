// @author kongweiguang

//! Editor card, tab bar, gutter, caret, sticky scroll, and code-surface style registration.

pub(crate) mod find_bar;
mod tabs;
pub(in crate::workbench_app::chrome) use self::tabs::{
    tab_layout, tab_underline_layout, tabbar_layout,
};

use kpui::kernel::RegisterError;
use kpui::kit::with_alpha;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, DisplayMode, Edges, LayoutStyle, PaintStyle, Px, Sizing,
    StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes};
use kpui::types::{Color, Corners, StateMask};

use super::super::tokens;
use super::super::{column, container, fixed, grow_min_zero, intern, no_padding, row};
use super::EditorStyles;
use super::spec::{bottom_line, edges, interactive, left_line, ov_bg, paint_box};
use crate::workbench_app::geometry::{PANEL_GAP, RADIUS_PANEL};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Pre-registered row geometry styles matching one integer editor font-size tier.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EditorRowTierStyles {
    pub(crate) row: StyleId,
    pub(crate) row_active: StyleId,
    pub(crate) gutter: StyleId,
    pub(crate) code_layer: StyleId,
    pub(crate) code_layer_link: StyleId,
    pub(crate) fold_slot: StyleId,
    pub(crate) caret: StyleId,
    pub(crate) sticky_root: StyleId,
    pub(crate) sticky_row: StyleId,
    pub(crate) sticky_gutter: StyleId,
    pub(crate) sticky_code_layer: StyleId,
}

/// Registers editor surfaces, tabs, caret, scrollbar, and find bar styles.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<EditorStyles, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let clip = OverflowAxes::all(Overflow::Hidden);
    let row_h = crate::theme::metrics::code_line_height_px(tokens::CODE_FONT);
    let fg = colors.text_body;
    let area = container(setup, row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_gap(Px(PANEL_GAP)), colors.frame, fg, fs.base())?;
    // Flat recessed card: adjacent docks/tabbar own dividers, so the card draws no border.
    let card_style = container(setup, column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), colors.card, fg, fs.base())?;
    let surface = surface_sized(setup, row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), colors.card, fg, Px(tokens::CODE_FONT), CursorIcon::Default)?;
    let lines_col = surface_sized(setup, column(grow_min_zero(), grow_min_zero(), edges(sp.s4().0, 0.0, sp.s4().0, 0.0), AlignItems::Stretch).with_overflow(clip), colors.card, fg, Px(tokens::CODE_FONT), CursorIcon::Default)?;
    let row_l = row(grow_min_zero(), fixed(row_h), no_padding(), AlignItems::Center).with_overflow(clip);
    let row_style = surface_sized(setup, row_l, Color::TRANSPARENT, fg, Px(tokens::CODE_FONT), CursorIcon::Default)?;
    let row_active = surface_sized(setup, row_l, colors.active_line, fg, Px(tokens::CODE_FONT), CursorIcon::Default)?;
    let code_layer = surface_sized(setup, row(grow_min_zero(), fixed(row_h), edges(0.0, sp.s16().0, 0.0, sp.s6().0), AlignItems::Center).with_overflow(clip), Color::TRANSPARENT, fg, Px(tokens::CODE_FONT), CursorIcon::Text)?;

    let t = tabs::register_tabs(setup, colors)?;
    let caret = container(setup, column(fixed(2.0), fixed((row_h - 2.0).max(12.0)), no_padding(), AlignItems::Stretch), colors.accent, colors.accent, fs.md())?;
    let selection_bg = container(setup, row(Sizing::FitContent, fixed(row_h), no_padding(), AlignItems::Center), colors.accent_soft, colors.selection_fg, fs.md())?;
    // Translucent bordered block caret keeps the glyph underneath readable.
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
                .with_border_widths(bottom_line(tokens::TIGHT_GAP.0)),
        ),
    )?;
    let fb = find_bar::register_docked_find_bar(setup, colors)?;
    let hairline = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, color: Color| {
        intern(
            setup,
            StyleEntry::new()
                .with_layout(LayoutStyle::new().with_display(DisplayMode::Overlay).with_width(fixed(1.0)).with_height(fixed(row_h)))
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
                .with_border_widths(left_line(1.0)),
        ),
    )?;
    Ok(EditorStyles {
        area, card: card_style,
        tabbar: t.tabbar, tabs_scroll: t.tabs_scroll, tab: t.tab, tab_active: t.tab_active,
        tab_active_inactive: t.tab_active_inactive, tab_accent: t.tab_accent,
        tab_accent_inactive: t.tab_accent_inactive, tab_accent_idle: t.tab_accent_idle,
        tab_content: t.tab_content, tab_label: t.tab_label, tab_label_italic: t.tab_label_italic,
        tab_close: t.tab_close, tab_dirty_dot: t.tab_dirty_dot, tab_divider: t.tab_divider,
        tab_nav_btn: t.tab_nav_btn, tab_actions: t.tab_actions,
        seg_track: t.seg_track, seg_btn: t.seg_btn, seg_btn_active: t.seg_btn_active,
        seg_btn_disabled: t.seg_btn_disabled, rename_input: t.rename_input,
        mru_card: t.mru_card, mru_row: t.mru_row, mru_row_selected: t.mru_row_selected,
        surface, lines_col, row: row_style, row_active, code_layer,
        caret, caret_block, caret_underline, selection_bg,
        find_bar: fb.root, find_bar_row: fb.find_row, find_bar_replace_row: fb.replace_row,
        find_bar_input: fb.input, find_bar_input_focused: fb.input_focused,
        find_bar_leading_slot: fb.leading_slot, find_bar_chip: fb.chip,
        find_bar_chip_active: fb.chip_active, find_bar_btn: fb.action_btn,
        find_bar_error_row: fb.error_row,
        indent_guide, indent_guide_active, column_ruler, overview_ruler_track,
    })
}

/// Registers row, gutter, code layer, fold slot, caret, and sticky-header wrapper for one tier.
pub(crate) fn register_row_tier(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    row_h: f32,
    font_px: Px,
) -> Result<EditorRowTierStyles, RegisterError> {
    let sp = tokens::spacing();
    let clip = OverflowAxes::all(Overflow::Hidden);
    let row_l = row(grow_min_zero(), fixed(row_h), no_padding(), AlignItems::Center).with_overflow(clip);
    let gutter_l = row(fixed(54.0), fixed(row_h), edges(0.0, sp.s4().0, 0.0, 0.0), AlignItems::Center)
        .with_gap(sp.s6())
        .with_justify_content(JustifyContent::End);
    let code_l = row(grow_min_zero(), fixed(row_h), edges(0.0, 0.0, 0.0, sp.s6().0), AlignItems::Center).with_overflow(clip);

    let row_style = surface_sized(setup, row_l, Color::TRANSPARENT, colors.text_body, font_px, CursorIcon::Default)?;
    let row_active = surface_sized(setup, row_l, colors.active_line, colors.text_body, font_px, CursorIcon::Default)?;
    let gutter = surface_sized(setup, gutter_l, Color::TRANSPARENT, colors.gutter_dim, font_px, CursorIcon::Default)?;
    let code_layer = surface_sized(setup, code_l, Color::TRANSPARENT, colors.text_body, font_px, CursorIcon::Text)?;
    let code_layer_link = surface_sized(setup, code_l, Color::TRANSPARENT, colors.text_body, font_px, CursorIcon::Pointer)?;
    let fold_slot = container(
        setup,
        row(fixed(16.0), fixed(row_h), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::Center),
        Color::TRANSPARENT,
        colors.gutter_dim,
        tokens::font_scale().sm(),
    )?;
    let caret = container(
        setup,
        column(fixed(2.0), fixed((row_h - 2.0).max(12.0)), no_padding(), AlignItems::Stretch),
        colors.accent,
        colors.accent,
        font_px,
    )?;

    // Ensure sticky headers stay visually distinct from editor body rows across all 12 themes.
    let sticky_bg = if colors.card_elevated == colors.card {
        with_alpha(kpui::kit::mix(colors.card, colors.divider, 0.45), 1.0)
    } else {
        colors.card_elevated
    };
    let sticky_hover_bg = if colors.hover_row == sticky_bg {
        kpui::kit::mix(sticky_bg, colors.text_body, 0.08)
    } else {
        colors.hover_row
    };
    let sticky_root = intern(
        setup,
        StyleEntry::new()
            .with_layout(column(grow_min_zero(), Sizing::FitContent, bottom_line(1.0), AlignItems::Stretch).with_overflow(clip))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(sticky_bg))
                    .with_border_color(ColorVal::literal(colors.popup_border))
                    .with_border_widths(bottom_line(1.0)),
            ),
    )?;
    let sticky_row = interactive(
        setup,
        row_l,
        paint_box(Color::TRANSPARENT, colors.text_body, font_px),
        VariantSet::new().with_rule(StateMask::HOVER, ov_bg(sticky_hover_bg)),
        CursorIcon::Pointer,
        Some(TransitionSpec::fast()),
    )?;
    let sticky_gutter = pointer_surface(setup, gutter_l, colors.gutter_dim, font_px)?;
    let sticky_code_layer = pointer_surface(setup, code_l, colors.text_body, font_px)?;

    Ok(EditorRowTierStyles {
        row: row_style, row_active, gutter, code_layer, code_layer_link, fold_slot, caret,
        sticky_root, sticky_row, sticky_gutter, sticky_code_layer,
    })
}

/// Registers an editor surface style with an explicit monospace font size and cursor icon.
fn surface_sized(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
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
                paint_box(background, foreground, font_px)
                    .with_corner_radii(Corners::all(Px(RADIUS_PANEL)))
                    .with_font_family(crate::workbench_app::typography::code_font_family_spec()),
            )
            .with_cursor(cursor),
    )
}

fn pointer_surface(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    fg: Color,
    font_px: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(layout)
            .with_paint(paint_box(Color::TRANSPARENT, fg, font_px))
            .with_cursor(CursorIcon::Pointer),
    )
}
